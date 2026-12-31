//! Launcher configuration (`launcher-config.json`), atomic persistence,
//! environment variable synthesis for `modularchat-server.exe`, and runtime path discovery.

use crate::i18n::{self, Lang};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LauncherConfig {
    /// Selected UI language (`None` = auto-detect from Windows locale on startup).
    #[serde(default)]
    pub language: Option<Lang>,
    /// Data directory passed to `modularchat-server.exe` via `DATA_DIR`.
    pub data_dir: String,
    /// Bind host: `0.0.0.0` (LAN + PC) or `127.0.0.1` (PC only).
    #[serde(default = "default_host")]
    pub host: String,
    /// HTTP port for `modularchat-server.exe` (default 3000).
    #[serde(default = "default_port")]
    pub port: u16,
    /// Require 6-digit device pairing (`REQUIRE_PAIRING`). Always enforced when host is not loopback.
    #[serde(default = "default_true")]
    pub require_pairing: bool,
    /// Default per-chat context hard limit (`MC_DEFAULT_CONTEXT_HARD_LIMIT`).
    #[serde(default = "default_context_hard_limit")]
    pub context_hard_limit: u64,
    /// Maximum concurrent generations (`MC_MAX_GENERATIONS`, 1..=32).
    #[serde(default = "default_max_generations")]
    pub max_generations: usize,
    /// Maximum concurrent outbound requests per normalized upstream baseUrl (`MC_UPSTREAM_MAX_CONCURRENT`, 0..=32).
    #[serde(default = "default_upstream_max_concurrent")]
    pub upstream_max_concurrent: usize,
    /// Enable Antigravity CLI backend (`MC_ANTIGRAVITY_DISABLED=1` when false).
    #[serde(default = "default_true")]
    pub antigravity_enabled: bool,
    /// Optional explicit path to `agy.exe` (`MC_ANTIGRAVITY_BIN`).
    #[serde(default)]
    pub antigravity_bin: String,
    /// Auto-start 9Router when starting the server.
    #[serde(default)]
    pub auto_start_9router: bool,
    /// Port for local 9Router (default 20128).
    #[serde(default = "default_9router_port")]
    pub nine_router_port: u16,
    /// Enable local llama.cpp memory models (`MC_LOCAL_MODELS_ENABLED`).
    #[serde(default = "default_true")]
    pub local_models_enabled: bool,
    /// Optional `MC_LOCAL_HOME`.
    #[serde(default)]
    pub local_home: String,
    /// Optional `LLAMA_SERVER`.
    #[serde(default)]
    pub llama_server: String,
    /// Optional `LOCAL_CHAT_MODEL`.
    #[serde(default)]
    pub local_chat_model: String,
    /// Optional `LOCAL_EMBED_MODEL`.
    #[serde(default)]
    pub local_embed_model: String,
    /// Local model idle unload timeout in milliseconds (`LOCAL_IDLE_MS`).
    #[serde(default = "default_local_idle_ms")]
    pub local_idle_ms: u64,
    /// Optional explicit output folder where compiled app artifacts are copied after Build/Update.
    #[serde(default)]
    pub build_output_dir: Option<String>,
    /// UI color theme (`"dark"` or `"light"`).
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Selected Pierogi app icon variant (`"dark"` or `"light"`).
    #[serde(default = "default_app_icon")]
    pub app_icon: String,
    /// Preserve unknown fields written by newer versions or installer metadata.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

fn default_theme() -> String {
    "dark".to_owned()
}
fn default_app_icon() -> String {
    "dark".to_owned()
}

fn default_host() -> String {
    "0.0.0.0".to_owned()
}
fn default_port() -> u16 {
    3000
}
fn default_true() -> bool {
    true
}
fn default_context_hard_limit() -> u64 {
    32_000
}
fn default_max_generations() -> usize {
    4
}
fn default_upstream_max_concurrent() -> usize {
    1
}
fn default_9router_port() -> u16 {
    20128
}
fn default_local_idle_ms() -> u64 {
    900_000
}

impl LauncherConfig {
    pub fn default_with_data_dir(data_dir: PathBuf) -> Self {
        Self {
            language: None,
            data_dir: data_dir.to_string_lossy().into_owned(),
            host: default_host(),
            port: default_port(),
            require_pairing: true,
            context_hard_limit: default_context_hard_limit(),
            max_generations: default_max_generations(),
            upstream_max_concurrent: default_upstream_max_concurrent(),
            antigravity_enabled: true,
            antigravity_bin: String::new(),
            auto_start_9router: false,
            nine_router_port: default_9router_port(),
            local_models_enabled: true,
            local_home: String::new(),
            llama_server: String::new(),
            local_chat_model: String::new(),
            local_embed_model: String::new(),
            local_idle_ms: default_local_idle_ms(),
            build_output_dir: None,
            theme: default_theme(),
            app_icon: default_app_icon(),
            extra: BTreeMap::new(),
        }
    }

    pub fn effective_language(&self) -> Lang {
        self.language.unwrap_or_else(i18n::detect_default_lang)
    }

    /// Normalizes and validates user-edited configuration values before saving or spawning.
    pub fn sanitize(&mut self) -> Result<(), String> {
        self.data_dir = self.data_dir.trim().to_owned();
        if self.data_dir.is_empty() {
            return Err("Data directory cannot be empty.".into());
        }
        let host = self.host.trim();
        self.host = match host {
            "127.0.0.1" | "localhost" => "127.0.0.1".to_owned(),
            "0.0.0.0" | "" => "0.0.0.0".to_owned(),
            other => {
                other
                    .parse::<std::net::IpAddr>()
                    .map_err(|_| format!("Invalid bind host IP: {other}"))?;
                other.to_owned()
            }
        };
        if self.port < 1024 {
            return Err("Port must be between 1024 and 65535.".into());
        }
        if self.nine_router_port < 1024 {
            self.nine_router_port = default_9router_port();
        }
        // Server enforces pairing on any non-loopback address (`config.rs:76`).
        if !is_loopback_host(&self.host) {
            self.require_pairing = true;
        }
        self.context_hard_limit = self.context_hard_limit.clamp(4_000, 1_000_000);
        self.max_generations = self.max_generations.clamp(1, 32);
        self.upstream_max_concurrent = self.upstream_max_concurrent.min(32);
        self.local_idle_ms = self.local_idle_ms.clamp(30_000, 86_400_000);
        self.antigravity_bin = self.antigravity_bin.trim().to_owned();
        self.local_home = self.local_home.trim().to_owned();
        self.llama_server = self.llama_server.trim().to_owned();
        self.local_chat_model = self.local_chat_model.trim().to_owned();
        self.local_embed_model = self.local_embed_model.trim().to_owned();
        self.build_output_dir = self
            .build_output_dir
            .take()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        self.theme = normalize_variant(&self.theme);
        self.app_icon = normalize_variant(&self.app_icon);
        Ok(())
    }

    /// Computes environment variables passed to `modularchat-server.exe`.
    pub fn build_server_env(
        &self,
        client_dist: Option<&Path>,
        backup_file: Option<&Path>,
        allowed_hosts: Option<&str>,
    ) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        env.insert("DATA_DIR".into(), self.data_dir.clone());
        env.insert("HOST".into(), self.host.clone());
        env.insert("PORT".into(), self.port.to_string());
        let pairing = if !is_loopback_host(&self.host) {
            true
        } else {
            self.require_pairing
        };
        env.insert(
            "REQUIRE_PAIRING".into(),
            if pairing { "1" } else { "0" }.into(),
        );
        env.insert("MC_ENCRYPTED_STORAGE".into(), "1".into());
        env.insert("MC_RUST_MODE".into(), "production".into());
        env.insert("MC_RUST_VALIDATED".into(), "2.7.2".into());
        env.insert("MC_RUST_UPSTREAM_ENABLED".into(), "1".into());
        env.insert(
            "MC_DEFAULT_CONTEXT_HARD_LIMIT".into(),
            self.context_hard_limit.to_string(),
        );
        env.insert("MC_MAX_GENERATIONS".into(), self.max_generations.to_string());
        env.insert(
            "MC_UPSTREAM_MAX_CONCURRENT".into(),
            self.upstream_max_concurrent.to_string(),
        );
        env.insert(
            "MC_LOCAL_MODELS_ENABLED".into(),
            if self.local_models_enabled { "1" } else { "0" }.into(),
        );
        env.insert("LOCAL_IDLE_MS".into(), self.local_idle_ms.to_string());
        env.insert("LOCAL_CHAT_PORT".into(), "20481".into());
        env.insert("LOCAL_EMBED_PORT".into(), "20482".into());
        env.insert("NO_COLOR".into(), "1".into());

        if !self.antigravity_enabled {
            env.insert("MC_ANTIGRAVITY_DISABLED".into(), "1".into());
        }
        if !self.antigravity_bin.is_empty() {
            env.insert("MC_ANTIGRAVITY_BIN".into(), self.antigravity_bin.clone());
        }
        if !self.local_home.is_empty() {
            env.insert("MC_LOCAL_HOME".into(), self.local_home.clone());
        }
        if !self.llama_server.is_empty() && Path::new(&self.llama_server).is_file() {
            env.insert("LLAMA_SERVER".into(), self.llama_server.clone());
        }
        if !self.local_chat_model.is_empty() && Path::new(&self.local_chat_model).is_file() {
            env.insert("LOCAL_CHAT_MODEL".into(), self.local_chat_model.clone());
        }
        if !self.local_embed_model.is_empty() && Path::new(&self.local_embed_model).is_file() {
            env.insert("LOCAL_EMBED_MODEL".into(), self.local_embed_model.clone());
        }
        if let Some(dist) = client_dist {
            env.insert(
                "MC_CLIENT_DIST".into(),
                dist.to_string_lossy().into_owned(),
            );
        }
        if let Some(backup) = backup_file {
            env.insert(
                "MC_RUST_BACKUP_FILE".into(),
                backup.to_string_lossy().into_owned(),
            );
        }
        if let Some(hosts) = allowed_hosts
            && !hosts.trim().is_empty()
        {
            env.insert("MC_ALLOWED_HOSTS".into(), hosts.trim().to_owned());
        }
        env
    }
}

pub fn normalize_variant(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("light") {
        "light".to_owned()
    } else {
        "dark".to_owned()
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim();
    trimmed.eq_ignore_ascii_case("localhost")
        || trimmed
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Atomically writes `bytes` to `target` using a sibling `.tmp` file + fsync + rename.
pub fn atomic_write(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config");
    let tmp = target.with_file_name(format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4()));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(err) = std::fs::rename(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// Strips an optional leading UTF-8 BOM (`\u{feff}`), commonly emitted by PowerShell 5.1 / Notepad.
pub fn strip_utf8_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

pub fn load_config(path: &Path, fallback_data_dir: PathBuf) -> LauncherConfig {
    if let Ok(text) = std::fs::read_to_string(path)
        && let Ok(mut cfg) = serde_json::from_str::<LauncherConfig>(strip_utf8_bom(&text))
    {
        if cfg.data_dir.trim().is_empty() {
            cfg.data_dir = fallback_data_dir.to_string_lossy().into_owned();
        }
        let _ = cfg.sanitize();
        return cfg;
    }
    LauncherConfig::default_with_data_dir(fallback_data_dir)
}

pub fn save_config(path: &Path, cfg: &LauncherConfig) -> Result<(), String> {
    let mut validated = cfg.clone();
    validated.sanitize()?;
    let bytes = serde_json::to_vec_pretty(&validated)
        .map_err(|e| format!("Failed to serialize launcher config: {e}"))?;
    atomic_write(path, &bytes).map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

/// Discovered runtime environment paths around the launcher executable.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimePaths {
    pub config_path: PathBuf,
    pub exe_dir: PathBuf,
    pub repo_root: Option<PathBuf>,
    pub server_exe: Option<PathBuf>,
    pub client_dist: Option<PathBuf>,
    pub colab_script: Option<PathBuf>,
    pub webview_data_dir: PathBuf,
}

/// Locates the repo root (when running from a source checkout), server binary, and web client dist.
pub fn discover_runtime_paths(
    config_override: Option<PathBuf>,
    data_dir_override: Option<PathBuf>,
) -> RuntimePaths {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let repo_root = find_repo_root(&exe_dir)
        .or_else(|| std::env::current_dir().ok().and_then(|d| find_repo_root(&d)));

    let server_exe = [
        exe_dir.join("modularchat-server.exe"),
        repo_root
            .as_ref()
            .map(|r| r.join("server-rust").join("target").join("release").join("modularchat-server.exe"))
            .unwrap_or_default(),
        repo_root
            .as_ref()
            .map(|r| r.join("server-rust").join("target").join("debug").join("modularchat-server.exe"))
            .unwrap_or_default(),
    ]
    .into_iter()
    .find(|p| !p.as_os_str().is_empty() && p.is_file());

    let client_dist = [
        exe_dir.join("client-dist"),
        exe_dir.join("client").join("dist"),
        repo_root
            .as_ref()
            .map(|r| r.join("client").join("dist"))
            .unwrap_or_default(),
    ]
    .into_iter()
    .find(|p| !p.as_os_str().is_empty() && p.join("index.html").is_file());

    let colab_script = repo_root
        .as_ref()
        .map(|r| r.join("scripts").join("start-colab-gemma4.ps1"))
        .filter(|p| p.is_file());

    let config_path = if let Some(cfg) = config_override {
        cfg
    } else if let Some(ref data_dir) = data_dir_override {
        data_dir.join("launcher-config.json")
    } else {
        default_appdata_dir().join("launcher-config.json")
    };

    // Keep WebView2 user-data completely isolated when running with --config or --data-dir overrides.
    let webview_data_dir = if data_dir_override.is_some() || config_path.parent().is_some_and(|p| p != default_appdata_dir()) {
        std::env::temp_dir().join(format!("ModularChat-WebView2-{}", std::process::id()))
    } else {
        default_localappdata_dir().join("webview2")
    };

    RuntimePaths {
        config_path,
        exe_dir,
        repo_root,
        server_exe,
        client_dist,
        colab_script,
        webview_data_dir,
    }
}

pub fn default_data_dir(repo_root: Option<&Path>) -> PathBuf {
    if let Some(env_dir) = std::env::var_os("MODULARCHAT_DATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(env_dir);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
        && let Ok(text) = std::fs::read_to_string(exe_dir.join("install-manifest.json"))
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(strip_utf8_bom(&text))
        && let Some(dir) = val["dataDir"].as_str().map(str::trim).filter(|s| !s.is_empty())
    {
        return PathBuf::from(dir);
    }
    if let Some(root) = repo_root {
        let candidate = root.join("data");
        if candidate.is_dir() {
            return candidate;
        }
    }
    default_localappdata_dir().join("data")
}

pub fn default_appdata_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ModularChat")
}

pub fn default_localappdata_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ModularChat")
}

fn find_repo_root(start: &Path) -> Option<PathBuf> {
    let mut cur = Some(start);
    for _ in 0..6 {
        let dir = cur?;
        if dir.join("server-rust").join("Cargo.toml").is_file()
            && dir.join("client").join("package.json").is_file()
        {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_config_save_preserves_unknown_fields_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("launcher-config.json");
        let data_dir = dir.path().join("data");

        // Pre-seed a config with an extra future field.
        std::fs::write(
            &cfg_path,
            serde_json::json!({
                "dataDir": data_dir.to_string_lossy(),
                "port": 3045,
                "contextHardLimit": 40000,
                "language": "pt-BR",
                "customInstallerFlag": "keep-me"
            })
            .to_string(),
        )
        .unwrap();

        let mut loaded = load_config(&cfg_path, dir.path().join("fallback"));
        assert_eq!(loaded.port, 3045);
        assert_eq!(loaded.context_hard_limit, 40_000);
        assert_eq!(loaded.language, Some(Lang::PtBr));
        assert_eq!(
            loaded.extra.get("customInstallerFlag"),
            Some(&serde_json::json!("keep-me"))
        );

        loaded.max_generations = 6;
        loaded.upstream_max_concurrent = 3;
        loaded.build_output_dir = Some("C:\\temp\\mc-out".into());
        loaded.theme = "light".into();
        loaded.app_icon = "LIGHT".into();
        save_config(&cfg_path, &loaded).unwrap();

        let reloaded = load_config(&cfg_path, dir.path().join("fallback"));
        assert_eq!(reloaded.max_generations, 6);
        assert_eq!(reloaded.upstream_max_concurrent, 3);
        assert_eq!(reloaded.theme, "light");
        assert_eq!(reloaded.app_icon, "light");
        assert_eq!(
            reloaded.build_output_dir.as_deref(),
            Some("C:\\temp\\mc-out")
        );
        assert_eq!(
            reloaded.extra.get("customInstallerFlag"),
            Some(&serde_json::json!("keep-me"))
        );
    }

    #[test]
    fn load_config_parses_utf8_bom_written_by_powershell_51() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("launcher-config.json");
        let data_dir = dir.path().join("data");
        let raw = format!(
            "\u{feff}{}",
            serde_json::json!({
                "dataDir": data_dir.to_string_lossy(),
                "port": 3187,
                "contextHardLimit": 40000,
                "language": "en"
            })
        );
        std::fs::write(&cfg_path, raw.as_bytes()).unwrap();

        let loaded = load_config(&cfg_path, dir.path().join("fallback"));
        assert_eq!(loaded.port, 3187);
        assert_eq!(loaded.context_hard_limit, 40_000);
        assert_eq!(loaded.language, Some(Lang::En));
        assert_eq!(loaded.data_dir, data_dir.to_string_lossy());
    }

    #[test]
    fn lan_host_always_enforces_pairing_in_server_env() {
        let mut cfg = LauncherConfig::default_with_data_dir(PathBuf::from("C:\\temp\\mc-data"));
        cfg.host = "0.0.0.0".into();
        cfg.require_pairing = false;
        cfg.context_hard_limit = 40_000;
        cfg.max_generations = 8;
        cfg.upstream_max_concurrent = 2;
        cfg.sanitize().unwrap();
        assert!(cfg.require_pairing, "LAN host must enforce pairing");

        let env = cfg.build_server_env(
            Some(Path::new("C:\\app\\client-dist")),
            Some(Path::new("C:\\temp\\backup.vault")),
            Some("chat.example.com"),
        );
        assert_eq!(env.get("REQUIRE_PAIRING").map(String::as_str), Some("1"));
        assert_eq!(env.get("MC_RUST_VALIDATED").map(String::as_str), Some("2.7.2"));
        assert_eq!(
            env.get("MC_DEFAULT_CONTEXT_HARD_LIMIT").map(String::as_str),
            Some("40000")
        );
        assert_eq!(env.get("MC_MAX_GENERATIONS").map(String::as_str), Some("8"));
        assert_eq!(
            env.get("MC_UPSTREAM_MAX_CONCURRENT").map(String::as_str),
            Some("2")
        );
        assert_eq!(
            env.get("MC_CLIENT_DIST").map(String::as_str),
            Some("C:\\app\\client-dist")
        );
        assert_eq!(
            env.get("MC_RUST_BACKUP_FILE").map(String::as_str),
            Some("C:\\temp\\backup.vault")
        );
    }
}
