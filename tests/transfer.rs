use std::time::Duration;

use neardrop::config::Config;
use neardrop::server;
use neardrop::state::AppState;

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap()
}

async fn boot() -> (
    reqwest::Client,
    String,
    String,
    tempfile::TempDir,
    std::sync::Arc<AppState>,
) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::for_test(dir.path());
    // Shrink the upload cap in one test via the returned state; default is huge.
    let addr = server::spawn_test(state.clone()).await;
    let base = format!("http://{addr}");
    let http = client();
    for _ in 0..50 {
        if http
            .get(format!("{base}/health"))
            .send()
            .await
            .ok()
            .filter(|r| r.status().is_success())
            .is_some()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let token = state.config.read().device_token.clone();
    (http, base, token, dir, state)
}

#[tokio::test]
async fn health_and_pair_and_page() {
    let (http, base, _token, _dir, state) = boot().await;
    let health = http.get(format!("{base}/health")).send().await.unwrap();
    assert!(health.status().is_success());
    let body: serde_json::Value = health.json().await.unwrap();
    assert_eq!(body["ok"], true);
    assert!(body.get("device_token").is_none());

    let page = http.get(format!("{base}/")).send().await.unwrap();
    let html = page.text().await.unwrap();
    assert!(html.contains("Подключить"));
    assert!(!html.contains("googleapis"));

    let (code, _) = state.pairing.current();
    let bad = http
        .post(format!("{base}/api/pair"))
        .json(&serde_json::json!({"code": "AAAAAAAA"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 401);

    let ok = http
        .post(format!("{base}/api/pair"))
        .json(&serde_json::json!({"code": code}))
        .send()
        .await
        .unwrap();
    assert!(ok.status().is_success());
    let cookie = ok
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(cookie.contains("nd_token="));
    let again = http
        .post(format!("{base}/api/pair"))
        .json(&serde_json::json!({"code": code}))
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 401);
}

#[tokio::test]
async fn upload_requires_token_and_keeps_bytes() {
    let (http, base, token, dir, state) = boot().await;
    let payload = b"hello-iphone".to_vec();
    let denied = http
        .post(format!("{base}/api/upload/raw"))
        .header("X-Filename", "note.txt")
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 401);

    let ok = http
        .post(format!("{base}/api/upload/raw"))
        .header("X-NearDrop-Token", &token)
        .header("X-Filename", urlencoding::encode("фото.jpg").to_string())
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert!(
        ok.status().is_success(),
        "{}",
        ok.text().await.unwrap_or_default()
    );
    let inbox = state.config.read().inbox_dir.clone();
    let saved = inbox.join("фото.jpg");
    assert_eq!(std::fs::read(&saved).unwrap(), payload);

    let evil = http
        .post(format!("{base}/api/upload/raw"))
        .header("X-NearDrop-Token", &token)
        .header(
            "X-Filename",
            urlencoding::encode(r"..\..\..\evil.txt").to_string(),
        )
        .body(b"nope".to_vec())
        .send()
        .await
        .unwrap();
    assert!(evil.status().is_success());
    assert!(!dir.path().join("evil.txt").exists());
    let inbox_files: Vec<_> = std::fs::read_dir(&inbox)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(inbox_files.iter().any(|n| n.contains("evil")));
    assert!(inbox_files.iter().all(|n| !n.contains("..")));
}

#[tokio::test]
async fn multipart_two_files_and_oversize() {
    let (http, base, token, _dir, state) = boot().await;
    let part = reqwest::multipart::Part::bytes(b"abcdef".to_vec()).file_name("a.txt");
    let part2 = reqwest::multipart::Part::bytes(b"xyz".to_vec()).file_name("b.txt");
    let form = reqwest::multipart::Form::new()
        .part("file", part)
        .part("file", part2);
    let ok = http
        .post(format!("{base}/api/upload"))
        .header("X-NearDrop-Token", &token)
        .multipart(form)
        .send()
        .await
        .unwrap();
    assert!(ok.status().is_success(), "{:?}", ok.text().await);
    let inbox = state.config.read().inbox_dir.clone();
    assert_eq!(std::fs::read(inbox.join("a.txt")).unwrap(), b"abcdef");
    assert_eq!(std::fs::read(inbox.join("b.txt")).unwrap(), b"xyz");

    state.config.write().max_upload_bytes = 64;
    let big = vec![9u8; 200];
    let denied = http
        .post(format!("{base}/api/upload/raw"))
        .header("X-NearDrop-Token", &token)
        .header("X-Filename", "big.bin")
        .body(big)
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 413);
    assert!(!inbox.join("big.bin").exists());
}

#[tokio::test]
async fn share_download_range_zip_and_reject() {
    let (http, base, token, dir, state) = boot().await;
    let file = dir.path().join("movie.mp4");
    let bytes: Vec<u8> = (0..200u8).cycle().take(8_000).collect();
    std::fs::write(&file, &bytes).unwrap();
    state.enqueue_paths(vec![file]);
    let session = wait_session(&state).await;
    let wrong = http
        .get(format!("{base}/s/{}/files/0?k=nope", session.id))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), 401);

    let url = format!("{base}/s/{}/files/0?k={}", session.id, session.key);
    let full = http.get(&url).send().await.unwrap();
    assert_eq!(full.status(), 200);
    assert_eq!(full.bytes().await.unwrap().as_ref(), bytes.as_slice());
    assert_eq!(session.files[0].sent(), bytes.len() as u64);

    let partial = http
        .get(&url)
        .header("Range", "bytes=0-3")
        .send()
        .await
        .unwrap();
    assert_eq!(partial.status(), 206);
    assert_eq!(partial.bytes().await.unwrap().as_ref(), &bytes[..4]);

    let zip = http
        .get(format!("{base}/s/{}/zip?k={}", session.id, session.key))
        .send()
        .await
        .unwrap();
    assert_eq!(zip.status(), 200);
    let zbytes = zip.bytes().await.unwrap();
    let members = neardrop::zipstream::read_stored_members(&zbytes);
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].1, bytes);

    // Device token can also list the session.
    let list = http
        .get(format!("{base}/api/sessions"))
        .header("X-NearDrop-Token", &token)
        .send()
        .await
        .unwrap();
    assert!(list.status().is_success());
    let body: serde_json::Value = list.json().await.unwrap();
    assert_eq!(body["sessions"][0]["id"], session.id);
}

#[tokio::test]
async fn large_raw_upload_streams() {
    let (http, base, token, _dir, state) = boot().await;
    let payload = vec![7u8; 3 * 1024 * 1024];
    let ok = http
        .post(format!("{base}/api/upload/raw"))
        .header("X-NearDrop-Token", &token)
        .header("X-Filename", "clip.bin")
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert!(ok.status().is_success(), "{}", ok.status());
    let saved = std::fs::read(state.config.read().inbox_dir.join("clip.bin")).unwrap();
    assert_eq!(saved.len(), payload.len());
    assert_eq!(saved[0], 7);
    assert_eq!(saved[saved.len() - 1], 7);
}

#[tokio::test]
async fn local_enqueue_rejects_missing_secret() {
    let (http, base, _token, dir, _state) = boot().await;
    let path = dir.path().join("one.txt");
    std::fs::write(&path, b"1").unwrap();
    let denied = http
        .post(format!("{base}/api/local/enqueue"))
        .json(&serde_json::json!({"paths": [path.display().to_string()]}))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 401);
}

#[test]
fn config_roundtrip_keeps_token() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::fresh(dir.path());
    cfg.inbox_dir = dir.path().join("in");
    cfg.save().unwrap();
    let loaded = Config::load(dir.path()).unwrap();
    assert_eq!(loaded.device_token, cfg.device_token);
    assert_eq!(loaded.language, "ru");
}

async fn wait_session(state: &AppState) -> std::sync::Arc<neardrop::session::ShareSession> {
    for _ in 0..50 {
        if let Some(session) = state.sessions.list().into_iter().next() {
            return session;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    panic!("session was not created");
}
