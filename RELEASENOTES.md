### ModularChat 5.0.0: Sync 5.0, Plum Wine & Desktop Redesign, Native Rust PC Manager, QR Pairing, Fast Trash & Android Keep-Alive — 2026-12-29

ModularChat 5.0.0 (Pierogi Edition) is a major release centered on **Sync 5.0** stability, a complete **Plum Wine (Ameixa) smoked acrylic redesign** with a **responsive Desktop 2-column workspace**, a **native lightweight Rust PC Server Manager & Windows `.exe` installer** (zero Electron), **one-tap QR Code Wi-Fi pairing**, a **fast and reliable Trash**, **32k long-conversation memory**, and **Android 16 Live Updates with bounded background keep-alive**.

#### Highlights

- **Sync 5.0 & Auth Stability**
  - Active PC writes reuse the validated session without blocking behind health probes or periodic vault syncs, with `softInvalidate()` preventing false disconnects during in-flight saves or resume jitter (`3500 ms` active timeout, 3-miss hysteresis, `25 s` heartbeat).
  - Idle PC connections skip 60 s full periodic syncs via `syncDirty` tracking (5-minute safety ceiling), sharply reducing unnecessary traffic and battery wakeups.
  - Added a 300 s in-memory auth token cache guarded by a monotonic `revocation_epoch` so SQLite stays unblocked during vault flushes while token revocation remains immediate across every code path.
  - Reclassified `Request::SyncStatus` as derived (no full-vault fsync on read-only status polls) and pre-warmed provider `/models` outside the per-chat lock.

- **Plum Wine Acrylic Redesign, Desktop 2-Column Workspace & Updated Pierogi Icons**
  - Continuous plum-obsidian ambient gradient, smoked-plum acrylic cards and islands with subtle plum-pearl iridescent rims, balanced editorial assistant cards with version dividers, Plum Wine user bubbles, and a 5-group staircase side drawer that suspends blur while sliding for 90/120 Hz smoothness.
  - Responsive Desktop / PC 2-column layout (`>= 960 px`) with a persistent 316 px chat sidebar, docked acrylic header, empty-state hero, and Enter-to-send desktop composer.
  - Updated dark and light frosted-acrylic **Plum Pierogi icons** across Web/PWA, Android adaptive icons (5 densities), docs previews, and multi-resolution Windows ICO (`16–256 px`).
  - Complete English UI localization pass (922 keys in `en.json`, aligning context-budget guidance to `~24k / ~27k / 32k`).

- **Native Rust PC Server Manager & Windows `.exe` Installer**
  - Standalone `ModularChat.exe` (4.92 MB) and `ModularChat-5.0.0-Setup.exe` (11.27 MB) built with native Rust (`tao` + `wry` Edge WebView2) — no Electron and no stray console popups.
  - **3 languages (`en`, `pt-BR`, `zh-TW`)** with automatic Windows locale detection and live titlebar updates.
  - Collapsible **top-left Terminal (`>_`) console drawer** (`290 px`, ANSI-clean output via `NO_COLOR=1` + CSI stripping), **bottom-left sidebar Quick Mobile Pairing card** (always visible across tabs with **single primary active LAN IPv4** filtering `vEthernet`/`WSL`/`Hyper-V`/`VirtualBox`/`VMware`/`Docker`/`Tailscale` adapters, SVG **QR Code**, 6-digit code, PC hostname, and MAC address), **external running server auto-detection** via `/api/health`, **top-right Build & Update + selectable Build Output Folder (`buildOutputDir`)**, **collapsible `Server Runtime` section** (compact by default, clickable paths opening Windows Explorer), Windows Job Object child cleanup, Antigravity CLI account switching, and UTF-8 BOM-safe atomic config saves (`launcher-config.json`, `providers.json`, `remote-llm.json`).
  - Safe `%TEMP%` staging with automatic RAII cleanup — personal vaults, keys, `.env`, `providers.json`, `remote-llm.json`, and backups are never bundled, overwritten, or deleted during install or uninstall.

- **One-Tap QR Code Wi-Fi Pairing & Protected Local Host**
  - The built-in `"Android local"` loopback credential is now hidden from removable lists and protected against deletion on both client and server (`403 PROTECTED_LOCAL_HOST`).
  - PC `/api/health` and `/api/pair` expose `hostName`, primary `lanIp`, and Windows `macAddress` (omitted on Android) for the new Hosting PC card.
  - Added rear-camera QR scanner (`BarcodeDetector`, image upload, and paste fallback), one-tap confirmation modal, strict QR payload validation (`http(s)://<lan-ip>:<port>/?pair=<code>&name=<pc>&mac=<mac>`, `modularchat://pair?...`, or JSON), optional Android `CAMERA` permission, and `modularchat://pair` deep-link handling.

- **Trash ("Lixeira") Fixes & Bulk Purge Speedups**
  - Replaced per-message FTS5/derived loops with set-based bulk `DELETE`s (`purge_conversations_batch` + `FtsPurgeBatch`), also cleaning `memory_knowledge` and evicting `timeline_cache` while preserving `sync_tombstones`.
  - Shared `TrashPanel` UI with full item metadata, clear Plum Wine **Restore** and separated red **Delete permanently** buttons with confirmation, spinners, busy locks, visible error/status banners, IndexedDB cache cleanup, stale-list cancellation after restore, automatic exit from Archived view, and active-chat clearing on desktop sidebar deletion.

- **32k Long-Conversation Memory, Ceiling Repair & Model Catalog**
  - Stratified timeline selection (`32/24/14` caps), `[ARCOS ANTERIORES RELEVANTES]` with 3-turn rolling ACP dedup, expanded retrieved memories (`8 -> 14`, +6 private), scene-prioritized relationships (`16`), Map-Reduce episode consolidation (`>= 8` turns), fuzzy `replaces` superseding (preserving kinship/pinned facts), stratified open threads, scene-entity boost (`0.45`), and short-turn embedding enrichment.
  - Default context sweet spot set to `32,000` tokens (`soft = 27,200`, `target = 23,664`), plus focused ceiling-hit editorial repair (`ceiling_edit_body` / `ceiling_edit_instruction`).
  - Added **Gemini Neon** (`antigravity:gemini-4-neon`, `PRESET_VERSION = 15`), stale local GGUF path auto-fallback with anti-repetition penalties, and fixed the false local-memory warning in `MemoryScreen` (`"managed by PC"`).

- **Android Background Keep-Alive & Android 16 Live Updates**
  - Android 16 Live Updates (`POST_PROMOTED_NOTIFICATIONS`, `setRequestPromotedOngoing`, `setShortCriticalText`), silent `FOREGROUND_SERVICE_IMMEDIATE` notification channel, one-time Android 13+ notification prompt, and `onTimeout` cleanup.
  - Bounded PC keep-alive (`WifiLock` capped at 2 min idle / 30 min generating; adaptive `/api/health` heartbeat with 10 min idle cap and zero credentials sent to the service), warm resume without blocking full sync, persistent background SSE on Android native, cached Android Keystore `SecretKey`, and zero-wakeup standby separation while connected to PC.

#### Verification Summary

- Node.js full suite (`node --test tests/*.test.js`): **421 passed, 0 failed, 3 skipped** (424 total).
- Rust server `--lib`: **111 passed, 0 failed** (3 ignored) + targeted integration suites green (`contracts` 49/49, `sync_contracts` 38/38, `persistence` 11/11, `m2_concurrency_and_safeguards` 22/22, `backend_boundaries` 5/5, `regression_trash_individual_and_bulk` 3/3, `regression_cast_lifecycle_and_role_lock` 4/4, `regression_context_40k_and_ceiling_repair` 2/2).
- PC Server Manager (`launcher-rust`): **21/21 passed** (including external `/api/pair/start` detection, UTF-8 BOM, ANSI stripping, Explorer target resolution, and `buildOutputDir` copy tests).
- Windows Installer (`installer-rust`): **5/5 passed** + `%TEMP%` silent install & personal-data preservation verified.
- Android JUnit (`:app:testDebugUnitTest`): **6/6 passed**.

#### Artifacts

- Windows Installer: `ModularChat-5.0.0-Setup.exe` (`SHA256: A92497BFC8F7AB2513325E98CE291F4A803C3B913C8C7D4CD3C01D6B29064635`, 11.27 MB)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: CD9F17DC7CCA548EC0ED0399AC333EAFE45FAE888E2B656AA3C21D9B49ABF550`, 4.94 MB)
- Android APK (`arm64-v8a`, `versionCode=124`, signed): `ModularChat-5.0.0-android.apk` (`SHA256: 13B8E9C685D62C9FDF6AF96FF42C349D12E0130C4B1C42F826CECBC1DDC50E48`, 14.33 MB)
