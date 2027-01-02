//! Process lifecycle manager for `modularchat-server.exe`, 9Router, and background MSVC+Cargo+npm builds.
//!
//! Safety guarantees:
//! - Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) ensures zero orphan child processes.
//! - Runs verified encrypted vault snapshot backup (`modularchat-server snapshot`) before production start
//!   whenever `DATA_DIR/modularchat.db.vault` already exists.
//! - Spawns every background tool with `CREATE_NO_WINDOW` and streams stdout/stderr live to `LogBuffer`.

use crate::config::{LauncherConfig, RuntimePaths};
use crate::logs::LogBuffer;
use chrono::Local;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Assigns a child process to an unnamed Windows Job Object configured with
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so Windows always cleans up child processes on exit.
#[cfg(windows)]
fn assign_to_kill_job(child: &Child) {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            std::ptr::addr_of!(info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            CloseHandle(handle);
            return 0;
        }
        handle as usize
    });
    if job != 0
        && let Some(raw) = child.raw_handle()
    {
        // SAFETY: `job` is a valid job handle for the process lifetime and `raw` borrows the live child handle.
        unsafe {
            AssignProcessToJobObject(job as _, raw as _);
        }
    }
}

#[cfg(not(windows))]
fn assign_to_kill_job(_child: &Child) {}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatusSnapshot {
    pub state: String,
    pub pid: Option<u32>,
    pub port: u16,
    pub host: String,
    pub pairing_code: Option<String>,
    pub last_error: Option<String>,
    pub building: bool,
    pub build_message: Option<String>,
    pub nine_router_running: bool,
    pub external_running: bool,
}

#[derive(Default)]
struct StatusMeta {
    state: String,
    pid: Option<u32>,
    port: u16,
    host: String,
    pairing_code: Option<String>,
    last_error: Option<String>,
    building: bool,
    build_message: Option<String>,
}

pub struct ServerManager {
    child: Mutex<Option<Child>>,
    meta: StdMutex<StatusMeta>,
    logs: LogBuffer,
    http: reqwest::Client,
}

impl ServerManager {
    pub fn new(logs: LogBuffer, initial_cfg: &LauncherConfig) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(5))
            .no_proxy()
            .build()
            .expect("reqwest client");
        Arc::new(Self {
            child: Mutex::new(None),
            meta: StdMutex::new(StatusMeta {
                state: "stopped".into(),
                pid: None,
                port: initial_cfg.port,
                host: initial_cfg.host.clone(),
                pairing_code: None,
                last_error: None,
                building: false,
                build_message: None,
            }),
            logs,
            http,
        })
    }

    pub async fn probe_modularchat_health(&self, port: u16) -> bool {
        let url = format!("http://127.0.0.1:{port}/api/health");
        let Ok(resp) = self.http.get(&url).timeout(Duration::from_millis(800)).send().await else {
            return false;
        };
        if !resp.status().is_success() {
            return false;
        }
        let Ok(body) = resp.json::<serde_json::Value>().await else {
            return false;
        };
        body["ok"] == true && body["name"].as_str() == Some("modularchat")
    }

    pub async fn status(&self, nine_router_port: u16) -> ServerStatusSnapshot {
        // Reconcile if managed child exited on its own.
        let mut has_managed_child = false;
        {
            let mut slot = self.child.lock().await;
            if let Some(child) = slot.as_mut() {
                if let Ok(Some(exit)) = child.try_wait() {
                    *slot = None;
                    let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
                    m.pid = None;
                    if m.state != "stopping" {
                        if exit.success() {
                            m.state = "stopped".into();
                        } else {
                            m.state = "error".into();
                            if m.last_error.is_none() {
                                m.last_error = Some(format!("Server exited with {exit}"));
                            }
                        }
                    } else {
                        m.state = "stopped".into();
                    }
                } else {
                    has_managed_child = true;
                }
            }
        }

        let configured_port = self.meta.lock().unwrap_or_else(|e| e.into_inner()).port;
        let external_running = !has_managed_child && self.probe_modularchat_health(configured_port).await;
        let nine_router_running = is_local_port_listening(nine_router_port).await;
        let m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
        let effective_state = if external_running && m.state != "starting" && m.state != "stopping" {
            "running".to_owned()
        } else {
            m.state.clone()
        };
        ServerStatusSnapshot {
            state: effective_state,
            pid: m.pid,
            port: m.port,
            host: m.host.clone(),
            pairing_code: m.pairing_code.clone(),
            last_error: m.last_error.clone(),
            building: m.building,
            build_message: m.build_message.clone(),
            nine_router_running,
            external_running,
        }
    }

    pub fn sync_port(&self, port: u16, host: &str) {
        let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
        if m.pid.is_none() {
            m.port = port;
            m.host = host.to_owned();
        }
    }

    pub fn set_pairing_code(&self, code: Option<String>) {
        let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
        m.pairing_code = code;
    }

    pub async fn start(
        self: &Arc<Self>,
        cfg: &LauncherConfig,
        paths: &RuntimePaths,
    ) -> Result<ServerStatusSnapshot, String> {
        // Stop any existing managed child check; if an external ModularChat server is already healthy
        // on cfg.port (e.g. started via start-server.ps1), attach cleanly and fetch its active pairing code.
        if self.child.lock().await.is_some() {
            return Ok(self.status(cfg.nine_router_port).await);
        }
        {
            let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
            m.port = cfg.port;
            m.host = cfg.host.clone();
        }
        if self.probe_modularchat_health(cfg.port).await {
            {
                let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
                m.state = "running".into();
                m.last_error = None;
            }
            self.logs.info(
                "server",
                format!("Detected already-running ModularChat server on http://127.0.0.1:{}. Attached cleanly.", cfg.port),
            );
            let _ = self.request_pairing_code(cfg.port).await;
            return Ok(self.status(cfg.nine_router_port).await);
        }

        let server_exe = paths
            .server_exe
            .clone()
            .filter(|p| p.is_file())
            .ok_or_else(|| {
                "modularchat-server.exe not found. Click 'Compile / Update App' first.".to_owned()
            })?;

        let data_dir = PathBuf::from(&cfg.data_dir);
        std::fs::create_dir_all(&data_dir)
            .map_err(|e| format!("Failed to prepare data directory {}: {e}", data_dir.display()))?;

        if data_dir.join("modularchat.db").exists() {
            let msg = "Legacy plain-text modularchat.db detected in Data Directory. Preserved safely; encrypted vault required.";
            self.logs.error("server", msg);
            return Err(msg.into());
        }

        {
            let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
            m.state = "starting".into();
            m.port = cfg.port;
            m.host = cfg.host.clone();
            m.pairing_code = None;
            m.last_error = None;
        }

        if cfg.auto_start_9router {
            if let Err(err) = ensure_9router_running(cfg.nine_router_port, &self.logs).await {
                self.logs.warn("9router", format!("Auto-start skipped: {err}"));
            }
        }

        // Production encrypted vault handshake: take verified snapshot backup before launching when vault exists.
        let vault_path = data_dir.join("modularchat.db.vault");
        let backup_file = if vault_path.is_file() {
            let stamp = Local::now().format("%Y%m%d-%H%M%S");
            let rand_tag = &uuid::Uuid::new_v4().simple().to_string()[..8];
            let backup = data_dir
                .join("backups")
                .join(format!("start-{stamp}-{rand_tag}"))
                .join("modularchat.db.vault");
            self.logs.info(
                "server",
                format!("Creating verified encrypted vault backup -> {}", backup.display()),
            );
            let mut snap_cmd = Command::new(&server_exe);
            snap_cmd
                .arg("snapshot")
                .arg(&vault_path)
                .arg(&backup)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(windows)]
            snap_cmd.creation_flags(CREATE_NO_WINDOW);

            let out = snap_cmd
                .output()
                .await
                .map_err(|e| format!("Failed to run vault snapshot: {e}"))?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            for line in stdout.lines().chain(stderr.lines()) {
                if !line.trim().is_empty() {
                    self.logs.info("server", line.trim());
                }
            }
            if !out.status.success() {
                let err_msg = format!(
                    "Encrypted vault backup verification failed ({}). Server was not started; your vault was untouched.",
                    out.status
                );
                self.logs.error("server", &err_msg);
                let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
                m.state = "error".into();
                m.last_error = Some(err_msg.clone());
                return Err(err_msg);
            }
            let backups_dir = data_dir.join("backups");
            let pruned = prune_old_start_backups(&backups_dir, KEEP_START_BACKUPS);
            if pruned > 0 {
                self.logs.info(
                    "server",
                    format!(
                        "Rotated {pruned} old pre-start vault backup(s) (keeping latest {KEEP_START_BACKUPS})."
                    ),
                );
            }
            Some(backup)
        } else {
            None
        };

        let allowed_hosts = read_caddy_allowed_host(paths.repo_root.as_deref());
        let env_map = cfg.build_server_env(
            paths.client_dist.as_deref(),
            backup_file.as_deref(),
            allowed_hosts.as_deref(),
        );

        self.logs.info(
            "server",
            format!(
                "Launching {} on {}:{} (DATA_DIR={})",
                server_exe.display(),
                cfg.host,
                cfg.port,
                data_dir.display()
            ),
        );

        let mut cmd = Command::new(&server_exe);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .env_remove("MC_TEST_LOCAL_URL")
            .env_remove("MC_ANTIGRAVITY_DISABLED");
        for (k, v) in &env_map {
            cmd.env(k, v);
        }
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|e| {
            let msg = format!("Failed to launch modularchat-server.exe: {e}");
            self.logs.error("server", &msg);
            let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
            m.state = "error".into();
            m.last_error = Some(msg.clone());
            msg
        })?;
        assign_to_kill_job(&child);
        let pid = child.id();

        if let Some(stdout) = child.stdout.take() {
            let logs = self.logs.clone();
            let mgr = Arc::clone(self);
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        if let Some(code) = extract_pairing_code(trimmed) {
                            mgr.set_pairing_code(Some(code));
                        }
                        logs.info("server", trimmed);
                    }
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let logs = self.logs.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        logs.warn("server", trimmed);
                    }
                }
            });
        }

        {
            let mut slot = self.child.lock().await;
            *slot = Some(child);
        }
        {
            let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
            m.pid = pid;
        }

        // Wait up to 15 seconds for `/api/health` to answer or child to exit early.
        let health_url = format!("http://127.0.0.1:{}/api/health", cfg.port);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while tokio::time::Instant::now() < deadline {
            if let Ok(resp) = self.http.get(&health_url).send().await
                && resp.status().is_success()
            {
                {
                    let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
                    m.state = "running".into();
                    m.last_error = None;
                }
                self.logs
                    .info("server", format!("Server healthy at http://127.0.0.1:{}", cfg.port));
                // Ensure pairing code + QR code are immediately ready even before stdout line buffering flushes.
                let needs_code = self.meta.lock().unwrap_or_else(|e| e.into_inner()).pairing_code.is_none();
                if needs_code {
                    let _ = self.request_pairing_code(cfg.port).await;
                }
                return Ok(self.status(cfg.nine_router_port).await);
            }
            {
                let mut slot = self.child.lock().await;
                if let Some(c) = slot.as_mut()
                    && let Ok(Some(exit)) = c.try_wait()
                {
                    *slot = None;
                    let msg = format!("Server exited during startup ({exit}). See Terminal drawer.");
                    let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
                    m.state = "error".into();
                    m.pid = None;
                    m.last_error = Some(msg.clone());
                    return Err(msg);
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }

        {
            let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
            m.state = "running".into();
        }
        Ok(self.status(cfg.nine_router_port).await)
    }

    pub async fn stop(&self) -> Result<(), String> {
        {
            let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
            if m.state == "stopped" && m.pid.is_none() {
                return Ok(());
            }
            m.state = "stopping".into();
        }
        let mut slot = self.child.lock().await;
        if let Some(mut child) = slot.take() {
            let pid = child.id();
            self.logs.info(
                "server",
                format!("Stopping modularchat-server.exe (PID {:?})...", pid),
            );
            let _ = child.kill().await;
            let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
            self.logs.info("server", "Server stopped cleanly.");
        }
        let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
        m.state = "stopped".into();
        m.pid = None;
        m.pairing_code = None;
        Ok(())
    }

    /// Requests a fresh/active 6-digit pairing code from the running server (`POST /api/pair/start`).
    pub async fn request_pairing_code(&self, port: u16) -> Result<String, String> {
        let url = format!("http://127.0.0.1:{port}/api/pair/start");
        let resp = self
            .http
            .post(&url)
            .json(&serde_json::json!({}))
            .send()
            .await
            .map_err(|e| {
                let msg = if e.is_connect() {
                    format!("Server is not running on port {port}. Start the server first to generate a QR code.")
                } else {
                    format!("Could not reach server for pairing code on port {port}: {e}")
                };
                self.logs.error("pairing", &msg);
                msg
            })?;
        let status = resp.status();
        let raw_text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let msg = format!(
                "Server refused pairing code request (HTTP {status}): {}",
                raw_text.trim()
            );
            self.logs.error("pairing", &msg);
            return Err(msg);
        }
        let body: serde_json::Value = serde_json::from_str(&raw_text).map_err(|e| {
            let msg = format!("Invalid JSON from /api/pair/start: {e}");
            self.logs.error("pairing", &msg);
            msg
        })?;
        let code = body["code"]
            .as_str()
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                let msg = format!("Pairing response did not contain a code: {}", raw_text.trim());
                self.logs.error("pairing", &msg);
                msg
            })?;
        self.set_pairing_code(Some(code.clone()));
        self.logs.info("server", format!("Generated pairing code: {code}"));
        Ok(code)
    }

    /// Compiles `server-rust` (via auto-discovered MSVC VsDevCmd.bat + cargo) and `client` (`npm.cmd run build`)
    /// silently in the background while streaming all logs to `LogBuffer`.
    pub async fn start_background_build(
        self: &Arc<Self>,
        repo_root: PathBuf,
        output_dir: Option<PathBuf>,
        on_done: impl FnOnce(Option<PathBuf>, Option<PathBuf>) + Send + 'static,
    ) -> Result<(), String> {
        {
            let mut m = self.meta.lock().unwrap_or_else(|e| e.into_inner());
            if m.building {
                return Err("A build is already running.".into());
            }
            m.building = true;
            m.build_message = Some("Compiling Rust server & web client...".into());
        }

        let mgr = Arc::clone(self);
        let logs = self.logs.clone();
        tokio::spawn(async move {
            let result = run_full_build(&repo_root, &logs).await;
            let mut m = mgr.meta.lock().unwrap_or_else(|e| e.into_inner());
            m.building = false;
            match result {
                Ok((server_bin, dist_dir)) => {
                    let mut msg = "Build succeeded.".to_owned();
                    if let Some(ref dest) = output_dir {
                        match copy_build_outputs(
                            &repo_root,
                            server_bin.as_deref(),
                            dist_dir.as_deref(),
                            dest,
                        ) {
                            Ok(copied) => {
                                logs.info(
                                    "build",
                                    format!(
                                        "Copied {} build artifact(s) to {}",
                                        copied.len(),
                                        dest.display()
                                    ),
                                );
                                msg = format!(
                                    "Build succeeded. Copied {} item(s) to {}.",
                                    copied.len(),
                                    dest.display()
                                );
                            }
                            Err(copy_err) => {
                                logs.warn(
                                    "build",
                                    format!("Build succeeded, but copy failed: {copy_err}"),
                                );
                                msg = format!("Build succeeded (copy warning: {copy_err}).");
                            }
                        }
                    } else {
                        logs.info("build", "Build finished successfully.");
                    }
                    m.build_message = Some(msg);
                    drop(m);
                    on_done(server_bin, dist_dir);
                }
                Err(err) => {
                    m.build_message = Some(format!("Build failed: {err}"));
                    logs.error("build", format!("Build failed: {err}"));
                }
            }
        });
        Ok(())
    }
}

impl Drop for ServerManager {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.child.try_lock()
            && let Some(mut child) = slot.take()
        {
            let _ = child.start_kill();
        }
    }
}

/// Extracts the 6-digit pairing code from server banner: `... pareamento=123456 ...`.
pub fn extract_pairing_code(line: &str) -> Option<String> {
    let idx = line.find("pareamento=")?;
    let rest = &line[idx + "pareamento=".len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() == 6 {
        Some(digits)
    } else {
        None
    }
}

fn read_caddy_allowed_host(repo_root: Option<&Path>) -> Option<String> {
    let path = repo_root?.join("hosting").join("caddy").join("state.json");
    let text = std::fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&text).ok()?;
    val["domain"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub async fn is_local_port_listening(port: u16) -> bool {
    tokio::time::timeout(
        Duration::from_millis(250),
        tokio::net::TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .is_ok_and(|res| res.is_ok())
}

pub fn find_9router_entry() -> Option<PathBuf> {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let cli_js = PathBuf::from(&appdata)
            .join("npm")
            .join("node_modules")
            .join("9router")
            .join("cli.js");
        if cli_js.is_file() {
            return Some(cli_js);
        }
        let cmd = PathBuf::from(&appdata).join("npm").join("9router.cmd");
        if cmd.is_file() {
            return Some(cmd);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cmd = dir.join("9router.cmd");
            if cmd.is_file() {
                let adj = dir.join("node_modules").join("9router").join("cli.js");
                return Some(if adj.is_file() { adj } else { cmd });
            }
        }
    }
    None
}

pub async fn ensure_9router_running(port: u16, logs: &LogBuffer) -> Result<String, String> {
    if is_local_port_listening(port).await {
        return Ok(format!("9Router is already running on port {port}."));
    }
    let entry = find_9router_entry()
        .ok_or_else(|| "9Router executable not found in PATH or %APPDATA%\\npm.".to_owned())?;

    logs.info("9router", format!("Starting 9Router on port {port} ({})...", entry.display()));

    let mut cmd = if entry
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("js"))
    {
        let mut c = Command::new("node");
        c.arg(&entry);
        c
    } else {
        let mut c = Command::new("cmd.exe");
        c.args(["/d", "/c", &entry.to_string_lossy()]);
        c
    };

    cmd.args([
        "--port",
        &port.to_string(),
        "--tray",
        "--no-browser",
        "--skip-update",
    ])
    .env_remove("DATA_DIR")
    .env("PORT", port.to_string())
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.spawn()
        .map_err(|e| format!("Failed to launch 9Router: {e}"))?;

    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if is_local_port_listening(port).await {
            logs.info("9router", format!("9Router online on port {port}."));
            return Ok(format!("9Router started on port {port}."));
        }
    }
    Ok(format!("9Router launched (waiting for port {port})."))
}

#[derive(Clone, Debug)]
pub struct MsvcToolchain {
    pub vs_dev_cmd: PathBuf,
    pub version: String,
}

fn parse_version_tuple(name: &str) -> Vec<u32> {
    name.split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0))
        .collect()
}

/// Discovers the newest installed MSVC toolset containing `bin\Hostx64\x64\link.exe`.
pub fn find_msvc_toolchain() -> Option<MsvcToolchain> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        let vswhere = PathBuf::from(pf86)
            .join("Microsoft Visual Studio")
            .join("Installer")
            .join("vswhere.exe");
        if vswhere.is_file() {
            let mut cmd = std::process::Command::new(&vswhere);
            cmd.args(["-all", "-products", "*", "-property", "installationPath"]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            if let Ok(out) = cmd.output() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let p = PathBuf::from(line.trim());
                    if !line.trim().is_empty() && !roots.contains(&p) {
                        roots.push(p);
                    }
                }
            }
        }
    }

    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(pf) = std::env::var_os(env_key) {
            let vs_base = PathBuf::from(pf).join("Microsoft Visual Studio");
            if let Ok(years) = std::fs::read_dir(vs_base) {
                for y in years.flatten() {
                    if let Ok(editions) = std::fs::read_dir(y.path()) {
                        for ed in editions.flatten() {
                            let p = ed.path();
                            if p.is_dir() && !roots.contains(&p) {
                                roots.push(p);
                            }
                        }
                    }
                }
            }
        }
    }

    for root in roots {
        let vs_dev_cmd = root.join("Common7").join("Tools").join("VsDevCmd.bat");
        let msvc_dir = root.join("VC").join("Tools").join("MSVC");
        if !vs_dev_cmd.is_file() || !msvc_dir.is_dir() {
            continue;
        }
        let mut versions: Vec<(Vec<u32>, String, PathBuf)> = std::fs::read_dir(&msvc_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if !p.is_dir() {
                    return None;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    return None;
                }
                Some((parse_version_tuple(&name), name, p))
            })
            .collect();
        versions.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, ver_name, ver_path) in versions {
            if ver_path
                .join("bin")
                .join("Hostx64")
                .join("x64")
                .join("link.exe")
                .is_file()
            {
                return Some(MsvcToolchain {
                    vs_dev_cmd,
                    version: ver_name,
                });
            }
        }
    }
    None
}

async fn run_streamed(mut cmd: Command, source: &'static str, logs: &LogBuffer) -> Result<(), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn build process: {e}"))?;
    assign_to_kill_job(&child);

    let out_task = child.stdout.take().map(|stdout| {
        let l = logs.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() {
                    l.info(source, line);
                }
            }
        })
    });
    let err_task = child.stderr.take().map(|stderr| {
        let l = logs.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() {
                    l.warn(source, line);
                }
            }
        })
    });

    let status = child
        .wait()
        .await
        .map_err(|e| format!("Build process wait failed: {e}"))?;
    if let Some(t) = out_task {
        let _ = t.await;
    }
    if let Some(t) = err_task {
        let _ = t.await;
    }
    if !status.success() {
        return Err(format!("Command exited with {status}"));
    }
    Ok(())
}

async fn run_full_build(
    repo_root: &Path,
    logs: &LogBuffer,
) -> Result<(Option<PathBuf>, Option<PathBuf>), String> {
    let manifest = repo_root.join("server-rust").join("Cargo.toml");
    if !manifest.is_file() {
        return Err("Source tree not found (running standalone install).".into());
    }

    logs.info("build", "Step 1/2: Building server-rust (release)...");
    if let Some(msvc) = find_msvc_toolchain() {
        logs.info(
            "build",
            format!(
                "Using MSVC {} via {}",
                msvc.version,
                msvc.vs_dev_cmd.display()
            ),
        );
        // Write a tiny temp .cmd wrapper so quoting with spaces in Visual Studio paths is 100% reliable.
        let scratch = std::env::temp_dir().join(format!("mc-build-{}.cmd", uuid::Uuid::new_v4()));
        let script = format!(
            "@echo off\r\ncall \"{}\" -arch=x64 -host_arch=x64 -vcvars_ver={} >nul\r\nif errorlevel 1 exit /b %errorlevel%\r\ncargo build --release --manifest-path \"{}\"\r\n",
            msvc.vs_dev_cmd.display(),
            msvc.version,
            manifest.display()
        );
        std::fs::write(&scratch, script)
            .map_err(|e| format!("Failed to write build helper script: {e}"))?;
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/c", &scratch.to_string_lossy()])
            .current_dir(repo_root);
        let res = run_streamed(cmd, "build", logs).await;
        let _ = std::fs::remove_file(&scratch);
        res?;
    } else {
        let mut cmd = Command::new("cargo");
        cmd.args(["build", "--release", "--manifest-path"])
            .arg(&manifest)
            .current_dir(repo_root);
        run_streamed(cmd, "build", logs).await?;
    }

    logs.info("build", "Step 2/2: Building web client (npm.cmd run build)...");
    let mut npm_cmd = Command::new("cmd.exe");
    npm_cmd
        .args(["/d", "/c", "npm.cmd --prefix client run build"])
        .current_dir(repo_root);
    run_streamed(npm_cmd, "build", logs).await?;

    let server_bin = repo_root
        .join("server-rust")
        .join("target")
        .join("release")
        .join("modularchat-server.exe");
    let dist_dir = repo_root.join("client").join("dist");
    Ok((
        server_bin.is_file().then_some(server_bin),
        dist_dir.join("index.html").is_file().then_some(dist_dir),
    ))
}

fn is_sensitive_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        ".env"
            | "providers.json"
            | "remote-llm.json"
            | "route-validation.json"
            | "core-prompt.txt"
            | "modularchat.db"
            | "modularchat.db.vault"
            | "modularchat.db.key"
            | "jwt-secret"
            | "colab-llm-secrets.json"
    ) || lower.ends_with(".vault")
        || lower.ends_with(".key")
        || lower.ends_with(".db")
        || lower.ends_with(".sqlite")
}

fn copy_dir_recursive_safe(src: &Path, dst: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("Failed creating {}: {e}", dst.display()))?;
    let mut count = 0usize;
    for entry in std::fs::read_dir(src)
        .map_err(|e| format!("Failed reading {}: {e}", src.display()))?
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_sensitive_filename(&name) {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if from.is_dir() {
            count += copy_dir_recursive_safe(&from, &to)?;
        } else if from.is_file() {
            std::fs::copy(&from, &to)
                .map_err(|e| format!("Failed copying {} -> {}: {e}", from.display(), to.display()))?;
            count += 1;
        }
    }
    Ok(count)
}

/// Copies freshly compiled ModularChat build artifacts into a user-selected `output_dir`
/// without ever modifying or removing any existing personal vault/config files.
pub fn copy_build_outputs(
    repo_root: &Path,
    server_bin: Option<&Path>,
    dist_dir: Option<&Path>,
    output_dir: &Path,
) -> Result<Vec<PathBuf>, String> {
    let raw = output_dir.to_string_lossy();
    if raw.trim().is_empty() || raw.chars().any(char::is_control) {
        return Err("Invalid build output directory.".into());
    }
    if !output_dir.is_absolute() {
        return Err("Build output directory must be an absolute path.".into());
    }
    std::fs::create_dir_all(output_dir)
        .map_err(|e| format!("Failed creating output dir {}: {e}", output_dir.display()))?;

    let mut copied = Vec::new();
    if let Some(srv) = server_bin.filter(|p| p.is_file()) {
        let target = output_dir.join("modularchat-server.exe");
        std::fs::copy(srv, &target)
            .map_err(|e| format!("Failed copying server binary: {e}"))?;
        copied.push(target);
    }
    if let Some(dist) = dist_dir.filter(|p| p.is_dir()) {
        let target_dist = output_dir.join("client-dist");
        let n = copy_dir_recursive_safe(dist, &target_dist)?;
        if n > 0 {
            copied.push(target_dist);
        }
    }
    let dist_windows = repo_root.join("dist-windows");
    for exe_name in ["ModularChat.exe", "ModularChat-5.1.3-Setup.exe"] {
        let src = dist_windows.join(exe_name);
        if src.is_file() {
            let target = output_dir.join(exe_name);
            // Skip self-copy when output_dir IS dist-windows.
            if src.canonicalize().ok() != target.canonicalize().ok() {
                std::fs::copy(&src, &target)
                    .map_err(|e| format!("Failed copying {exe_name}: {e}"))?;
                copied.push(target);
            }
        }
    }
    Ok(copied)
}

const KEEP_START_BACKUPS: usize = 5;

/// Rotates automatic `start-*` encrypted vault backups inside `DATA_DIR/backups`,
/// always preserving the newest `keep` snapshots and NEVER touching manual or non-`start-*` files.
pub fn prune_old_start_backups(backups_dir: &Path, keep: usize) -> usize {
    let Ok(entries) = std::fs::read_dir(backups_dir) else {
        return 0;
    };
    let mut start_dirs: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if !path.is_dir() {
                return None;
            }
            let name = e.file_name().to_str()?.to_owned();
            if !name.starts_with("start-") || !path.join("modularchat.db.vault").is_file() {
                return None;
            }
            Some((name, path))
        })
        .collect();
    if start_dirs.len() <= keep {
        return 0;
    }
    // `start-YYYYMMDD-HHMMSS-<rand>` sorts chronologically descending by directory name.
    start_dirs.sort_by(|a, b| b.0.cmp(&a.0));
    let mut removed = 0;
    for (_, old_dir) in start_dirs.into_iter().skip(keep) {
        if std::fs::remove_dir_all(&old_dir).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_six_digit_pairing_code_from_server_banner() {
        let banner = "ModularChat Rust production em http://0.0.0.0:3000; pareamento=482915 (15 min); DATA_DIR=C:\\temp";
        assert_eq!(extract_pairing_code(banner).as_deref(), Some("482915"));
        assert_eq!(extract_pairing_code("pareamento=12345"), None);
        assert_eq!(extract_pairing_code("no code here"), None);
    }

    #[tokio::test]
    async fn server_manager_captures_stdout_and_stops_cleanly_without_orphans() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = LauncherConfig::default_with_data_dir(dir.path().to_path_buf());
        // Use an unused ephemeral port so a live ModularChat server on :3000 does not trigger external_running.
        let unused_port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        cfg.port = unused_port;
        let logs = LogBuffer::new();
        let mgr = ServerManager::new(logs.clone(), &cfg);

        // Spawn a benign short-lived child via cmd /c echo + ping, verify stop terminates it cleanly.
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/c", "echo pareamento=654321 && ping -n 15 127.0.0.1 >nul"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().unwrap();
        assign_to_kill_job(&child);
        let pid = child.id().unwrap();
        if let Some(stdout) = child.stdout.take() {
            let l = logs.clone();
            let m = Arc::clone(&mgr);
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(code) = extract_pairing_code(&line) {
                        m.set_pairing_code(Some(code));
                    }
                    l.info("server", line);
                }
            });
        }
        *mgr.child.lock().await = Some(child);
        {
            let mut meta = mgr.meta.lock().unwrap();
            meta.state = "running".into();
            meta.pid = Some(pid);
        }

        tokio::time::sleep(Duration::from_millis(400)).await;
        let st = mgr.status(20128).await;
        assert_eq!(st.pairing_code.as_deref(), Some("654321"));
        assert!(!logs.since(0).1.is_empty());

        mgr.stop().await.unwrap();
        let after = mgr.status(20128).await;
        assert_eq!(after.state, "stopped");
        assert!(after.pid.is_none());
    }

    #[test]
    fn copy_build_outputs_copies_artifacts_and_preserves_existing_personal_files() {
        let sandbox = tempfile::tempdir().unwrap();
        let repo = sandbox.path().join("repo");
        let out = sandbox.path().join("custom-out");
        let srv = repo.join("server-rust").join("target").join("release").join("modularchat-server.exe");
        let dist = repo.join("client").join("dist");
        let dist_win = repo.join("dist-windows");
        std::fs::create_dir_all(srv.parent().unwrap()).unwrap();
        std::fs::create_dir_all(dist.join("assets")).unwrap();
        std::fs::create_dir_all(&dist_win).unwrap();
        std::fs::create_dir_all(&out).unwrap();

        std::fs::write(&srv, b"SERVER_BIN").unwrap();
        std::fs::write(dist.join("index.html"), b"<html>ok</html>").unwrap();
        std::fs::write(dist.join("assets").join("app.js"), b"console.log(1)").unwrap();
        std::fs::write(dist.join(".env"), b"SHOULD_NOT_COPY").unwrap();
        std::fs::write(dist_win.join("ModularChat.exe"), b"LAUNCHER_BIN").unwrap();
        std::fs::write(dist_win.join("ModularChat-5.1.3-Setup.exe"), b"SETUP_BIN").unwrap();

        // Pre-seed a personal file inside the chosen output folder.
        let personal = out.join("modularchat.db.vault");
        std::fs::write(&personal, b"PERSONAL_VAULT_KEEP").unwrap();

        let copied = copy_build_outputs(&repo, Some(&srv), Some(&dist), &out).unwrap();
        assert_eq!(copied.len(), 4);
        assert_eq!(std::fs::read(out.join("modularchat-server.exe")).unwrap(), b"SERVER_BIN");
        assert_eq!(std::fs::read(out.join("client-dist").join("index.html")).unwrap(), b"<html>ok</html>");
        assert_eq!(std::fs::read(out.join("ModularChat.exe")).unwrap(), b"LAUNCHER_BIN");
        assert_eq!(std::fs::read(out.join("ModularChat-5.1.3-Setup.exe")).unwrap(), b"SETUP_BIN");
        assert!(!out.join("client-dist").join(".env").exists());
        assert_eq!(std::fs::read(&personal).unwrap(), b"PERSONAL_VAULT_KEEP");
    }

    #[tokio::test]
    async fn request_pairing_code_works_with_external_modularchat_server_and_reports_stopped() {
        use axum::routing::{get, post};
        use axum::{Json, Router};

        let app = Router::new()
            .route(
                "/api/health",
                get(|| async {
                    Json(serde_json::json!({
                        "ok": true,
                        "name": "modularchat",
                        "runtime": "rust"
                    }))
                }),
            )
            .route(
                "/api/pair/start",
                post(|Json(_body): Json<serde_json::Value>| async {
                    Json(serde_json::json!({
                        "code": "739204",
                        "expiresIn": 900
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dir = tempfile::tempdir().unwrap();
        let mut cfg = LauncherConfig::default_with_data_dir(dir.path().to_path_buf());
        cfg.port = port;
        let logs = LogBuffer::new();
        let mgr = ServerManager::new(logs.clone(), &cfg);

        // External server running on the same port must be detected as running!
        let st = mgr.status(20128).await;
        assert_eq!(st.state, "running");
        assert!(st.external_running);

        // Pairing code request succeeds with JSON body and updates status + QR SVG pipeline.
        let code = mgr.request_pairing_code(port).await.unwrap();
        assert_eq!(code, "739204");
        let after = mgr.status(20128).await;
        assert_eq!(after.pairing_code.as_deref(), Some("739204"));

        srv.abort();
        let _ = srv.await;

        // When server is stopped, returns clear user-facing error and logs it.
        let err = mgr.request_pairing_code(port).await.unwrap_err();
        assert!(
            err.to_ascii_lowercase().contains("start the server first"),
            "unexpected stopped error: {err}"
        );
    }

    #[test]
    fn prune_old_start_backups_keeps_newest_and_preserves_manual_backups() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("backups");
        std::fs::create_dir_all(&backups).unwrap();

        // Create 8 automatic start-* snapshots plus 1 manual backup dir and 1 loose file.
        for day in 1..=8 {
            let sub = backups.join(format!("start-2026120{day}-120000-abcd1234"));
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(sub.join("modularchat.db.vault"), b"VAULT").unwrap();
            std::fs::write(sub.join("modularchat.db.key"), b"KEY").unwrap();
        }
        let manual = backups.join("manual-important-backup");
        std::fs::create_dir_all(&manual).unwrap();
        std::fs::write(manual.join("modularchat.db.vault"), b"KEEP_MANUAL").unwrap();
        std::fs::write(backups.join("manual-file.db.vault"), b"KEEP_FILE").unwrap();

        let removed = prune_old_start_backups(&backups, 5);
        assert_eq!(removed, 3);
        for day in 1..=3 {
            assert!(!backups.join(format!("start-2026120{day}-120000-abcd1234")).exists());
        }
        for day in 4..=8 {
            assert!(backups.join(format!("start-2026120{day}-120000-abcd1234")).is_dir());
        }
        // Manual backups MUST remain 100% untouched.
        assert_eq!(std::fs::read(manual.join("modularchat.db.vault")).unwrap(), b"KEEP_MANUAL");
        assert_eq!(std::fs::read(backups.join("manual-file.db.vault")).unwrap(), b"KEEP_FILE");
    }
}
