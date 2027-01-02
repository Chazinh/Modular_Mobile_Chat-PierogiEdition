<p align="center">
  <img width="160" alt="ModularChat Plum Pierogi Dark Icon" src="docs/assets/icon-pierogi-dark.png" />
  &nbsp;&nbsp;&nbsp;&nbsp;
  <img width="160" alt="ModularChat Plum Pierogi Light Icon" src="docs/assets/icon-pierogi-light.png" />
</p>

<h1 align="center">ModularChat 5.1 — Pierogi Edition</h1>

<p align="center">
  <strong>Self-hosted character chat with encrypted local memory, Smoked Plum acrylic UI for mobile and desktop, a native Rust PC Server Manager, and one-tap QR Wi-Fi pairing.</strong>
</p>

<p align="center">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20Android%20%7C%20Web-7c2257?style=flat-square" />
  <img alt="Backend" src="https://img.shields.io/badge/backend-Rust%20%2B%20Axum%20%2B%20SQLite-4e1438?style=flat-square" />
  <img alt="PC Manager" src="https://img.shields.io/badge/PC%20Manager-Native%20Rust%20(No%20Electron)-9c2d6e?style=flat-square" />
  <img alt="Vault" src="https://img.shields.io/badge/vault-AES--256--GCM%20%2B%20DPAPI-38122b?style=flat-square" />
  <img alt="Locales" src="https://img.shields.io/badge/locales-EN%20%7C%20PT--BR%20%7C%20ZH--TW-662049?style=flat-square" />
</p>

<p align="center">
  <img width="100%" alt="ModularChat 5.1.2 Hero Showcase" src="docs/assets/showcase-v5.png" />
</p>

> Your **PC runs the server** and keeps every conversation and memory encrypted at rest; your **Android app or desktop browser** connects over LAN (or private HTTPS) to read, write, branch, and curate stories. Long-term memory runs **locally** through GGUF models (or an optional API), while replies work with **any model exposed via OpenAI-compatible APIs, proxies, or routers** (e.g., 9Router, OpenRouter, Ollama, LM Studio, vLLM), **CLI-backed providers** (such as Antigravity CLI), or **local / remote GPU endpoints** (including `llama.cpp` and Google Colab gateways).

Release history lives in [CHANGELOG.md](CHANGELOG.md) and the full v5.1.2 release notes live in [RELEASENOTES.md](RELEASENOTES.md).

---

## What's New in 5.1

- **Modular Scene Image Generation (`1366x768`, `{IMG}` Trigger & Gallery Save)**: Tap the scene-image icon in any assistant message footer — or include `{IMG}` in your prompt — to generate a `1366x768` (`16:9`) illustration stored inside the app's data folder and indexed per message (hidden until tapped). Defaults to **Antigravity CLI (Nano Banana 3)** and can be switched in the PC Server Manager to any **OpenAI-compatible `/v1/images/generations`** or **Custom HTTP** backend, with one-tap **Save to Gallery** on Android (`Pictures/ModularChat/`) and Web.
- **PC Manager CLI Model Discovery & Gemini Neon `medium`**: Detect every model available in `agy models` directly inside **Models & Providers**, configure supported effort levels and deep-thinking toggles, add/remove models with one click, and sync presets automatically before compiling. **Gemini Neon** now supports both `low` and `medium` efforts out of the box.
- **Interactive Avatar Crop, Full-Screen Notepad & Polished Mobile/Desktop UX**: Drag/pinch/wheel avatar cropping across Chat, Persona, and Cast pickers; full-screen centered notepad editor when tapping text areas in **Personalization** and **Persona**; compact **Active Host** card with single-button conflict resolution; cleaner **Model & effort** and **History** screens; zero-blank **Style & limits (global)** summary; overflow-proof resizable desktop sidebar (`>= 264 px`); and instant first-tap GPU-accelerated mobile keyboard expansion.

- **Sync 5.0 Stability & Auth Cache**: Active PC writes reuse the validated session without stalling behind health probes or full-vault syncs (`3500 ms` active timeout, 3-miss hysteresis, `25 s` heartbeat). Idle PC links skip 60 s full syncs via `syncDirty` tracking (5-minute safety ceiling). A 300 s in-memory auth cache eliminates SQLite contention while staying immediately revocable via a monotonic `revocation_epoch`, and read-only `SyncStatus` polls no longer trigger full-vault fsyncs.
- **Plum Wine Smoked Acrylic Redesign**: Unified plum-obsidian gradient across every screen, smoked-plum acrylic cards and floating islands with subtle plum-pearl iridescent rims, balanced editorial assistant cards with version footer dividers, Plum Wine user bubbles, a compact composer, and a 5-group staircase side drawer that suspends blur while sliding for 90/120 Hz smoothness.
- **Responsive Desktop 2-Column Workspace**: Browser viewports `>= 960 px` automatically switch to a persistent `316 px` sidebar chat list, docked acrylic header, empty-state hero, and Enter-to-send / Shift+Enter newline composer.
- **Native Rust PC Server Manager & Windows `.exe` Installer**: Lightweight standalone `ModularChat.exe` and `ModularChat-5.1.2-Setup.exe` built with `tao` + `wry` Edge WebView2 (`windows_subsystem = "windows"`, **no Electron**, no stray console windows). Supports **English, Brazilian Portuguese, and Traditional Chinese** with Windows locale auto-detection, **Light & Dark themes** (with matching Windows titlebar), a **Dark / Light Pierogi icon switcher**, an auto-opening **live Terminal (`>_`) console drawer**, and strict personal-data preservation.
- **One-Tap QR Code Wi-Fi Pairing & Protected Local Host**: The PC Server Manager selects your **single primary active LAN IPv4** (filtering out virtual adapters such as WSL, Hyper-V, VirtualBox, VMware, Docker, and Tailscale) and renders a scannable SVG QR code containing the URL, PC hostname, MAC address, and 6-digit pairing code. The built-in `"Android local"` fallback host is hidden from removable lists and protected against deletion on both client and server (`403 PROTECTED_LOCAL_HOST`).
- **Fast, Reliable Trash**: Set-based bulk `DELETE`s with batched FTS5 sweeps replace slow per-message loops while preserving sync tombstones. The new shared `TrashPanel` features clear **Restore** and **Delete permanently** buttons, spinners, busy locks, visible error/status banners, and instant main-list refresh.
- **32k Long-Conversation Memory, Chronological Ordering & Multi-Version Switcher**: Turn-indexed (`[T#]`) stratified timeline selection keeps early anchors, recalled middle episodes, and recent turns in strict chronological order across 150–200+ turn chats, with Map-Reduce episode consolidation (`>= 8` turns), fuzzy superseding preserving kinship/pinned facts, expanded retrieval quota (`8 -> 14`, +6 private), a `32,000`-token default sweet spot (`soft = 27,200`, `target = 23,664`), focused ceiling-hit editorial repair, and an inline `< X/Y >` switcher over unbounded regenerated response versions.
- **Android 16 Live Updates & Bounded Keep-Alive**: Supports Android 16 promoted ongoing notifications (`POST_PROMOTED_NOTIFICATIONS`), a silent `FOREGROUND_SERVICE_IMMEDIATE` channel, bounded `WifiLock` (2 min idle / 30 min generating), adaptive `/api/health` heartbeat (10 min idle cap, zero credentials sent to the service), warm resume without blocking full sync, persistent background SSE, cached Android Keystore keys, and zero-wakeup standby separation while connected to the PC.
- **Updated Plum Pierogi Icons**: New dark and light frosted-acrylic Pierogi icons across Web/PWA, Android adaptive icons (all 5 densities), documentation previews, and multi-resolution Windows ICO (`16–256 px`).

---

## Visual Gallery

### Mobile & Desktop UI

<table>
  <tr>
    <th align="center">Mobile Home (Plum Wine)</th>
    <th align="center">Mobile Chat &amp; Editorial Cards</th>
    <th align="center">5-Group Staircase Drawer</th>
  </tr>
  <tr>
    <td align="center"><img width="240" alt="Mobile Plum Wine chat list" src="docs/assets/mobile-home.png" /></td>
    <td align="center"><img width="240" alt="Mobile Plum Wine chat view" src="docs/assets/mobile-chat.png" /></td>
    <td align="center"><img width="240" alt="Mobile 5-group acrylic staircase drawer" src="docs/assets/mobile-drawer.png" /></td>
  </tr>
</table>

<p align="center">
  <strong>Desktop 2-Column Workspace (&ge; 960 px)</strong><br />
  <img width="92%" alt="ModularChat 5.1.2 Desktop 2-column browser workspace" src="docs/assets/desktop-chat.png" />
</p>

### Live Animations (Bubble Top Bar &amp; Staircase Drawer)

<p align="center">
  <img width="300" alt="ModularChat 5.1.2 animations: iridescent bubble top bar expanding into 4 floating islands and 5-group staircase drawer" src="docs/assets/animations-v5.gif" /><br />
  <sub>Real v5.1 motion driven straight by compositor transforms: pulling down reveals the stealth green-dot pill, tapping swells an iridescent bubble that pops into 4 floating islands, followed by the 5-group smoked-plum staircase drawer opening top-to-bottom and collapsing bottom-to-top.</sub>
</p>

### Native Rust PC Server Manager &amp; Windows Installer

<table>
  <tr>
    <th align="center">Server Control &amp; QR Pairing</th>
    <th align="center">Models &amp; Providers Config</th>
  </tr>
  <tr>
    <td align="center"><img width="440" alt="ModularChat 5.1.2 PC Server Manager overview and QR pairing" src="docs/assets/pc-manager-server.png" /></td>
    <td align="center"><img width="440" alt="ModularChat 5.1.2 PC Server Manager models, CLI discovery, and scene image generator" src="docs/assets/pc-manager-models.png" /></td>
  </tr>
  <tr>
    <th align="center">Top-Left Live Terminal Console</th>
    <th align="center">Windows `.exe` Installer</th>
  </tr>
  <tr>
    <td align="center"><img width="440" alt="ModularChat 5.1.2 PC Server Manager with top-left terminal drawer open" src="docs/assets/pc-manager-terminal.png" /></td>
    <td align="center"><img width="440" alt="ModularChat 5.1.2 native Rust Windows installer" src="docs/assets/pc-installer.png" /></td>
  </tr>
</table>

---

## Step-by-Step Installation &amp; Setup

### 1. Windows PC (Recommended — Installer `.exe`)

1. Download **`ModularChat-5.1.2-Setup.exe`** from the GitHub Release page (or grab standalone **`ModularChat.exe`** if you manage binaries manually).
2. Run **`ModularChat-5.1.2-Setup.exe`**:
   - The installer auto-detects your Windows language (**English**, **Português (Brasil)**, or **繁體中文**).
   - Choose your **Installation Directory** (default: `%LOCALAPPDATA%\ModularChat`) and your **Data Directory** (default: `%LOCALAPPDATA%\ModularChat\data` or `$env:MODULARCHAT_DATA`).
   - Temporary payload extraction happens strictly inside `%TEMP%\ModularChat-Setup-<pid>-<rand>\` and is automatically deleted on exit or error.
   - **Personal data safety**: Existing encrypted vaults (`*.vault`), key files (`*.key`), `providers.json`, `remote-llm.json`, `.env`, `core-prompt.txt`, and `backups/` are **never overwritten or deleted** during install, upgrade, or uninstall.
3. Launch **ModularChat 5.1.2** from the Start Menu or Desktop shortcut.
4. Click **Start Server** in the PC Server Manager:
   - Your **PC URL** (`http://127.0.0.1:3000`), single primary **Mobile LAN URL**, **PC Name**, **MAC Address**, **6-digit pairing code**, and scannable **QR code** appear immediately.
   - Secondary/virtual network adapters stay tucked under **Secondary adapters** so there is zero guesswork when connecting your phone.
   - Click the top-left **Terminal (`>_`)** button anytime to inspect live server, build, or connection logs without external command-prompt windows.
   - Click **Open Chat UI** to open the 2-column Desktop workspace right in your PC browser.

### 2. Configuring Models &amp; Providers (PC Server Manager)

Open the **Models &amp; Providers** tab inside `ModularChat.exe`:

1. **LAN / OpenAI-Compatible Router (9Router / OpenRouter / Ollama / vLLM)**:
   - Enter a **Provider ID** (e.g., `9router` or `openrouter`), **Base URL (`/v1`)**, and optional **API Key** (stored masked; never sent to mobile devices).
   - Leave the model list empty to auto-discover from `/v1/models`, or specify comma-separated IDs.
   - Optionally enable **Auto-start 9Router with server** in **Server Settings**.
   - Click **Test Connection &amp; Fetch Models**, then **Save to providers.json** (atomic write preserving all other providers, aliases, and fallbacks).
2. **CLI-Backed Providers (e.g., Antigravity CLI)**:
   - Enable the Antigravity CLI backend (`agy.exe`) to use any model available on your CLI account — ModularChat uses its own isolated profile so your main PC session stays untouched.
   - Open **Accounts &amp; Pairing** (or the Antigravity card) to **Connect / Switch Account** or **Disconnect (ModularChat only)**.
3. **Remote / Self-Hosted GPU Endpoints (e.g., Google Colab / `remote-llm.json`)**:
   - Enter any remote OpenAI-compatible gateway URL (`/v1`), optional API key, and model ID (such as `colab:gemma-4-31b` or any custom remote model), then click **Test Connection (`/health`)** and **Save remote-llm.json**.
   - Use **Check Colab Status**, **Stop Colab GPU**, or **Switch Colab Account** directly from the manager.
4. **Local Memory Models (`llama.cpp`, optional &amp; recommended)**:
   - Download pinned GGUF models with SHA-256 verification:
     ```powershell
     python scripts/download-memory-models.py --preset deepseek-v4-4b-q6 --install-pc
     ```
   - Point `MC_LOCAL_HOME`, `LLAMA_SERVER`, `LOCAL_CHAT_MODEL`, `LOCAL_EMBED_MODEL`, and idle unload timeout (`LOCAL_IDLE_MS`, default `900000` ms) in the PC Server Manager (stale paths automatically fall back to detected installed files).
5. **Token &amp; Context Limits** (**Server Settings** tab):
   - Adjust **Default Context Hard Limit** (default `32,000` tokens), **Max Parallel Generations** (default `4`), **Max Concurrent Upstream Requests** (`0` = unlimited, `1–32` per normalized base URL), listening port (`3000`), and bind address (`0.0.0.0` for LAN + PC, or `127.0.0.1` for PC only).
   - Settings persist atomically to `launcher-config.json`. Restart the server to apply updated environment variables.

> **Tip**: The **Overview &amp; Server** tab includes a collapsible **Server Runtime** summary (collapsed by default; expand it and click any executable/folder path to open it directly in Windows Explorer) plus a silent **Compile / Update App** button with a selectable **Build Output Folder** (`buildOutputDir`) for copying fresh builds without touching personal data.

### 3. Android App &amp; One-Tap Wi-Fi QR Pairing

1. Install the signed **`ModularChat-5.1.2-android.apk`** on your Android phone (upgrading over an older build? Use `adb install -r ModularChat-5.1.2-android.apk` — **never uninstall** if you want to keep existing encrypted local data).
2. On the PC, start the server in **ModularChat 5.1.2 Server Manager** so the **QR Code** is visible.
3. On Android, open **ModularChat** and tap **Scan QR Code** (on the setup screen or under **Settings → Hosting &amp; Pairing**):
   - Point your rear camera at the QR code (you can also scan a saved screenshot or paste the URL/JSON payload).
   - The QR payload encodes:
     ```text
     http://<primary-lan-ip>:<PORT>/?pair=<6-digit-code>&name=<url-encoded-pc-hostname>&mac=<url-encoded-mac>
     ```
     (`modularchat://pair?...` deep links and JSON payloads are also accepted; loopback, unencrypted public HTTP, embedded credentials, and non-6-digit codes are rejected.)
4. Review the confirmation card showing **PC name, LAN IP, MAC address, and 6-digit code**, then tap **Accept pairing**.
5. Your phone pairs, syncs securely with the PC, and switches to **Connected to PC** (green dot on Android when paired with the PC).
6. If the PC goes offline or out of reach, Android seamlessly preserves access to your protected embedded local host — which can **never** be accidentally deleted from the Hosting screen.

> **Notice**: On Android 13+, allow the optional one-time **Notifications** prompt so Android 16 **Live Updates** and bounded background keep-alive can finish long responses smoothly while the screen is off.

---

## Building from Source (Developers)

### Requirements

| Component | Requirements |
| --- | --- |
| PC Server &amp; Manager | **Windows 10/11** (DPAPI vault &amp; Job Objects), [Rust](https://rustup.rs) stable (edition 2024), Visual Studio Build Tools (MSVC x64), Node.js `>= 24.21.0`, Edge WebView2 Runtime (preinstalled on Windows 11) |
| Local Memory (optional) | [llama.cpp](https://github.com/ggml-org/llama.cpp) `llama-server.exe` + two GGUF models (chat + `embeddinggemma-300M-Q8_0.gguf`) |
| Android APK (optional) | JDK 21, Android SDK (API 36), NDK `28.2.13676358`, `cargo-ndk` (`arm64-v8a`) |

### Build &amp; Run PC Release Binaries

```powershell
git clone https://github.com/Chazinh/Modular_Mobile_Chat-PierogiEdition.git
cd Modular_Mobile_Chat-PierogiEdition

# Build web client (client/dist), server-rust, ModularChat.exe, and ModularChat-5.1.2-Setup.exe
powershell -ExecutionPolicy Bypass -File scripts/build-windows-release.ps1
```

Outputs land in `dist-windows/`:
- `dist-windows/ModularChat.exe` — Native Rust PC Server Manager
- `dist-windows/ModularChat-5.1.2-Setup.exe` — Self-contained Windows installer bundling the PC Manager, Rust server, and web UI

For headless / script startup (with encrypted pre-start snapshot backup and automatic MSVC toolset fallback):

```powershell
.\start-server.bat               # or start-server.ps1 -Sandbox -NoUpstream
```

### Build Android APK

```powershell
# 1. Cross-compile embedded ARM64 Rust/JNI server library
.\scripts\build-android-autohost.ps1

# 2. Build web bundle & copy into Capacitor Android project
npm.cmd --prefix client run build
cd client
npx.cmd --no-install cap copy android

# 3. Assemble signed release APK (requires client/android/keystore.properties or MC_KEYSTORE_PROPS)
cd android
.\gradlew.bat assembleRelease
```

Keep `client/android/keystore.properties` safe and outside Git — Android refuses in-place upgrades signed with a different key.

### Private HTTPS Hosting (Optional)

ModularChat includes opt-in PowerShell helpers for a native Windows **Caddy** reverse proxy (`scripts/caddy-host.ps1`) and **DuckDNS** dynamic IPv4/IPv6 updater (`scripts/duckdns-host.ps1`). All runtime files under `hosting/caddy/` (tokens, Argon2id browser login credentials, certificates, state) stay strictly Git-ignored. Pair initially on the local LAN before adding an optional internet HTTPS address in Android Hosting settings.

---

## Configuration Reference

### `providers.json` (in `<dataDir>` or `MC_PROVIDERS_FILE`)

```json
{
  "default": "9router",
  "providers": [
    { "id": "9router", "baseUrl": "http://127.0.0.1:20128/v1", "apiKeyEnv": "NINEROUTER_API_KEY" },
    { "id": "openrouter", "baseUrl": "https://openrouter.ai/api/v1", "apiKeyEnv": "OPENROUTER_API_KEY" },
    { "id": "local", "baseUrl": "http://127.0.0.1:8080/v1" }
  ]
}
```

### Built-in Presets (`server-rust/src/presets.json`)

ModularChat works with any OpenAI-compatible, CLI, or local/remote model you configure. The table below lists the quick presets bundled out of the box:

| Preset ID | Display Label | Route / Backend | Efforts | Deep Thinking Toggle | Default Context |
| --- | --- | --- | --- | --- | --- |
| `gemini-helium` | Gemini Helium | `antigravity:gemini-helium` | `low`, `medium`, `high` | Yes | 1M (budgeted to 32k) |
| `gemini-neon` | Gemini Neon | `antigravity:gemini-4-neon` | `low`, `medium` | Yes | 1M (budgeted to 32k) |
| `gemma-4` | Gemma 4 31B (Colab) | `colab:gemma-4-31b` | — | No | 16k |
| `mobile-local` | Nemotron 3.5 Bolt E4B | Embedded Android local | — | No | 4k |
| `mobile-api` | Mobile-configured API | OpenAI-compatible on Android | `low`, `medium`, `high` | Yes | 8k |

### Key Environment Variables

| Variable | Default | Purpose |
| --- | --- | --- |
| `MODULARCHAT_DATA` / `DATA_DIR` | `.\data` | Directory holding `modularchat.db.vault`, `modularchat.db.key`, and configs |
| `MC_DEFAULT_CONTEXT_HARD_LIMIT` | `32000` | Default per-chat context token hard ceiling (`soft = 27,200`, `target = 23,664`) |
| `MC_MAX_GENERATIONS` | `4` | Max concurrent generations (`1–32`) |
| `MC_UPSTREAM_MAX_CONCURRENT` | `1` | Max concurrent outbound requests per normalized base URL (`0` = unlimited) |
| `MC_LOCAL_HOME` | `%USERPROFILE%\ModularChat-local` | Base directory for local `llama-server.exe` and GGUF models |
| `LOCAL_CHAT_MODEL` / `LOCAL_EMBED_MODEL` | Auto-detected | Overrides GGUF paths (falls back to detected files if stale) |
| `LOCAL_IDLE_MS` | `900000` | Idle unload timeout for local llama.cpp servers (15 min) |
| `MC_ANTIGRAVITY_DISABLED` | `0` | Set to `1` to disable Antigravity CLI backend |

---

## Architecture &amp; Project Layout

```text
client/            React 19 + Vite + Tailwind web app, packaged for Android via Capacitor 8
  android/         Native shell: Keystore cache, biometrics, adaptive Pierogi icons, Live Updates & keep-alive
  src/             Plum Wine acrylic UI, Desktop 2-column shell, Sync 5.0 client, QR pairing, Trash, EN/PT-BR i18n
server-rust/       Axum + SQLite backend: HTTP/SSE, presets, providers, 32k context engine, memory jobs, AES-256-GCM vault
  src/store/       Single-owner SQLite thread, schema, migrations, bulk trash, sync tombstones, export
launcher-rust/     Native Rust PC Server Manager (`ModularChat.exe`, `tao` + `wry` WebView2, EN / PT-BR / ZH-TW)
installer-rust/    Native Rust Windows Installer (`ModularChat-5.1.2-Setup.exe`, RAII `%TEMP%` staging)
docs/assets/       v5.1.2 icons, showcase banner, mobile/desktop screenshots, PC Manager screenshots & animations GIF
scripts/           Windows/Android release builders, route validator, model downloader, Caddy/DuckDNS helpers, UI checks
```

---

## Privacy, Encryption &amp; Security Guarantees

- **Encrypted vault at rest**: SQLite databases are encrypted using **AES-256-GCM**; keys are sealed with **Windows DPAPI** on PC and **Android Keystore** on mobile. Plaintext DB data exists only in memory.
- **Safe upgrades &amp; clean uninstalls**: The Windows installer never overwrites or deletes existing encrypted vaults, keys, provider configs, or backups during installation, upgrades, or uninstallation.
- **Paired devices &amp; isolated keys**: Provider API keys stay on the host where they were configured and never leave the PC during pairing. Devices authenticate with revocable bearer tokens; revoking a device invalidates its cached token immediately via `revocation_epoch`.
- **Protected local fallback**: The built-in Android local loopback credential cannot be deleted through the UI or `DELETE /api/devices/:id`.
- **Not end-to-end encrypted with external providers**: Vault/cache encryption protects data at rest and HTTPS protects remote transport, while conversation prompts are processed by the model provider you select.
- **App interface languages vs. response language**: Switching the app UI between **English** and **Portuguese (Brazil)** (or the PC Manager between **EN / PT-BR / ZH-TW**) does not translate saved chats or alter model response-language rules.

---

## Running Tests

```powershell
# Node.js integration & regression suite
node --test tests/*.test.js

# Rust server unit & integration tests
cargo test --manifest-path server-rust/Cargo.toml

# Native Rust PC Server Manager & Windows Installer
cargo test --manifest-path launcher-rust/Cargo.toml
cargo test --manifest-path installer-rust/Cargo.toml

# Android unit tests
cd client\android && .\gradlew.bat :app:testDebugUnitTest
```

---

> **Note**: This project is developed with the assistance of Artificial Intelligence (Gemini).
