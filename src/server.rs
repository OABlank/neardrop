//! Local HTTP server. HTTPS is intentionally not used: see the README.
//! A pairing token (and per-transfer keys) authenticate clients on the LAN.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio_util::io::ReaderStream;

use crate::i18n::Lang;
use crate::netinfo::{self, is_allowed_peer};
use crate::pairing::PairError;
use crate::sanitize::{self, extension_for_mime};
use crate::session::{self, ShareSession, SharedFile};
use crate::state::{now_ms, AppState, ReceivedFile, UiEvent};
use crate::util::ct_eq_str;
use crate::web;
use crate::zipstream::{self, ZipInput};

pub struct Running {
    pub port: u16,
    _mdns: Option<mdns_sd::ServiceDaemon>,
}

pub async fn serve(state: Arc<AppState>) -> std::io::Result<Running> {
    let want = state.config.read().port;
    let (listener, actual) = bind_lan(want).await?;
    state.bound_port.store(actual, Ordering::SeqCst);
    let incoming = state.config.read().inbox_dir.join(".incoming");
    let _ = tokio::fs::remove_dir_all(&incoming).await;
    let app = router(state.clone());
    tokio::spawn(async move {
        if let Err(err) = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        {
            tracing::error!("http server ended: {err}");
        }
    });
    spawn_aggregator(state.clone());
    let ip = {
        let pref = state.config.read().preferred_ip.clone();
        netinfo::primary_ipv4(pref.as_deref())
    };
    let mdns = crate::mdns_adv::advertise(&state.host_label, ip, actual).ok();
    tracing::info!(port = actual, "listening");
    Ok(Running {
        port: actual,
        _mdns: mdns,
    })
}

pub async fn spawn_test(state: Arc<AppState>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    state.bound_port.store(addr.port(), Ordering::SeqCst);
    let app = router(state.clone());
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    spawn_aggregator(state);
    addr
}

async fn bind_lan(port: u16) -> std::io::Result<(tokio::net::TcpListener, u16)> {
    let mut try_port = if port == 0 {
        crate::config::DEFAULT_PORT
    } else {
        port
    };
    for _ in 0..20 {
        match tokio::net::TcpListener::bind(("0.0.0.0", try_port)).await {
            Ok(listener) => return Ok((listener, try_port)),
            Err(_) => try_port = try_port.saturating_add(1).max(1),
        }
    }
    let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await?;
    let actual = listener.local_addr()?.port();
    Ok((listener, actual))
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/", get(home))
        .route("/w", get(pair_link))
        .route("/api/pair", post(pair))
        .route("/api/info", get(info))
        .route("/api/sessions", get(list_sessions))
        .route("/api/upload", post(upload_multipart))
        .route("/api/upload/raw", post(upload_raw))
        .route("/api/local/enqueue", post(local_enqueue))
        .route("/api/local/open-inbox", post(local_open))
        .route("/api/local/show", post(local_show))
        .route("/s/{id}", get(session_page))
        .route("/s/{id}/files/{fid}", get(download_file))
        .route("/s/{id}/zip", get(download_zip))
        .route("/s/{id}/progress", get(session_progress))
        .layer(DefaultBodyLimit::disable())
        .layer(middleware::from_fn(security_headers))
        .layer(middleware::from_fn_with_state(state.clone(), lan_only))
        .with_state(state)
}

fn spawn_aggregator(state: Arc<AppState>) {
    tokio::spawn(async move {
        loop {
            state.enqueue_notify.notified().await;
            loop {
                state.enqueue_bump.store(false, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(350)).await;
                if !state.enqueue_bump.swap(false, Ordering::SeqCst) {
                    break;
                }
            }
            let paths: Vec<PathBuf> = std::mem::take(&mut *state.pending_paths.lock());
            if paths.is_empty() {
                continue;
            }
            match session::session_from_paths(&paths) {
                Ok(session) => {
                    state.sessions.insert(session.clone());
                    if state.announce_shares.load(Ordering::Relaxed) {
                        let pref = state.config.read().preferred_ip.clone();
                        if let Some(ip) = netinfo::primary_ipv4(pref.as_deref()) {
                            println!(
                                "SHARE http://{ip}:{}/s/{}?k={}",
                                state.port(),
                                session.id,
                                session.key
                            );
                        }
                    }
                    state.emit(UiEvent::Session(session));
                }
                Err(session::CollectError::Empty) => {
                    state.emit(UiEvent::Status("empty".into()));
                }
                Err(session::CollectError::TooMany) => {
                    state.emit(UiEvent::Status("too_many".into()));
                }
                Err(session::CollectError::Io(err)) => state.emit(UiEvent::Status(err)),
            }
        }
    });
}

async fn lan_only(
    State(state): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    let allow_public = state.config.read().allow_public_peers;
    if !is_allowed_peer(addr.ip(), allow_public) {
        return (
            StatusCode::FORBIDDEN,
            "NearDrop only accepts local-network clients",
        )
            .into_response();
    }
    next.run(req).await
}

async fn security_headers(req: axum::extract::Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers.insert("cache-control", HeaderValue::from_static("no-store"));
    res
}

struct ApiError {
    status: StatusCode,
    code: &'static str,
}

impl ApiError {
    fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized",
        }
    }
    fn forbidden() -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
        }
    }
    fn bad() -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "bad_request",
        }
    }
    fn too_large() -> Self {
        Self {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            code: "too_large",
        }
    }
    fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({"ok": false, "error": self.code}))).into_response()
    }
}

#[derive(Deserialize)]
struct LangQuery {
    lang: Option<String>,
    k: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct PairBody {
    code: String,
}

#[derive(Deserialize)]
struct EnqueueBody {
    paths: Vec<String>,
}

async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "name": state.computer_name,
        "version": env!("CARGO_PKG_VERSION"),
        "proto": 1,
    }))
}

async fn home(
    State(state): State<Arc<AppState>>,
    Query(q): Query<LangQuery>,
    headers: HeaderMap,
) -> Response {
    let lang = resolve_lang(&headers, q.lang.as_deref());
    let paired = presented_token(&headers)
        .map(|t| state.device_ok(&t))
        .unwrap_or(false);
    let boot = if paired {
        app_boot(&state, lang)
    } else {
        json!({
            "mode": "pair",
            "lang": lang.code(),
            "name": state.computer_name,
            "t": web::strings_json(lang),
        })
    };
    html_response(web::render(&boot), lang)
}

async fn pair_link(State(state): State<Arc<AppState>>, Query(q): Query<LangQuery>) -> Response {
    let key = q.k.unwrap_or_default();
    if !state.device_ok(&key) {
        return ApiError::unauthorized().into_response();
    }
    let lang = q.lang.as_deref().map(Lang::parse).unwrap_or(Lang::Ru);
    let mut res = Redirect::temporary(&format!("/?lang={}", lang.code())).into_response();
    append_cookie(&mut res, &token_cookie(&state.config.read().device_token));
    append_cookie(&mut res, &lang_cookie(lang));
    res
}

async fn pair(State(state): State<Arc<AppState>>, Json(body): Json<PairBody>) -> Response {
    match state.pairing.verify(&body.code) {
        Ok(()) => {
            let token = state.config.read().device_token.clone();
            let mut res = Json(json!({"ok": true})).into_response();
            append_cookie(&mut res, &token_cookie(&token));
            res
        }
        Err(err) => {
            let (status, code) = match err {
                PairError::BadCode => (StatusCode::UNAUTHORIZED, "bad_code"),
                PairError::Expired => (StatusCode::UNAUTHORIZED, "expired"),
                PairError::Used => (StatusCode::UNAUTHORIZED, "used"),
                PairError::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            };
            (status, Json(json!({"ok": false, "error": code}))).into_response()
        }
    }
}

async fn info(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_device(&state, &headers)?;
    Ok(Json(json!({
        "ok": true,
        "name": state.computer_name,
        "host": format!("{}.local", state.host_label),
        "port": state.port(),
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

async fn list_sessions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_device(&state, &headers)?;
    let sessions: Vec<_> = state
        .sessions
        .list()
        .iter()
        .map(|s| session_json(s))
        .collect();
    Ok(Json(json!({"ok": true, "sessions": sessions})))
}

async fn upload_raw(
    State(state): State<Arc<AppState>>,
    Query(q): Query<LangQuery>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<Value>, ApiError> {
    require_device(&state, &headers)?;
    reject_declared_length(&headers, max_upload(&state))?;
    let name = filename_from(&headers, q.name.as_deref());
    let saved = save_body(&state, name, body).await?;
    state.push_received(vec![saved.clone()]);
    Ok(Json(
        json!({"ok": true, "saved": [{"name": saved.name, "bytes": saved.bytes}]}),
    ))
}

async fn upload_multipart(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<Value>, ApiError> {
    require_device(&state, &headers)?;
    reject_declared_length(&headers, max_upload(&state))?;
    let max = max_upload(&state);
    let inbox = state.config.read().inbox_dir.clone();
    let mut saved = Vec::new();
    while let Some(field) = multipart.next_field().await.map_err(|_| ApiError::bad())? {
        let is_file = field.file_name().is_some()
            || field.name() == Some("file")
            || field.name() == Some("files");
        if !is_file {
            continue;
        }
        let name = field
            .file_name()
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback_name(None));
        let name = sanitize::file_name(&name);
        match stream_field(&inbox, name, field, max).await {
            Ok(file) => saved.push(file),
            Err(err) => return Err(err),
        }
    }
    if saved.is_empty() {
        return Err(ApiError::bad());
    }
    let body = json!({
        "ok": true,
        "saved": saved.iter().map(|f| json!({"name": f.name, "bytes": f.bytes})).collect::<Vec<_>>(),
    });
    state.push_received(saved);
    Ok(Json(body))
}

async fn local_enqueue(
    State(state): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<EnqueueBody>,
) -> Result<Json<Value>, ApiError> {
    require_local(&state, addr, &headers)?;
    let paths = body
        .paths
        .into_iter()
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    state.enqueue_paths(paths);
    Ok(Json(json!({"ok": true})))
}

async fn local_open(
    State(state): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_local(&state, addr, &headers)?;
    state.emit(UiEvent::OpenInbox);
    Ok(Json(json!({"ok": true})))
}

async fn local_show(
    State(state): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_local(&state, addr, &headers)?;
    state.emit(UiEvent::Show);
    Ok(Json(json!({"ok": true})))
}

async fn session_page(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<LangQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let lang = resolve_lang(&headers, q.lang.as_deref());
    let session = require_session(&state, &id, q.k.as_deref(), &headers)?;
    let boot = json!({
        "mode": "session",
        "lang": lang.code(),
        "name": state.computer_name,
        "session": session_json(&session),
        "t": web::strings_json(lang),
    });
    Ok(html_response(web::render(&boot), lang))
}

async fn session_progress(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<LangQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let session = require_session(&state, &id, q.k.as_deref(), &headers)?;
    Ok(Json(json!({
        "ok": true,
        "files": session.files.iter().map(|f| json!({
            "id": f.id,
            "name": f.name,
            "bytes": f.size,
            "sent": f.sent(),
        })).collect::<Vec<_>>(),
        "zip_sent": session.zip_sent.load(Ordering::Relaxed),
    })))
}

async fn download_file(
    State(state): State<Arc<AppState>>,
    Path((id, fid)): Path<(String, String)>,
    Query(q): Query<LangQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let session = require_session(&state, &id, q.k.as_deref(), &headers)?;
    let file = session.file(&fid).ok_or_else(ApiError::not_found)?;
    send_file(file, &headers).await
}

async fn download_zip(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<LangQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let session = require_session(&state, &id, q.k.as_deref(), &headers)?;
    let inputs: Vec<ZipInput> = session
        .files
        .iter()
        .map(|f| ZipInput {
            name: f.name.clone(),
            path: f.path.clone(),
        })
        .collect();
    let (writer, reader) = tokio::io::duplex(128 * 1024);
    let tracked = session.clone();
    tokio::spawn(async move {
        let mut writer = CountWrite {
            inner: writer,
            session: tracked,
        };
        if let Err(err) = zipstream::write_stored_zip(&mut writer, &inputs).await {
            tracing::warn!("zip stream: {err}");
        }
    });
    let body = Body::from_stream(ReaderStream::new(reader));
    let mut res = Response::new(body);
    *res.status_mut() = StatusCode::OK;
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"NearDrop.zip\""),
    );
    Ok(res)
}

async fn send_file(file: Arc<SharedFile>, headers: &HeaderMap) -> Result<Response, ApiError> {
    let size = file.size;
    let range_header = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let (start, end, partial) = match range_header.as_deref() {
        None => (0, size.saturating_sub(1), false),
        Some(h) if h.contains(',') => (0, size.saturating_sub(1), false),
        Some(h) => match parse_range(h, size) {
            Some((s, e)) => (s, e, true),
            None => {
                return Ok((
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{size}"))],
                )
                    .into_response());
            }
        },
    };
    if size == 0 {
        let mut res = Response::new(Body::empty());
        *res.status_mut() = StatusCode::OK;
        res.headers_mut()
            .insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
        res.headers_mut().insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&content_disposition(&file.name))
                .unwrap_or_else(|_| HeaderValue::from_static("attachment")),
        );
        file.note_sent(0);
        return Ok(res);
    }
    let len = end - start + 1;
    let mut fs = tokio::fs::File::open(&file.path)
        .await
        .map_err(|_| ApiError::not_found())?;
    fs.seek(std::io::SeekFrom::Start(start))
        .await
        .map_err(|_| ApiError::bad())?;
    let limited = fs.take(len);
    let reader = ProgressRead {
        inner: limited,
        file: file.clone(),
        pos: start,
    };
    let body = Body::from_stream(ReaderStream::new(reader));
    let mut res = Response::new(body);
    *res.status_mut() = if partial {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let mime = mime_guess::from_path(&file.name)
        .first_raw()
        .unwrap_or("application/octet-stream");
    let headers = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&content_disposition(&file.name)) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
        headers.insert(header::CONTENT_LENGTH, v);
    }
    if partial {
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
            headers.insert(header::CONTENT_RANGE, v);
        }
    }
    Ok(res)
}

struct ProgressRead<R> {
    inner: R,
    file: Arc<SharedFile>,
    pos: u64,
}

impl<R: AsyncRead + Unpin> AsyncRead for ProgressRead<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let poll = Pin::new(&mut this.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &poll {
            let n = buf.filled().len().saturating_sub(before);
            if n > 0 {
                this.pos += n as u64;
                this.file.note_sent(this.pos);
            }
        }
        poll
    }
}

struct CountWrite<W> {
    inner: W,
    session: Arc<ShareSession>,
}

impl<W: AsyncWrite + Unpin> AsyncWrite for CountWrite<W> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, buf) {
            Poll::Ready(Ok(n)) => {
                this.session.zip_sent.fetch_add(n as u64, Ordering::Relaxed);
                Poll::Ready(Ok(n))
            }
            other => other,
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

async fn save_body(state: &AppState, name: String, body: Body) -> Result<ReceivedFile, ApiError> {
    let inbox = state.config.read().inbox_dir.clone();
    let max = max_upload(state);
    let incoming = inbox.join(".incoming");
    tokio::fs::create_dir_all(&incoming)
        .await
        .map_err(|_| ApiError::bad())?;
    let partial = incoming.join(format!("{}.partial", crate::util::random_hex(8)));
    let mut file = match tokio::fs::File::create(&partial).await {
        Ok(f) => f,
        Err(_) => return Err(ApiError::bad()),
    };
    let mut body = body;
    let mut total = 0u64;
    loop {
        match body.frame().await {
            Some(Ok(frame)) => {
                if let Ok(bytes) = frame.into_data() {
                    total += bytes.len() as u64;
                    if total > max {
                        drop(file);
                        let _ = tokio::fs::remove_file(&partial).await;
                        return Err(ApiError::too_large());
                    }
                    if file.write_all(&bytes).await.is_err() {
                        drop(file);
                        let _ = tokio::fs::remove_file(&partial).await;
                        return Err(ApiError::bad());
                    }
                }
            }
            Some(Err(_)) => {
                drop(file);
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(ApiError::bad());
            }
            None => break,
        }
    }
    let _ = file.sync_all().await;
    drop(file);
    finish_upload(&inbox, &partial, &name, total).await
}

async fn stream_field(
    inbox: &std::path::Path,
    name: String,
    mut field: axum::extract::multipart::Field<'_>,
    max: u64,
) -> Result<ReceivedFile, ApiError> {
    let incoming = inbox.join(".incoming");
    tokio::fs::create_dir_all(&incoming)
        .await
        .map_err(|_| ApiError::bad())?;
    let partial = incoming.join(format!("{}.partial", crate::util::random_hex(8)));
    let mut file = tokio::fs::File::create(&partial)
        .await
        .map_err(|_| ApiError::bad())?;
    let mut total = 0u64;
    loop {
        match field.chunk().await {
            Ok(Some(chunk)) => {
                total += chunk.len() as u64;
                if total > max {
                    drop(file);
                    let _ = tokio::fs::remove_file(&partial).await;
                    return Err(ApiError::too_large());
                }
                if file.write_all(&chunk).await.is_err() {
                    drop(file);
                    let _ = tokio::fs::remove_file(&partial).await;
                    return Err(ApiError::bad());
                }
            }
            Ok(None) => break,
            Err(_) => {
                drop(file);
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(ApiError::bad());
            }
        }
    }
    let _ = file.sync_all().await;
    drop(file);
    finish_upload(inbox, &partial, &name, total).await
}

async fn finish_upload(
    inbox: &std::path::Path,
    partial: &std::path::Path,
    name: &str,
    total: u64,
) -> Result<ReceivedFile, ApiError> {
    tokio::fs::create_dir_all(inbox)
        .await
        .map_err(|_| ApiError::bad())?;
    let dest = sanitize::unique_path(inbox, name);
    if tokio::fs::rename(partial, &dest).await.is_err() {
        let _ = tokio::fs::remove_file(partial).await;
        return Err(ApiError::bad());
    }
    let saved_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .to_string();
    tracing::info!(file = %saved_name, bytes = total, "received");
    Ok(ReceivedFile {
        name: saved_name,
        bytes: total,
        path: dest,
        at_ms: now_ms(),
    })
}

fn max_upload(state: &AppState) -> u64 {
    state.config.read().max_upload_bytes
}

fn reject_declared_length(headers: &HeaderMap, max: u64) -> Result<(), ApiError> {
    if let Some(len) = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
    {
        if len > max {
            return Err(ApiError::too_large());
        }
    }
    Ok(())
}

fn filename_from(headers: &HeaderMap, query_name: Option<&str>) -> String {
    if let Some(raw) = query_name.filter(|s| !s.is_empty()) {
        let decoded = urlencoding::decode(raw)
            .map(|s| s.into_owned())
            .unwrap_or_else(|_| raw.to_string());
        return sanitize::file_name(&decoded);
    }
    if let Some(raw) = headers.get("x-filename").and_then(|v| v.to_str().ok()) {
        let decoded = urlencoding::decode(raw)
            .map(|s| s.into_owned())
            .unwrap_or_else(|_| raw.to_string());
        if !decoded.trim().is_empty() {
            return sanitize::file_name(&decoded);
        }
    }
    let mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    fallback_name(mime)
}

fn fallback_name(mime: Option<&str>) -> String {
    let ext = extension_for_mime(mime.unwrap_or(""));
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    format!("file-{stamp}{ext}")
}

fn parse_range(header: &str, size: u64) -> Option<(u64, u64)> {
    if size == 0 {
        return None;
    }
    let rest = header.trim().strip_prefix("bytes=")?;
    if rest.contains(',') {
        return None;
    }
    if let Some(suffix) = rest.strip_prefix('-') {
        let n: u64 = suffix.parse().ok()?;
        if n == 0 {
            return None;
        }
        let n = n.min(size);
        return Some((size - n, size - 1));
    }
    let (start_s, end_s) = rest.split_once('-')?;
    let start: u64 = start_s.parse().ok()?;
    if start >= size {
        return None;
    }
    let end = if end_s.is_empty() {
        size - 1
    } else {
        end_s.parse::<u64>().ok()?.min(size - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn content_disposition(name: &str) -> String {
    let leaf = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let ascii: String = leaf
        .chars()
        .map(|c| {
            if c.is_ascii() && c != '"' && c != '\\' && !c.is_control() {
                c
            } else {
                '_'
            }
        })
        .collect();
    let enc = urlencoding::encode(leaf);
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{enc}")
}

fn presented_token(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers
        .get("x-neardrop-token")
        .and_then(|v| v.to_str().ok())
    {
        let t = v.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    cookie_value(headers, "nd_token")
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    let prefix = format!("{name}=");
    for part in cookie.split(';') {
        let part = part.trim();
        if let Some(val) = part.strip_prefix(&prefix) {
            let val = val.trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

fn require_device(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    match presented_token(headers) {
        Some(token) if state.device_ok(&token) => Ok(()),
        _ => Err(ApiError::unauthorized()),
    }
}

fn require_local(state: &AppState, addr: SocketAddr, headers: &HeaderMap) -> Result<(), ApiError> {
    if !addr.ip().is_loopback() {
        return Err(ApiError::forbidden());
    }
    let presented = headers
        .get("x-neardrop-local")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ct_eq_str(presented, &state.local_secret) {
        Ok(())
    } else {
        Err(ApiError::unauthorized())
    }
}

fn require_session(
    state: &AppState,
    id: &str,
    key: Option<&str>,
    headers: &HeaderMap,
) -> Result<Arc<ShareSession>, ApiError> {
    let session = state.sessions.get(id).ok_or_else(ApiError::not_found)?;
    let key_ok = key.map(|k| session.authorize(k)).unwrap_or(false);
    let dev_ok = presented_token(headers)
        .map(|t| state.device_ok(&t))
        .unwrap_or(false);
    if key_ok || dev_ok {
        session.touch();
        Ok(session)
    } else {
        Err(ApiError::unauthorized())
    }
}

fn resolve_lang(headers: &HeaderMap, query: Option<&str>) -> Lang {
    if let Some(q) = query {
        return Lang::parse(q);
    }
    if let Some(c) = cookie_value(headers, "nd_lang") {
        return Lang::parse(&c);
    }
    Lang::Ru
}

fn app_boot(state: &AppState, lang: Lang) -> Value {
    let pref = state.config.read().preferred_ip.clone();
    let token = state.config.read().device_token.clone();
    let ip = netinfo::primary_ipv4(pref.as_deref());
    let base = ip
        .map(|ip| format!("http://{ip}:{}", state.port()))
        .unwrap_or_default();
    let sessions: Vec<_> = state
        .sessions
        .list()
        .iter()
        .map(|s| session_json(s))
        .collect();
    json!({
        "mode": "app",
        "lang": lang.code(),
        "name": state.computer_name,
        "host": format!("{}.local", state.host_label),
        "base": base,
        "token": token,
        "sessions": sessions,
        "t": web::strings_json(lang),
    })
}

fn session_json(session: &ShareSession) -> Value {
    json!({
        "id": session.id,
        "key": session.key,
        "files": session.files.iter().map(|f| json!({
            "id": f.id,
            "name": f.name,
            "bytes": f.size,
            "sent": f.sent(),
        })).collect::<Vec<_>>(),
    })
}

fn html_response(body: String, lang: Lang) -> Response {
    let mut res = Response::new(Body::from(body));
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    res.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'self'",
        ),
    );
    append_cookie(&mut res, &lang_cookie(lang));
    res
}

fn token_cookie(token: &str) -> String {
    format!("nd_token={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age=31536000")
}

fn lang_cookie(lang: Lang) -> String {
    format!(
        "nd_lang={}; SameSite=Lax; Path=/; Max-Age=31536000",
        lang.code()
    )
}

fn append_cookie(res: &mut Response, cookie: &str) {
    if let Ok(value) = HeaderValue::from_str(cookie) {
        res.headers_mut().append(header::SET_COOKIE, value);
    }
}
