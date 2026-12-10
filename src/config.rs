use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::Lang;
use crate::util::random_hex;

pub const DEFAULT_PORT: u16 = 47921;
/// 100 GiB. Uploads are streamed to disk; this only stops a runaway client.
pub const DEFAULT_MAX_UPLOAD: u64 = 100 << 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(skip, default)]
    pub file: PathBuf,
    #[serde(default)]
    pub device_token: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub inbox_dir: PathBuf,
    #[serde(default = "default_lang")]
    pub language: String,
    #[serde(default = "default_max")]
    pub max_upload_bytes: u64,
    #[serde(default)]
    pub run_at_startup: bool,
    #[serde(default = "default_true")]
    pub shell_integration: bool,
    #[serde(default)]
    pub allow_public_peers: bool,
    #[serde(default)]
    pub preferred_ip: Option<String>,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}
fn default_lang() -> String {
    "ru".to_string()
}
fn default_max() -> u64 {
    DEFAULT_MAX_UPLOAD
}
fn default_true() -> bool {
    true
}

impl Config {
    pub fn load(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let file = dir.join("config.json");
        let mut cfg = if file.exists() {
            match std::fs::read_to_string(&file) {
                Ok(text) => serde_json::from_str::<Config>(&text).unwrap_or_else(|_| {
                    let _ = std::fs::rename(&file, dir.join("config.json.bak"));
                    Config::fresh(dir)
                }),
                Err(_) => Config::fresh(dir),
            }
        } else {
            Config::fresh(dir)
        };
        cfg.file = file;
        cfg.normalize();
        if !cfg.file.exists() || cfg.device_token.is_empty() {
            cfg.save()?;
        }
        std::fs::create_dir_all(&cfg.inbox_dir)?;
        Ok(cfg)
    }

    pub fn fresh(dir: &Path) -> Self {
        let mut cfg = Config {
            file: dir.join("config.json"),
            device_token: random_hex(32),
            port: DEFAULT_PORT,
            inbox_dir: default_inbox(),
            language: "ru".to_string(),
            max_upload_bytes: DEFAULT_MAX_UPLOAD,
            run_at_startup: false,
            shell_integration: true,
            allow_public_peers: false,
            preferred_ip: None,
        };
        cfg.normalize();
        cfg
    }

    /// In-memory config for tests. `dir` is both the config folder and the inbox parent.
    pub fn ephemeral(dir: &Path) -> Self {
        let mut cfg = Self::fresh(dir);
        cfg.inbox_dir = dir.join("inbox");
        cfg.port = 0;
        let _ = std::fs::create_dir_all(&cfg.inbox_dir);
        cfg
    }

    fn normalize(&mut self) {
        if self.device_token.len() < 32 {
            self.device_token = random_hex(32);
        }
        self.device_token = self.device_token.trim().to_ascii_lowercase();
        if self.port == 0 {
            self.port = DEFAULT_PORT;
        }
        if self.max_upload_bytes == 0 {
            self.max_upload_bytes = DEFAULT_MAX_UPLOAD;
        }
        if self.inbox_dir.as_os_str().is_empty() {
            self.inbox_dir = default_inbox();
        }
        if self.language != "en" {
            self.language = "ru".to_string();
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.file.with_extension("json.tmp");
        let data = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, &self.file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.file, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn lang(&self) -> Lang {
        Lang::parse(&self.language)
    }
}

pub fn default_config_dir() -> PathBuf {
    dirs::config_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("NearDrop")
}

pub fn default_inbox() -> PathBuf {
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("From iPhone")
}
