#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod gui;

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;

use clap::Parser;
use neardrop::config::{self, Config};
use neardrop::platform;
use neardrop::state::{AppState, UiEvent};
use serde::Deserialize;

#[derive(Parser, Debug)]
#[command(
    name = "neardrop",
    version,
    about = "NearDrop — обмен файлами с iPhone по локальной сети / LAN file exchange with an iPhone"
)]
struct Cli {
    /// Queue files for the iPhone (Explorer and Send To).
    #[arg(long)]
    send: bool,
    /// Open the inbox folder.
    #[arg(long)]
    open_inbox: bool,
    /// Register the Explorer entry and exit.
    #[arg(long)]
    register: bool,
    /// Remove the Explorer entry and exit.
    #[arg(long)]
    unregister: bool,
    /// Add a private-network firewall rule. Invoked elevated.
    #[arg(long)]
    install_firewall: bool,
    /// Run the server without a window.
    #[arg(long)]
    headless: bool,
    /// Screenshot fixture: sample files and a partly filled transfer.
    #[arg(long, hide = true)]
    demo: bool,
    /// Override the config directory.
    #[arg(long)]
    config_dir: Option<PathBuf>,
    /// Files from Send To, the context menu, or a protocol URL.
    #[arg(num_args = 0..)]
    paths: Vec<PathBuf>,
}

#[derive(Deserialize)]
struct InstanceFile {
    port: u16,
    secret: String,
}

fn main() -> ExitCode {
    if let Err(err) = real_main() {
        eprintln!("NearDrop: {err}");
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn real_main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let _log = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("neardrop=info,mdns_sd=warn")
            }),
        )
        .with_target(false)
        .try_init();

    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("neardrop.exe"));
    if cli.install_firewall {
        platform::install_firewall_rule(&exe)?;
        return Ok(());
    }
    if cli.unregister {
        platform::unregister_shell()?;
        platform::set_startup(false, &exe)?;
        return Ok(());
    }

    let dir = cli
        .config_dir
        .clone()
        .unwrap_or_else(config::default_config_dir);
    fs::create_dir_all(&dir)?;
    let mut cfg = Config::load(&dir)?;
    if cli.demo {
        cfg.inbox_dir = dir.join("inbox");
        fs::create_dir_all(&cfg.inbox_dir)?;
        cfg.language = "ru".to_string();
        cfg.save()?;
    }
    if cli.register {
        platform::register_shell(&exe, neardrop::i18n::texts(cfg.lang()).menu_send)?;
        return Ok(());
    }

    let open_inbox = cli.open_inbox || cli.paths.iter().any(|p| is_open_arg(p));
    let send_paths: Vec<PathBuf> = cli
        .paths
        .iter()
        .filter(|p| !is_open_arg(p))
        .cloned()
        .collect();
    let want_send = cli.send || !send_paths.is_empty();

    if let Some(primary) = try_primary(&dir) {
        let _hold = primary;
        let (tx, rx) = mpsc::channel();
        let state = AppState::new(cfg.clone(), tx);
        if cli.headless || cli.demo {
            state
                .announce_shares
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let rt = tokio::runtime::Runtime::new()?;
        let running = rt.block_on(neardrop::server::serve(state.clone()))?;
        write_instance(&dir, running.port, &state.local_secret)?;
        let _clear = ClearInstance(dir.clone());

        if cfg.shell_integration {
            let _ = platform::register_shell(&exe, neardrop::i18n::texts(cfg.lang()).menu_send);
        }
        if cfg.run_at_startup {
            let _ = platform::set_startup(true, &exe);
        }

        if want_send {
            state.enqueue_paths(if cli.demo && send_paths.is_empty() {
                demo_files(&dir)
            } else {
                send_paths
            });
        } else if cli.demo {
            seed_recent(&state, &dir);
            state.enqueue_paths(demo_files(&dir));
        }
        if open_inbox {
            platform::open_folder(&cfg.inbox_dir);
        }

        if cli.headless {
            let _ = std::thread::spawn(move || while rx.recv().is_ok() {});
            rt.block_on(async {
                let _ = tokio::signal::ctrl_c().await;
            });
            return Ok(());
        }
        gui::run(state, rx, cli.demo)?;
        Ok(())
    } else {
        let inst = read_instance(&dir).ok_or("NearDrop is starting, try again")?;
        if want_send {
            let body = serde_json::json!({
                "paths": send_paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>()
            })
            .to_string();
            if !local_post(inst.port, &inst.secret, "/api/local/enqueue", &body) {
                return Err("could not reach the running NearDrop".into());
            }
        }
        if open_inbox && !local_post(inst.port, &inst.secret, "/api/local/open-inbox", "{}") {
            return Err("could not reach the running NearDrop".into());
        }
        if !want_send
            && !open_inbox
            && !local_post(inst.port, &inst.secret, "/api/local/show", "{}")
        {
            return Err("could not reach the running NearDrop".into());
        }
        Ok(())
    }
}

struct ClearInstance(PathBuf);
impl Drop for ClearInstance {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("instance.json"));
    }
}

struct Primary {
    _guard: fd_lock::RwLockWriteGuard<'static, std::fs::File>,
}

fn try_primary(dir: &Path) -> Option<Primary> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("instance.lock"))
        .ok()?;
    let lock = Box::leak(Box::new(fd_lock::RwLock::new(file)));
    let guard = lock.try_write().ok()?;
    Some(Primary { _guard: guard })
}

fn write_instance(dir: &Path, port: u16, secret: &str) -> std::io::Result<()> {
    let body = serde_json::json!({
        "port": port,
        "secret": secret,
        "pid": std::process::id(),
    });
    let path = dir.join("instance.json");
    fs::write(&path, body.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn read_instance(dir: &Path) -> Option<InstanceFile> {
    for _ in 0..40 {
        if let Ok(text) = fs::read_to_string(dir.join("instance.json")) {
            if let Ok(parsed) = serde_json::from_str::<InstanceFile>(&text) {
                return Some(parsed);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

fn local_post(port: u16, secret: &str, path: &str, body: &str) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_millis(800)) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nX-NearDrop-Local: {secret}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 256];
    let n = stream.read(&mut buf).unwrap_or(0);
    let text = String::from_utf8_lossy(&buf[..n]);
    text.contains("200")
}

fn is_open_arg(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with("neardrop:")
}

fn demo_files(dir: &Path) -> Vec<PathBuf> {
    let folder = dir.join("demo-files");
    let _ = fs::create_dir_all(&folder);
    let photo = folder.join("IMG_2048.jpg");
    let video = folder.join("clip.mov");
    if !photo.exists() {
        let _ = fs::write(&photo, vec![0u8; 240_000]);
    }
    if !video.exists() {
        let _ = fs::write(&video, vec![1u8; 1_200_000]);
    }
    vec![photo, video]
}

fn seed_recent(state: &AppState, dir: &Path) {
    let inbox = state.config.read().inbox_dir.clone();
    let _ = fs::create_dir_all(&inbox);
    let sample = inbox.join("photo.jpg");
    if !sample.exists() {
        let _ = fs::write(&sample, vec![2u8; 80_000]);
    }
    state.received.lock().push(neardrop::state::ReceivedFile {
        name: "photo.jpg".into(),
        bytes: 80_000,
        path: sample,
        at_ms: neardrop::state::now_ms(),
    });
    let _ = dir;
}

// Silence unused import if the GUI event type is only constructed inside the library.
#[allow(dead_code)]
fn _touch(event: UiEvent) -> UiEvent {
    event
}
