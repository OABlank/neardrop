use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::sanitize::zip_name;
use crate::util::{ct_eq_str, random_b64, random_hex};

pub const SESSION_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_FILES: usize = 5_000;

#[derive(Debug)]
pub struct SharedFile {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub bytes_sent: AtomicU64,
}

impl SharedFile {
    pub fn note_sent(&self, absolute_end: u64) {
        let mut cur = self.bytes_sent.load(Ordering::Relaxed);
        while absolute_end > cur {
            match self.bytes_sent.compare_exchange_weak(
                cur,
                absolute_end,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(v) => cur = v,
            }
        }
    }

    pub fn sent(&self) -> u64 {
        self.bytes_sent.load(Ordering::Relaxed).min(self.size)
    }
}

#[derive(Debug)]
pub struct ShareSession {
    pub id: String,
    pub key: String,
    pub files: Vec<Arc<SharedFile>>,
    pub created: Instant,
    last_used: Mutex<Instant>,
    pub zip_sent: AtomicU64,
}

impl ShareSession {
    pub fn touch(&self) {
        *self.last_used.lock() = Instant::now();
    }

    pub fn expired(&self) -> bool {
        self.last_used.lock().elapsed() > SESSION_TTL
    }

    pub fn authorize(&self, key: &str) -> bool {
        ct_eq_str(key, &self.key)
    }

    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    pub fn file(&self, id: &str) -> Option<Arc<SharedFile>> {
        self.files.iter().find(|f| f.id == id).cloned()
    }
}

#[derive(Debug)]
pub enum CollectError {
    Empty,
    TooMany,
    Io(String),
}

pub struct SessionStore {
    inner: Mutex<Vec<Arc<ShareSession>>>,
}

impl SessionStore {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Vec::new()),
        }
    }

    pub fn insert(&self, session: Arc<ShareSession>) {
        let mut g = self.inner.lock();
        g.retain(|s| !s.expired());
        g.push(session);
    }

    pub fn get(&self, id: &str) -> Option<Arc<ShareSession>> {
        let g = self.inner.lock();
        g.iter().find(|s| s.id == id && !s.expired()).cloned()
    }

    pub fn remove(&self, id: &str) {
        self.inner.lock().retain(|s| s.id != id);
    }

    pub fn list(&self) -> Vec<Arc<ShareSession>> {
        let mut g = self.inner.lock();
        g.retain(|s| !s.expired());
        g.clone()
    }
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}

pub fn session_from_paths(paths: &[PathBuf]) -> Result<Arc<ShareSession>, CollectError> {
    let mut files = Vec::new();
    for path in paths {
        collect(path, &mut files)?;
        if files.len() > MAX_FILES {
            return Err(CollectError::TooMany);
        }
    }
    if files.is_empty() {
        return Err(CollectError::Empty);
    }
    let shared = files
        .into_iter()
        .enumerate()
        .map(|(i, (name, path, size))| {
            Arc::new(SharedFile {
                id: i.to_string(),
                name,
                path,
                size,
                bytes_sent: AtomicU64::new(0),
            })
        })
        .collect();
    let now = Instant::now();
    Ok(Arc::new(ShareSession {
        id: random_hex(8),
        key: random_b64(18),
        files: shared,
        created: now,
        last_used: Mutex::new(now),
        zip_sent: AtomicU64::new(0),
    }))
}

fn collect(path: &Path, out: &mut Vec<(String, PathBuf, u64)>) -> Result<(), CollectError> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| CollectError::Io(e.to_string()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_file() {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
        out.push((zip_name(name), path.to_path_buf(), meta.len()));
        return Ok(());
    }
    if meta.is_dir() {
        let root = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("folder");
        walk_dir(path, root, out)?;
    }
    Ok(())
}

fn walk_dir(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<(String, PathBuf, u64)>,
) -> Result<(), CollectError> {
    let entries = std::fs::read_dir(dir).map_err(|e| CollectError::Io(e.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|e| CollectError::Io(e.to_string()))?;
        let path = entry.path();
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let rel = format!("{prefix}/{name}");
        if meta.is_dir() {
            walk_dir(&path, &rel, out)?;
        } else if meta.is_file() {
            out.push((zip_name(&rel), path, meta.len()));
        }
        if out.len() > MAX_FILES {
            return Err(CollectError::TooMany);
        }
    }
    Ok(())
}
