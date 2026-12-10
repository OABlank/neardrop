use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, RwLock};
use tokio::sync::Notify;

use crate::config::Config;
use crate::pairing::Pairing;
use crate::session::{SessionStore, ShareSession};
use crate::util::{ct_eq_str, random_hex};

#[derive(Clone, Debug)]
pub struct ReceivedFile {
    pub name: String,
    pub bytes: u64,
    pub path: PathBuf,
    pub at_ms: u64,
}

#[derive(Debug)]
pub enum UiEvent {
    Received(Vec<ReceivedFile>),
    Session(Arc<ShareSession>),
    OpenInbox,
    Show,
    Status(String),
}

pub struct AppState {
    pub config: RwLock<Config>,
    pub pairing: Pairing,
    pub sessions: SessionStore,
    pub received: Mutex<Vec<ReceivedFile>>,
    pub local_secret: String,
    pub ui_tx: Mutex<Option<Sender<UiEvent>>>,
    pub pending_paths: Mutex<Vec<PathBuf>>,
    pub enqueue_notify: Notify,
    pub enqueue_bump: AtomicBool,
    pub bound_port: AtomicU16,
    pub announce_shares: AtomicBool,
    pub computer_name: String,
    pub host_label: String,
}

impl AppState {
    pub fn new(config: Config, ui_tx: Sender<UiEvent>) -> Arc<Self> {
        Arc::new(Self {
            computer_name: crate::netinfo::pretty_name(),
            host_label: crate::netinfo::computer_label(),
            config: RwLock::new(config),
            pairing: Pairing::new(),
            sessions: SessionStore::new(),
            received: Mutex::new(Vec::new()),
            local_secret: random_hex(24),
            ui_tx: Mutex::new(Some(ui_tx)),
            pending_paths: Mutex::new(Vec::new()),
            enqueue_notify: Notify::new(),
            enqueue_bump: AtomicBool::new(false),
            bound_port: AtomicU16::new(0),
            announce_shares: AtomicBool::new(false),
        })
    }

    pub fn for_test(dir: &std::path::Path) -> Arc<Self> {
        let (tx, rx) = std::sync::mpsc::channel();
        // Keep the receiver alive so sends succeed; tests may also drop it.
        std::mem::forget(rx);
        let cfg = Config::ephemeral(dir);
        Self::new(cfg, tx)
    }

    pub fn emit(&self, event: UiEvent) {
        if let Some(tx) = self.ui_tx.lock().as_ref() {
            let _ = tx.send(event);
        }
    }

    pub fn device_ok(&self, presented: &str) -> bool {
        let token = self.config.read().device_token.clone();
        let presented = presented.trim();
        if presented.len() != token.len() {
            return false;
        }
        ct_eq_str(&presented.to_ascii_lowercase(), &token)
    }

    pub fn port(&self) -> u16 {
        let bound = self.bound_port.load(Ordering::Relaxed);
        if bound == 0 {
            self.config.read().port
        } else {
            bound
        }
    }

    pub fn enqueue_paths(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.pending_paths.lock().extend(paths);
        self.enqueue_bump.store(true, Ordering::SeqCst);
        self.enqueue_notify.notify_one();
    }

    pub fn push_received(&self, files: Vec<ReceivedFile>) {
        if files.is_empty() {
            return;
        }
        let mut g = self.received.lock();
        for f in files.iter().cloned() {
            g.insert(0, f);
        }
        g.truncate(40);
        drop(g);
        self.emit(UiEvent::Received(files));
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
