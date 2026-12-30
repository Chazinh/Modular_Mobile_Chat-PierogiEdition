//! Antigravity CLI account discovery & switching, Colab CLI detection,
//! single primary active LAN IPv4 selection (filtering virtual adapters), and local QR SVG generation.

use crate::logs::LogBuffer;
use qrcode::QrCode;
use qrcode::render::svg;
use serde::Serialize;
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanCandidate {
    pub adapter_name: String,
    pub ip: Ipv4Addr,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LanSelection {
    pub primary_ip: Option<String>,
    pub primary_adapter: Option<String>,
    pub primary_mac: Option<String>,
    pub hostname: String,
    pub secondary_ips: Vec<String>,
}

const VIRTUAL_ADAPTER_PATTERNS: &[&str] = &[
    "vethernet",
    "wsl",
    "hyper-v",
    "virtualbox",
    "vbox",
    "vmware",
    "vmnet",
    "docker",
    "tailscale",
    "zerotier",
    "loopback",
    "npcap",
    "bluetooth",
    "tap-windows",
    "wintun",
    "wireguard",
    "hamachi",
    "radmin",
    "nordlynx",
    "protonvpn",
    "utun",
    "virbr",
    "br-",
    "veth",
    "cni",
    "flannel",
    "kube",
];

pub fn is_virtual_adapter_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    VIRTUAL_ADAPTER_PATTERNS
        .iter()
        .any(|pat| lower.contains(pat))
}

pub fn is_usable_lan_ipv4(ip: Ipv4Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() || ip.is_broadcast() || ip.is_multicast() {
        return false;
    }
    let [a, b, _, _] = ip.octets();
    // Exclude CGNAT / Tailscale overlay range 100.64.0.0/10
    if a == 100 && (64..=127).contains(&b) {
        return false;
    }
    true
}

pub fn is_rfc1918(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168)
}

fn candidate_priority(c: &LanCandidate) -> (u8, u8, u8) {
    let [a, b, _, _] = c.ip.octets();
    let subnet_rank = if a == 192 && b == 168 {
        0
    } else if a == 10 {
        1
    } else if a == 172 && (16..=31).contains(&b) {
        2
    } else {
        3
    };
    let lower = c.adapter_name.to_ascii_lowercase();
    let iface_rank = if lower.contains("wi-fi") || lower.contains("wifi") || lower.contains("wlan") || lower.contains("wireless") {
        0
    } else if lower.contains("ethernet") || lower.contains("eth") || lower.contains("en0") {
        1
    } else {
        2
    };
    (iface_rank, subnet_rank, 0)
}

/// Pure, deterministic primary LAN IPv4 selection:
/// 1. Prefer the OS default-route outbound IPv4 (`route_ip`) whenever it is a usable non-virtual LAN IP.
/// 2. Exclude virtual adapters (WSL, vEthernet, Hyper-V, VirtualBox, VMware, Docker, Tailscale, ZeroTier, Loopback)
///    and unusable subnets (`127.x`, `169.254.x`, CGNAT `100.64.0.0/10`).
/// 3. Return a single clear `primary_ip` plus any extra non-virtual `secondary_ips`.
pub fn select_primary_lan_ip(route_ip: Option<Ipv4Addr>, candidates: &[LanCandidate]) -> LanSelection {
    let mut physical: Vec<LanCandidate> = candidates
        .iter()
        .filter(|c| is_usable_lan_ipv4(c.ip) && !is_virtual_adapter_name(&c.adapter_name))
        .cloned()
        .collect();
    physical.sort_by_key(candidate_priority);

    let route_is_virtual = route_ip.is_some_and(|rip| {
        candidates
            .iter()
            .any(|c| c.ip == rip && is_virtual_adapter_name(&c.adapter_name))
    });

    let primary = if let Some(rip) = route_ip
        && is_usable_lan_ipv4(rip)
        && !route_is_virtual
    {
        Some(rip)
    } else {
        physical.first().map(|c| c.ip)
    };

    let mut primary_adapter = None;
    if let Some(pip) = primary {
        primary_adapter = candidates
            .iter()
            .find(|c| c.ip == pip && !is_virtual_adapter_name(&c.adapter_name))
            .map(|c| c.adapter_name.clone());
    }

    let mut secondary = Vec::new();
    for c in physical {
        if Some(c.ip) != primary {
            let s = c.ip.to_string();
            if !secondary.contains(&s) {
                secondary.push(s);
            }
        }
    }

    LanSelection {
        primary_ip: primary.map(|ip| ip.to_string()),
        primary_adapter,
        primary_mac: None,
        hostname: detect_pc_hostname(),
        secondary_ips: secondary,
    }
}

pub fn detect_pc_hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ModularChat-PC".to_owned())
}

pub fn format_mac_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 6 || bytes.iter().all(|&b| b == 0) {
        return None;
    }
    Some(format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
    ))
}

/// Looks up the hardware MAC address of the Windows adapter owning `target_ip` via `GetAdaptersInfo`.
#[cfg(windows)]
fn lookup_mac_for_ipv4(target_ip: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersInfo, IP_ADAPTER_INFO, IP_ADDR_STRING,
    };

    let mut buf_len: u32 = 0;
    // SAFETY: querying required buffer size with null pointer is explicitly documented by Win32 GetAdaptersInfo.
    let rc = unsafe { GetAdaptersInfo(std::ptr::null_mut(), &mut buf_len) };
    if rc != ERROR_BUFFER_OVERFLOW && rc != ERROR_SUCCESS {
        return None;
    }
    if buf_len == 0 {
        return None;
    }
    let mut buffer = vec![0u8; buf_len as usize];
    // SAFETY: `buffer` is allocated with `buf_len` bytes.
    let rc = unsafe { GetAdaptersInfo(buffer.as_mut_ptr().cast::<IP_ADAPTER_INFO>(), &mut buf_len) };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let mut ptr = buffer.as_ptr().cast::<IP_ADAPTER_INFO>();
    while !ptr.is_null() {
        // SAFETY: `ptr` walks the linked list allocated inside `buffer`.
        let adapter = unsafe { &*ptr };
        let mut ip_ptr: *const IP_ADDR_STRING = &adapter.IpAddressList;
        let mut matched = false;
        while !ip_ptr.is_null() {
            let ip_node = unsafe { &*ip_ptr };
            let raw = &ip_node.IpAddress.String;
            let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
            let ip_bytes: Vec<u8> = raw[..end].iter().map(|&b| b as u8).collect();
            let ip_str = String::from_utf8_lossy(&ip_bytes);
            if ip_str.trim() == target_ip {
                matched = true;
                break;
            }
            ip_ptr = ip_node.Next;
        }
        if matched {
            let len = (adapter.AddressLength as usize).min(adapter.Address.len());
            return format_mac_bytes(&adapter.Address[..len]);
        }
        ptr = adapter.Next;
    }
    None
}

#[cfg(not(windows))]
fn lookup_mac_for_ipv4(_target_ip: &str) -> Option<String> {
    None
}

pub fn percent_encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Builds the canonical v5.0 one-tap mobile pairing QR URL matching `@pairing-hosting`:
/// `http://<primary-lan-ip>:<PORT>/?pair=<6-digit-code>&name=<url-encoded-pc-hostname>[&mac=<url-encoded-mac>]`
pub fn build_pairing_qr_url(
    base_url: &str,
    code: Option<&str>,
    hostname: &str,
    mac: Option<&str>,
) -> String {
    let clean_base = base_url.trim().trim_end_matches('/');
    let Some(c) = code.map(str::trim).filter(|c| !c.is_empty()) else {
        return clean_base.to_owned();
    };
    let mut url = format!(
        "{clean_base}/?pair={}&name={}",
        percent_encode_component(c),
        percent_encode_component(hostname.trim())
    );
    if let Some(m) = mac.map(str::trim).filter(|m| !m.is_empty()) {
        url.push_str("&mac=");
        url.push_str(&percent_encode_component(m));
    }
    url
}

/// Queries the OS outbound routing table via an unbound UDP connect (sends zero packets)
/// to find the exact local IPv4 address of the active default-gateway interface.
fn probe_default_route_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    // UDP connect only queries the OS route table; no packet is sent on the wire.
    socket.connect("1.1.1.1:80").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(v4) => Some(v4),
        IpAddr::V6(_) => None,
    }
}

pub fn detect_lan_ips() -> LanSelection {
    let route_ip = probe_default_route_ipv4();
    let candidates: Vec<LanCandidate> = local_ip_address::list_afinet_netifas()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(name, ip)| match ip {
            IpAddr::V4(v4) => Some(LanCandidate {
                adapter_name: name,
                ip: v4,
            }),
            IpAddr::V6(_) => None,
        })
        .collect();
    let mut sel = select_primary_lan_ip(route_ip, &candidates);
    if let Some(ref pip) = sel.primary_ip {
        sel.primary_mac = lookup_mac_for_ipv4(pip);
    }
    sel
}

/// Generates a clean inline SVG QR code for mobile LAN pairing URLs (zero external network calls).
pub fn render_qr_svg(payload: &str) -> Option<String> {
    let code = QrCode::new(payload.as_bytes()).ok()?;
    let svg_markup = code
        .render::<svg::Color>()
        .min_dimensions(184, 184)
        .dark_color(svg::Color("#1a0b15"))
        .light_color(svg::Color("#faf4f8"))
        .quiet_zone(true)
        .build();
    Some(svg_markup)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AntigravityInfo {
    pub binary_found: bool,
    pub binary_path: Option<String>,
    pub profile_dir: String,
    pub disconnected: bool,
    pub has_isolated_token: bool,
    pub has_unified_session: bool,
    pub authenticated: bool,
    pub account_summary: Option<String>,
    pub routes: Vec<String>,
}

/// Mirrors `server-rust/src/antigravity.rs::resolve_binary` so PC Manager & server agree 100%.
pub fn resolve_antigravity_binary(explicit_override: &str) -> Option<PathBuf> {
    let trimmed = explicit_override.trim();
    if !trimmed.is_empty() {
        let p = PathBuf::from(trimmed);
        return p.is_file().then_some(p);
    }
    if let Ok(env_bin) = std::env::var("MC_ANTIGRAVITY_BIN") {
        let t = env_bin.trim();
        if !t.is_empty() {
            let p = PathBuf::from(t);
            return p.is_file().then_some(p);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        let names: &[&str] = if cfg!(windows) {
            &["agy.exe", "agy.cmd"]
        } else {
            &["agy", "antigravity"]
        };
        for dir in std::env::split_paths(&path_var) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)?;
    let t3_root = home
        .join(".t3")
        .join("tools")
        .join("antigravity-acp")
        .join("win32-x64");
    if let Ok(text) = std::fs::read_to_string(t3_root.join("active.json"))
        && let Ok(val) = serde_json::from_str::<Value>(&text)
        && let Some(rel) = val["releaseId"].as_str()
        && !rel.is_empty()
        && !rel.contains(['/', '\\', '.'])
    {
        let exe = t3_root.join("versions").join(rel).join("agy.exe");
        if exe.is_file() {
            return Some(exe);
        }
    }
    let cli_bin = home
        .join(".gemini")
        .join("antigravity-cli")
        .join("bin")
        .join(if cfg!(windows) { "agy.exe" } else { "agy" });
    cli_bin.is_file().then_some(cli_bin)
}

pub fn antigravity_profile_dir(data_dir: &Path) -> PathBuf {
    std::env::var_os("MC_ANTIGRAVITY_PROFILE_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir.join("antigravity-profile"))
}

fn has_unified_session_marker() -> bool {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .is_some_and(|home| {
            home.join(".gemini")
                .join("antigravity-unified-session")
                .is_file()
        })
}

/// Inspects Antigravity CLI state using existence-only token checks (NEVER reads token file contents)
/// plus optional non-interactive `agy login --status` query.
pub async fn inspect_antigravity(
    data_dir: &Path,
    explicit_bin: &str,
    probe_cli_status: bool,
) -> AntigravityInfo {
    let bin = resolve_antigravity_binary(explicit_bin);
    let profile = antigravity_profile_dir(data_dir);
    let disconnected = profile.join("disconnected").is_file();
    let has_isolated_token = profile
        .join("antigravity-acp")
        .join("acp_token.json")
        .is_file();
    let has_unified_session = has_unified_session_marker();

    let mut account_summary = None;
    let mut cli_authed = false;
    if probe_cli_status
        && let Some(ref exe) = bin
        && !disconnected
    {
        let mut cmd = Command::new(exe);
        cmd.args(["login", "--status"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(Ok(output)) =
            tokio::time::timeout(std::time::Duration::from_secs(5), cmd.output()).await
        {
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if output.status.success() {
                cli_authed = true;
                if !stdout.is_empty() {
                    account_summary = Some(stdout.lines().next().unwrap_or_default().to_owned());
                }
            }
        }
    }

    let authenticated = !disconnected && (has_isolated_token || has_unified_session || cli_authed);

    AntigravityInfo {
        binary_found: bin.is_some(),
        binary_path: bin.map(|p| p.to_string_lossy().into_owned()),
        profile_dir: profile.to_string_lossy().into_owned(),
        disconnected,
        has_isolated_token,
        has_unified_session,
        authenticated,
        account_summary,
        routes: vec![
            "antigravity:gemini-helium".into(),
            "antigravity:gemini-4-neon".into(),
        ],
    }
}

/// Disconnects ModularChat's isolated Antigravity profile only (matches `start-server.ps1 -AntigravityLogout`).
/// Preserves the user's PC-wide Antigravity CLI session and all personal chat vaults.
pub fn disconnect_antigravity_local(data_dir: &Path, logs: &LogBuffer) -> Result<(), String> {
    let profile = antigravity_profile_dir(data_dir);
    std::fs::create_dir_all(&profile)
        .map_err(|e| format!("Failed to access Antigravity profile dir: {e}"))?;
    for rel in [
        Path::new("antigravity-acp").join("acp_token.json"),
        PathBuf::from("acp_sessions.json"),
    ] {
        let p = profile.join(rel);
        if p.is_file() {
            let _ = std::fs::remove_file(&p);
        }
    }
    std::fs::write(profile.join("disconnected"), b"1")
        .map_err(|e| format!("Failed to write disconnected marker: {e}"))?;
    logs.info(
        "auth",
        "Disconnected Google account from ModularChat isolated profile (system agy session preserved).",
    );
    Ok(())
}

/// Runs `agy.exe login` (or isolated `acp --login` fallback) in the background,
/// streaming output into the built-in Terminal log buffer.
pub async fn start_antigravity_login(
    data_dir: PathBuf,
    explicit_bin: String,
    logs: LogBuffer,
) -> Result<String, String> {
    let exe = resolve_antigravity_binary(&explicit_bin)
        .ok_or_else(|| "Antigravity CLI (agy.exe) not found on this PC.".to_owned())?;
    let profile = antigravity_profile_dir(&data_dir);
    std::fs::create_dir_all(&profile)
        .map_err(|e| format!("Failed to create Antigravity profile dir: {e}"))?;
    let disc = profile.join("disconnected");
    if disc.is_file() {
        let _ = std::fs::remove_file(&disc);
    }

    logs.info("auth", format!("Starting Google sign-in via {} ...", exe.display()));

    tokio::spawn(async move {
        let mut cmd = Command::new(&exe);
        cmd.arg("login")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        match cmd.spawn() {
            Ok(mut child) => {
                if let Some(stdout) = child.stdout.take() {
                    let l = logs.clone();
                    tokio::spawn(async move {
                        let mut lines = BufReader::new(stdout).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            if !line.trim().is_empty() {
                                l.info("auth", line);
                            }
                        }
                    });
                }
                if let Some(stderr) = child.stderr.take() {
                    let l = logs.clone();
                    tokio::spawn(async move {
                        let mut lines = BufReader::new(stderr).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            if !line.trim().is_empty() {
                                l.warn("auth", line);
                            }
                        }
                    });
                }
                match child.wait().await {
                    Ok(status) if status.success() => {
                        logs.info("auth", "Antigravity CLI Google login completed.");
                    }
                    Ok(status) => {
                        logs.warn(
                            "auth",
                            format!("Antigravity login exited with status {status}."),
                        );
                    }
                    Err(e) => {
                        logs.error("auth", format!("Antigravity login wait error: {e}"));
                    }
                }
            }
            Err(e) => {
                logs.error("auth", format!("Failed to spawn agy login: {e}"));
            }
        }
    });

    Ok("Google login started in your default browser. Check the Terminal drawer for details.".into())
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColabCliInfo {
    pub cli_found: bool,
    pub cli_path: Option<String>,
    pub script_found: bool,
}

pub fn resolve_colab_cli() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("MC_COLAB_EXE") {
        let p = PathBuf::from(explicit.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let path_var = std::env::var_os("PATH")?;
    let names: &[&str] = if cfg!(windows) {
        &["colab.exe", "colab.cmd", "colab.bat"]
    } else {
        &["colab"]
    };
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn inspect_colab(script_path: Option<&Path>) -> ColabCliInfo {
    let cli = resolve_colab_cli();
    ColabCliInfo {
        cli_found: cli.is_some(),
        cli_path: cli.map(|p| p.to_string_lossy().into_owned()),
        script_found: script_path.is_some_and(Path::is_file),
    }
}

/// Runs a Colab action (`status`, `stop`, `switch-account`) in background with output streamed to Terminal.
pub async fn run_colab_action(
    action: &str,
    data_dir: PathBuf,
    script_path: Option<PathBuf>,
    logs: LogBuffer,
) -> Result<String, String> {
    let cli = resolve_colab_cli();
    if script_path.is_none() && cli.is_none() {
        return Err("Colab CLI (`colab`) not found on PATH.".into());
    }

    let action_owned = action.to_owned();
    logs.info("colab", format!("Running Colab action: {action_owned}"));

    tokio::spawn(async move {
        let mut cmd = if let Some(script) = script_path.filter(|p| p.is_file()) {
            let flag = match action_owned.as_str() {
                "stop" => "-Stop",
                "switch-account" => "-SwitchAccount",
                _ => "-Status",
            };
            let mut c = Command::new("powershell.exe");
            c.args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                &script.to_string_lossy(),
                flag,
            ])
            .env("MODULARCHAT_DATA", &data_dir);
            c
        } else {
            let exe = cli.unwrap();
            let mut c = Command::new(exe);
            match action_owned.as_str() {
                "stop" => {
                    c.args(["stop", "-s", "gemma4-l4"]);
                }
                "switch-account" => {
                    c.args(["logout"]);
                }
                _ => {
                    c.args(["sessions"]);
                }
            }
            c
        };

        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        match cmd.spawn() {
            Ok(mut child) => {
                if let Some(stdout) = child.stdout.take() {
                    let l = logs.clone();
                    tokio::spawn(async move {
                        let mut lines = BufReader::new(stdout).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            if !line.trim().is_empty() {
                                l.info("colab", line);
                            }
                        }
                    });
                }
                if let Some(stderr) = child.stderr.take() {
                    let l = logs.clone();
                    tokio::spawn(async move {
                        let mut lines = BufReader::new(stderr).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            if !line.trim().is_empty() {
                                l.warn("colab", line);
                            }
                        }
                    });
                }
                if let Ok(st) = child.wait().await {
                    logs.info("colab", format!("Colab action '{action_owned}' finished ({st})."));
                }
            }
            Err(e) => {
                logs.error("colab", format!("Failed to start Colab command: {e}"));
            }
        }
    });

    Ok(format!("Colab '{action}' started. Check the Terminal drawer for live output."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_ip_selection_prefers_default_route_wifi_over_wsl_hyperv_vbox_and_apipa() {
        let candidates = vec![
            LanCandidate {
                adapter_name: "vEthernet (WSL (Hyper-V firewall))".into(),
                ip: Ipv4Addr::new(172, 24, 160, 1),
            },
            LanCandidate {
                adapter_name: "VirtualBox Host-Only Network".into(),
                ip: Ipv4Addr::new(192, 168, 56, 1),
            },
            LanCandidate {
                adapter_name: "Tailscale".into(),
                ip: Ipv4Addr::new(100, 101, 202, 5),
            },
            LanCandidate {
                adapter_name: "Ethernet 2".into(),
                ip: Ipv4Addr::new(169, 254, 12, 34),
            },
            LanCandidate {
                adapter_name: "Loopback Pseudo-Interface 1".into(),
                ip: Ipv4Addr::new(127, 0, 0, 1),
            },
            LanCandidate {
                adapter_name: "Wi-Fi".into(),
                ip: Ipv4Addr::new(192, 168, 1, 42),
            },
        ];

        // Case 1: OS route table returns the active Wi-Fi IP -> single primary IP, zero virtual noise.
        let sel = select_primary_lan_ip(Some(Ipv4Addr::new(192, 168, 1, 42)), &candidates);
        assert_eq!(sel.primary_ip.as_deref(), Some("192.168.1.42"));
        assert!(sel.secondary_ips.is_empty());

        // Case 2: OS route table unavailable -> still picks Wi-Fi RFC1918 and excludes WSL/VBox/Tailscale/APIPA.
        let sel_no_route = select_primary_lan_ip(None, &candidates);
        assert_eq!(sel_no_route.primary_ip.as_deref(), Some("192.168.1.42"));
        assert!(sel_no_route.secondary_ips.is_empty());

        // Case 3: OS route points to a VPN/virtual adapter -> falls back to physical Wi-Fi for phone LAN pairing.
        let sel_vpn_route = select_primary_lan_ip(Some(Ipv4Addr::new(100, 101, 202, 5)), &candidates);
        assert_eq!(sel_vpn_route.primary_ip.as_deref(), Some("192.168.1.42"));
        assert!(sel_vpn_route.secondary_ips.is_empty());
    }

    #[test]
    fn lan_ip_selection_returns_single_primary_when_both_wifi_and_ethernet_exist() {
        let candidates = vec![
            LanCandidate {
                adapter_name: "VMware Network Adapter VMnet8".into(),
                ip: Ipv4Addr::new(192, 168, 152, 1),
            },
            LanCandidate {
                adapter_name: "Ethernet".into(),
                ip: Ipv4Addr::new(192, 168, 0, 15),
            },
            LanCandidate {
                adapter_name: "Wi-Fi".into(),
                ip: Ipv4Addr::new(192, 168, 0, 28),
            },
        ];

        // Active default route is Ethernet -> Ethernet is primary, Wi-Fi is tucked into secondary, VMware excluded.
        let sel = select_primary_lan_ip(Some(Ipv4Addr::new(192, 168, 0, 15)), &candidates);
        assert_eq!(sel.primary_ip.as_deref(), Some("192.168.0.15"));
        assert_eq!(sel.secondary_ips, vec!["192.168.0.28".to_owned()]);
    }

    #[test]
    fn qr_svg_and_pairing_payload_match_canonical_contract() {
        let url = build_pairing_qr_url(
            "http://192.168.1.42:3000",
            Some("482915"),
            "My Gaming PC",
            Some("AA:BB:CC:DD:EE:FF"),
        );
        assert_eq!(
            url,
            "http://192.168.1.42:3000/?pair=482915&name=My%20Gaming%20PC&mac=AA%3ABB%3ACC%3ADD%3AEE%3AFF"
        );
        let url_no_mac = build_pairing_qr_url("http://192.168.1.42:3000", Some("482915"), "Workstation", None);
        assert_eq!(url_no_mac, "http://192.168.1.42:3000/?pair=482915&name=Workstation");
        let url_no_code = build_pairing_qr_url("http://192.168.1.42:3000/", None, "Workstation", None);
        assert_eq!(url_no_code, "http://192.168.1.42:3000");

        assert_eq!(
            format_mac_bytes(&[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]).as_deref(),
            Some("AA:BB:CC:DD:EE:FF")
        );
        assert_eq!(format_mac_bytes(&[0, 0, 0, 0, 0, 0]), None);

        let svg = render_qr_svg(&url).unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("</svg>"));
        assert!(svg.contains("viewBox="));
        let width: u32 = svg
            .split("width=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .and_then(|val| val.parse().ok())
            .expect("svg numeric width");
        let height: u32 = svg
            .split("height=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .and_then(|val| val.parse().ok())
            .expect("svg numeric height");
        assert!(width >= 184, "expected QR SVG width >= 184, got {width}");
        assert!(height >= 184, "expected QR SVG height >= 184, got {height}");
    }

    #[test]
    fn disconnect_antigravity_local_sets_marker_without_touching_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("modularchat.db.vault");
        std::fs::write(&vault, b"VAULT_BYTES").unwrap();

        let profile = dir.path().join("antigravity-profile");
        std::fs::create_dir_all(profile.join("antigravity-acp")).unwrap();
        std::fs::write(profile.join("antigravity-acp").join("acp_token.json"), b"{}").unwrap();

        let logs = LogBuffer::new();
        disconnect_antigravity_local(dir.path(), &logs).unwrap();

        assert!(profile.join("disconnected").is_file());
        assert!(!profile.join("antigravity-acp").join("acp_token.json").exists());
        assert_eq!(std::fs::read(&vault).unwrap(), b"VAULT_BYTES");
    }
}
