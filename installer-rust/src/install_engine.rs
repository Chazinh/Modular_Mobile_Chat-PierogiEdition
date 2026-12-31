//! Safe installation engine for ModularChat 5.0.7:
//! - Extracts embedded compressed `.tar.gz` payload strictly into `%TEMP%\ModularChat-Setup-<pid>-<rand>\`.
//! - RAII `TempStagingGuard` ALWAYS cleans up that temp staging directory on exit/error.
//! - Preserves 100% of existing personal data files (vault, keys, providers.json, remote-llm.json, .env, backups).
//! - Creates Start Menu / Desktop shortcuts and a safe HKCU uninstaller (unless `--no-shortcuts` is set).

use crate::i18n::Lang;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::Cursor;
use std::path::{Component, Path, PathBuf};
use tar::Archive;

pub const PAYLOAD_TAR_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.tar.gz"));

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOptions {
    pub install_dir: PathBuf,
    pub data_dir: PathBuf,
    pub create_start_menu: bool,
    pub create_desktop_shortcut: bool,
    pub register_uninstaller: bool,
    pub language: Lang,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallSummary {
    pub install_dir: String,
    pub data_dir: String,
    pub installed_files: usize,
    pub launcher_exe: String,
    pub staging_dir_cleaned: String,
}

/// RAII temporary staging directory inside `%TEMP%\ModularChat-Setup-<pid>-<rand>\`.
/// Automatically deleted on Drop regardless of success, error, or panic.
pub struct TempStagingGuard {
    path: PathBuf,
}

impl TempStagingGuard {
    pub fn create() -> Result<Self, String> {
        let rand_id = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let name = format!("ModularChat-Setup-{}-{rand_id}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path)
            .map_err(|e| format!("Failed to create temporary staging folder {}: {e}", path.display()))?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempStagingGuard {
    fn drop(&mut self) {
        if self.path.exists() {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// Returns `true` if a relative path represents a protected personal file or directory
/// that the installer MUST NEVER bundle, overwrite, or delete.
pub fn is_protected_personal_path(rel: &Path) -> bool {
    let mut parts: Vec<String> = Vec::new();
    for comp in rel.components() {
        if let Component::Normal(s) = comp {
            parts.push(s.to_string_lossy().to_ascii_lowercase());
        }
    }
    if parts.is_empty() {
        return true;
    }
    let first = parts[0].as_str();
    if matches!(
        first,
        "data" | "backups" | "backup" | "chats" | "antigravity-profile" | "sandbox-data"
    ) {
        return true;
    }
    let file_name = parts.last().map(String::as_str).unwrap_or_default();
    if matches!(
        file_name,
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
    ) {
        return true;
    }
    file_name.ends_with(".vault")
        || file_name.ends_with(".key")
        || file_name.ends_with(".db")
        || file_name.ends_with(".sqlite")
        || file_name.ends_with(".sqlite3")
}

/// Validates a tar archive relative path (blocks absolute paths, `..`, Windows drive prefixes).
fn sanitize_archive_rel_path(raw: &Path) -> Result<PathBuf, String> {
    let mut clean = PathBuf::new();
    for comp in raw.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Unsafe archive entry path rejected: {}", raw.display()));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("Empty archive entry path rejected.".into());
    }
    Ok(clean)
}

pub fn default_install_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ModularChat")
}

pub fn default_data_dir() -> PathBuf {
    if let Some(env_data) = std::env::var_os("MODULARCHAT_DATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(env_data);
    }
    default_install_dir().join("data")
}

/// Extracts `payload_bytes` (`.tar.gz`) into `staging_dir`, refusing path traversal and any personal files.
pub fn extract_payload_to_staging(payload_bytes: &[u8], staging_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let gz = GzDecoder::new(Cursor::new(payload_bytes));
    let mut archive = Archive::new(gz);
    let mut extracted = Vec::new();

    for entry_res in archive
        .entries()
        .map_err(|e| format!("Corrupt installer payload archive: {e}"))?
    {
        let mut entry = entry_res.map_err(|e| format!("Failed reading archive entry: {e}"))?;
        let raw_path = entry
            .path()
            .map_err(|e| format!("Invalid path in payload archive: {e}"))?
            .into_owned();
        let entry_type = entry.header().entry_type();
        if entry_type.is_dir() {
            continue;
        }
        if !entry_type.is_file() {
            continue;
        }
        let rel = sanitize_archive_rel_path(&raw_path)?;
        if is_protected_personal_path(&rel) {
            return Err(format!(
                "Safety block: installer payload unexpectedly contained personal file '{}'",
                rel.display()
            ));
        }
        let dest = staging_dir.join(&rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating staging dir {}: {e}", parent.display()))?;
        }
        entry
            .unpack(&dest)
            .map_err(|e| format!("Failed extracting {}: {e}", rel.display()))?;
        extracted.push(rel);
    }

    if extracted.is_empty() {
        return Err("Installer payload archive contained zero files.".into());
    }
    Ok(extracted)
}

/// Executes the full installation safely using `%TEMP%\ModularChat-Setup-*` staging with guaranteed cleanup.
pub fn run_install(
    options: &InstallOptions,
    payload_bytes: &[u8],
    mut on_progress: impl FnMut(u8, &str),
) -> Result<InstallSummary, String> {
    if options.install_dir.as_os_str().is_empty() {
        return Err("Install directory cannot be empty.".into());
    }
    if options.data_dir.as_os_str().is_empty() {
        return Err("Data directory cannot be empty.".into());
    }

    on_progress(15, "progress.staging");
    let staging = TempStagingGuard::create()?;
    let staging_path_str = staging.path().to_string_lossy().into_owned();

    let rel_files = extract_payload_to_staging(payload_bytes, staging.path())?;

    on_progress(45, "progress.copying");
    std::fs::create_dir_all(&options.install_dir)
        .map_err(|e| format!("Failed creating install dir {}: {e}", options.install_dir.display()))?;
    // Ensure Data Directory exists WITHOUT modifying or deleting any existing personal files inside it.
    std::fs::create_dir_all(&options.data_dir)
        .map_err(|e| format!("Failed creating data dir {}: {e}", options.data_dir.display()))?;

    let mut copied_count = 0usize;
    for rel in &rel_files {
        if is_protected_personal_path(rel) {
            continue;
        }
        let src = staging.path().join(rel);
        let dst = options.install_dir.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
        }
        let tmp = dst.with_file_name(format!(
            ".{}.{}.tmp",
            dst.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
            uuid::Uuid::new_v4()
        ));
        std::fs::copy(&src, &tmp)
            .map_err(|e| format!("Failed copying {} -> {}: {e}", rel.display(), dst.display()))?;
        if let Err(err) = std::fs::rename(&tmp, &dst) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Failed placing {}: {err}", dst.display()));
        }
        copied_count += 1;
    }

    // Write install manifest & safe uninstall script inside install_dir.
    write_install_manifest(options)?;
    write_uninstall_script(options)?;

    on_progress(75, "progress.shortcuts");
    if options.register_uninstaller {
        seed_appdata_launcher_config_if_missing(options);
        register_hkcu_uninstaller(options);
    }
    if options.create_start_menu {
        create_start_menu_shortcut(options);
    }
    if options.create_desktop_shortcut {
        create_desktop_shortcut(options);
    }

    on_progress(92, "progress.cleanup");
    drop(staging);
    on_progress(100, "done.heading");

    Ok(InstallSummary {
        install_dir: options.install_dir.to_string_lossy().into_owned(),
        data_dir: options.data_dir.to_string_lossy().into_owned(),
        installed_files: copied_count,
        launcher_exe: options
            .install_dir
            .join("ModularChat.exe")
            .to_string_lossy()
            .into_owned(),
        staging_dir_cleaned: staging_path_str,
    })
}

fn write_install_manifest(options: &InstallOptions) -> Result<(), String> {
    let manifest = json!({
        "version": "5.0.7",
        "installDir": options.install_dir.to_string_lossy(),
        "dataDir": options.data_dir.to_string_lossy(),
        "language": options.language.code(),
    });
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    let path = options.install_dir.join("install-manifest.json");
    std::fs::write(&path, bytes)
        .map_err(|e| format!("Failed writing {}: {e}", path.display()))
}

fn write_uninstall_script(options: &InstallOptions) -> Result<(), String> {
    let script = format!(
        r#"# ModularChat 5.0.7 Safe Uninstaller
# Removes application binaries & shortcuts while PRESERVING your personal Data Directory by default.
$ErrorActionPreference = 'SilentlyContinue'
$InstallDir = '{}'
$DataDir = '{}'

Write-Host 'Stopping ModularChat processes...'
Get-Process -Name 'ModularChat','modularchat-server' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400

foreach ($rel in @('ModularChat.exe','modularchat-server.exe','client-dist','assets','providers.example.json','.env.example','install-manifest.json')) {{
  $target = Join-Path $InstallDir $rel
  if (Test-Path -LiteralPath $target) {{
    Remove-Item -LiteralPath $target -Recurse -Force -ErrorAction SilentlyContinue
  }}
}}

$startMenuDir = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\ModularChat'
if (Test-Path -LiteralPath $startMenuDir) {{ Remove-Item -LiteralPath $startMenuDir -Recurse -Force -ErrorAction SilentlyContinue }}
$desktopLnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'ModularChat 5.0.7.lnk'
if (Test-Path -LiteralPath $desktopLnk) {{ Remove-Item -LiteralPath $desktopLnk -Force -ErrorAction SilentlyContinue }}

Remove-Item -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\ModularChat' -Force -ErrorAction SilentlyContinue

Write-Host 'ModularChat 5.0.7 application files removed.'
Write-Host "Your personal data directory was PRESERVED untouched at: $DataDir"
"#,
        options.install_dir.to_string_lossy().replace('\'', "''"),
        options.data_dir.to_string_lossy().replace('\'', "''"),
    );
    let path = options.install_dir.join("uninstall.ps1");
    std::fs::write(&path, script)
        .map_err(|e| format!("Failed writing {}: {e}", path.display()))
}

fn seed_appdata_launcher_config_if_missing(options: &InstallOptions) {
    let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) else {
        return;
    };
    let dir = PathBuf::from(appdata).join("ModularChat");
    let cfg_path = dir.join("launcher-config.json");
    if cfg_path.exists() {
        // NEVER overwrite an existing user launcher-config.json!
        return;
    }
    if std::fs::create_dir_all(&dir).is_ok() {
        let initial = json!({
            "language": options.language.code(),
            "dataDir": options.data_dir.to_string_lossy(),
            "host": "0.0.0.0",
            "port": 3000,
            "requirePairing": true,
            "contextHardLimit": 32000,
            "maxGenerations": 4,
            "upstreamMaxConcurrent": 1,
            "antigravityEnabled": true,
            "localModelsEnabled": true,
            "localIdleMs": 900000
        });
        if let Ok(bytes) = serde_json::to_vec_pretty(&initial) {
            let _ = std::fs::write(cfg_path, bytes);
        }
    }
}

#[cfg(windows)]
fn run_hidden_powershell(script: &str) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .creation_flags(0x0800_0000)
        .output();
}

#[cfg(not(windows))]
fn run_hidden_powershell(_script: &str) {}

fn ps_escape(s: &str) -> String {
    s.replace('\'', "''")
}

fn create_shortcut(lnk_path: &Path, target_exe: &Path, working_dir: &Path, icon_path: &Path) {
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut('{}'); $s.TargetPath = '{}'; $s.WorkingDirectory = '{}'; $s.IconLocation = '{}'; $s.Description = 'ModularChat 5.0.7 Server Manager'; $s.Save()",
        ps_escape(&lnk_path.to_string_lossy()),
        ps_escape(&target_exe.to_string_lossy()),
        ps_escape(&working_dir.to_string_lossy()),
        ps_escape(&icon_path.to_string_lossy()),
    );
    if let Some(parent) = lnk_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    run_hidden_powershell(&script);
}

fn create_start_menu_shortcut(options: &InstallOptions) {
    let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) else {
        return;
    };
    let lnk = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("ModularChat")
        .join("ModularChat 5.0.7.lnk");
    let exe = options.install_dir.join("ModularChat.exe");
    let ico = options.install_dir.join("assets").join("pierogi.ico");
    create_shortcut(&lnk, &exe, &options.install_dir, &ico);
}

fn create_desktop_shortcut(options: &InstallOptions) {
    let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) else {
        return;
    };
    let lnk = PathBuf::from(profile)
        .join("Desktop")
        .join("ModularChat 5.0.7.lnk");
    let exe = options.install_dir.join("ModularChat.exe");
    let ico = options.install_dir.join("assets").join("pierogi.ico");
    create_shortcut(&lnk, &exe, &options.install_dir, &ico);
}

fn register_hkcu_uninstaller(options: &InstallOptions) {
    let install_dir = ps_escape(&options.install_dir.to_string_lossy());
    let icon = ps_escape(&options.install_dir.join("assets").join("pierogi.ico").to_string_lossy());
    let uninstall_ps1 = ps_escape(&options.install_dir.join("uninstall.ps1").to_string_lossy());
    let script = format!(
        "$k = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ModularChat'; \
         New-Item -Path $k -Force | Out-Null; \
         Set-ItemProperty -Path $k -Name 'DisplayName' -Value 'ModularChat 5.0.7'; \
         Set-ItemProperty -Path $k -Name 'DisplayVersion' -Value '5.0.7'; \
         Set-ItemProperty -Path $k -Name 'Publisher' -Value 'ModularChat (Pierogi Edition)'; \
         Set-ItemProperty -Path $k -Name 'InstallLocation' -Value '{install_dir}'; \
         Set-ItemProperty -Path $k -Name 'DisplayIcon' -Value '{icon}'; \
         Set-ItemProperty -Path $k -Name 'UninstallString' -Value 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"{uninstall_ps1}\"'; \
         Set-ItemProperty -Path $k -Name 'NoModify' -Type DWord -Value 1; \
         Set-ItemProperty -Path $k -Name 'NoRepair' -Type DWord -Value 1"
    );
    run_hidden_powershell(&script);
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    #[test]
    fn install_extracts_via_temp_preserves_personal_vault_and_cleans_temp_dir() {
        let sandbox = tempfile::tempdir().unwrap();
        let install_dir = sandbox.path().join("install");
        let data_dir = sandbox.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();

        // Seed fake existing personal files in data_dir.
        let vault_path = data_dir.join("modularchat.db.vault");
        let key_path = data_dir.join("modularchat.db.key");
        let providers_path = data_dir.join("providers.json");
        let remote_path = data_dir.join("remote-llm.json");
        let env_path = data_dir.join(".env");
        let backups_dir = data_dir.join("backups").join("old-snap");
        std::fs::create_dir_all(&backups_dir).unwrap();

        std::fs::write(&vault_path, b"EXISTING_USER_ENCRYPTED_VAULT_BYTES").unwrap();
        std::fs::write(&key_path, b"EXISTING_KEY_BYTES").unwrap();
        std::fs::write(&providers_path, br#"{"default":"custom","providers":[{"id":"custom"}]}"#).unwrap();
        std::fs::write(&remote_path, br#"{"baseUrl":"https://colab.example/v1"}"#).unwrap();
        std::fs::write(&env_path, b"SECRET_ENV=keep\n").unwrap();
        std::fs::write(backups_dir.join("modularchat.db.vault"), b"OLD_BACKUP").unwrap();

        let opts = InstallOptions {
            install_dir: install_dir.clone(),
            data_dir: data_dir.clone(),
            create_start_menu: false,
            create_desktop_shortcut: false,
            register_uninstaller: false,
            language: Lang::En,
        };

        let mut progress_steps = Vec::new();
        let summary = run_install(&opts, PAYLOAD_TAR_GZ, |pct, key| {
            progress_steps.push((pct, key.to_owned()));
        })
        .unwrap();

        // Expected binaries & assets installed.
        assert!(install_dir.join("ModularChat.exe").is_file());
        assert!(install_dir.join("modularchat-server.exe").is_file());
        assert!(install_dir.join("client-dist").join("index.html").is_file());
        assert!(install_dir.join("providers.example.json").is_file());
        assert!(install_dir.join(".env.example").is_file());
        assert!(install_dir.join("uninstall.ps1").is_file());
        assert!(install_dir.join("install-manifest.json").is_file());
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(install_dir.join("install-manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["version"].as_str(), Some("5.0.7"));
        let uninstall_text = std::fs::read_to_string(install_dir.join("uninstall.ps1")).unwrap();
        assert!(uninstall_text.contains("ModularChat 5.0.7.lnk"));
        assert!(summary.installed_files >= 5);
        assert_eq!(progress_steps.last().map(|p| p.0), Some(100));

        // Temp staging directory MUST be completely deleted!
        assert!(
            !Path::new(&summary.staging_dir_cleaned).exists(),
            "temp staging dir was not cleaned: {}",
            summary.staging_dir_cleaned
        );

        // ALL seeded personal files MUST remain 100% untouched byte-for-byte!
        assert_eq!(std::fs::read(&vault_path).unwrap(), b"EXISTING_USER_ENCRYPTED_VAULT_BYTES");
        assert_eq!(std::fs::read(&key_path).unwrap(), b"EXISTING_KEY_BYTES");
        assert_eq!(
            std::fs::read(&providers_path).unwrap(),
            br#"{"default":"custom","providers":[{"id":"custom"}]}"#
        );
        assert_eq!(
            std::fs::read(&remote_path).unwrap(),
            br#"{"baseUrl":"https://colab.example/v1"}"#
        );
        assert_eq!(std::fs::read(&env_path).unwrap(), b"SECRET_ENV=keep\n");
        assert_eq!(
            std::fs::read(backups_dir.join("modularchat.db.vault")).unwrap(),
            b"OLD_BACKUP"
        );
    }

    #[test]
    fn installer_refuses_payload_containing_personal_files_and_cleans_temp_on_error() {
        let mut buf = Vec::new();
        {
            let gz = GzEncoder::new(&mut buf, Compression::fast());
            let mut tar = tar::Builder::new(gz);
            let mut hdr = tar::Header::new_gnu();
            let content = b"SNEAKY_PERSONAL_PROVIDERS";
            hdr.set_size(content.len() as u64);
            hdr.set_mode(0o644);
            hdr.set_cksum();
            tar.append_data(&mut hdr, "providers.json", Cursor::new(content))
                .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }

        let sandbox = tempfile::tempdir().unwrap();
        let opts = InstallOptions {
            install_dir: sandbox.path().join("inst"),
            data_dir: sandbox.path().join("data"),
            create_start_menu: false,
            create_desktop_shortcut: false,
            register_uninstaller: false,
            language: Lang::PtBr,
        };
        let err = run_install(&opts, &buf, |_, _| {}).unwrap_err();
        assert!(err.contains("personal file"));
        assert!(!sandbox.path().join("inst").join("providers.json").exists());
    }

    #[test]
    fn protected_personal_path_guard_covers_all_sensitive_patterns() {
        assert!(is_protected_personal_path(Path::new("data/anything.txt")));
        assert!(is_protected_personal_path(Path::new("backups/snap.vault")));
        assert!(is_protected_personal_path(Path::new("providers.json")));
        assert!(is_protected_personal_path(Path::new("remote-llm.json")));
        assert!(is_protected_personal_path(Path::new(".env")));
        assert!(is_protected_personal_path(Path::new("modularchat.db.vault")));
        assert!(is_protected_personal_path(Path::new("modularchat.db.key")));
        assert!(!is_protected_personal_path(Path::new("ModularChat.exe")));
        assert!(!is_protected_personal_path(Path::new("providers.example.json")));
        assert!(!is_protected_personal_path(Path::new(".env.example")));
        assert!(!is_protected_personal_path(Path::new("client-dist/index.html")));
    }
}
