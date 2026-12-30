# ModularChat 5.0.5 — Pierogi Edition

ModularChat 5.0.5 (Pierogi Edition) dramatically lowers Android foreground and background battery consumption—targeting real-device telemetry bottlenecks across large-vault mirror sync, screen-off local-host CPU, 120 Hz WebView GPU compositing, and Wi-Fi radio wakeups—and refreshes the web client's browser favicon to the new Plum Pierogi icon.

#### Fixes & Improvements

- **Large-Vault Mirror Sync Throttle & Screen-Off Local-Host Standby (`client/src/server-connection.js`, `client/android/.../LocalHostService.java`)**
  - Stretched the active PC-to-phone mirror sync interval from `60 s` to `10 min` (`PC_SYNC_INTERVAL_MS = 600000`) and the idle cap from `5 min` to `30 min` (`PC_IDLE_SYNC_INTERVAL_MS = 1800000`), cutting repeated full-snapshot Wi-Fi transfers and ~400 MB encrypted vault re-writes on Android by 10× during active PC chats while keeping instant sync on host transitions.
  - Added authenticated `requestLocalStandby()` (`POST http://127.0.0.1:3011/api/local/standby`) inside `LocalHostService` when the idle background keep-alive window expires (when not generating), stopping embedded `libllama_server.so` and parking background jobs so they cannot burn CPU while the screen is off.

- **120 Hz Mobile GPU & WebView Efficiency (`client/src/glass.css`, `client/src/drawer.css`, `client/src/index.css`, `client/index.html`)**
  - Eliminated 3× stacked full-screen gradient overdraw by painting a solid base on `html` and `<body>` (removed `bg-bgDark` from `<body>`) and simplifying `--mc-bg-grad` from 4 layers to 3 while preserving the continuous plum ambient backdrop across every active screen.
  - Switched `.mc-assistant-card` and `.mc-user-bubble` to opaque pre-composited smoked-plum colors matching their prior look so Chromium/Skia enables opaque occlusion culling while scrolling at 120 Hz.
  - Reduced floating-island, sheet, and desktop-header `backdrop-filter` blur radius to `12px` (~64% fewer GPU blur samples than `20px`), removed redundant blur from the 5 stacked `.mc-drawer-group` cards over the dark drawer scrim, and disabled visibility, blur, and permanent `will-change` layers on inactive top-bar overlays at rest.

- **Wi-Fi Radio, Keepalive & Storage I/O Discipline (`client/src/hosting-pairing.js`, `client/src/App.jsx`, `client/src/server-connection.js`, `client/src/api.js`, `client/android/.../LocalHostService.java`, `server-rust/src/api.rs`)**
  - Skipped redundant synchronous `localStorage.setItem` writes in `savePcHostMeta` / `mergePcHealthMeta` when PC host metadata has not changed across periodic health checks.
  - Added a `90 s` background grace timer (`BG_SSE_GRACE_MS`) on Android so `/api/events` SSE stays warm for quick app switches and closes cleanly during longer background periods instead of keeping the Wi-Fi radio awake indefinitely.
  - Skipped redundant foreground `25 s` `/api/health` polls when recent PC API traffic or SSE events already confirmed reachability via `confirmPcAlive()`.
  - Tuned background `LocalHostService` intervals (`WIFI_LOCK_IDLE_GRACE_MS = 45 s`, `IDLE_KEEPALIVE_MAX_MS = 5 min`, `HEARTBEAT_HOT = 30 s`, `HEARTBEAT_WARM = 60 s`, `PC_ALIVE_FRESHNESS = 75 s`) and spaced Rust server idle keepalives (`TCP_KEEPALIVE_TIME = 45 s`, `TCP_KEEPALIVE_INTERVAL = 15 s`, `/api/events` SSE keepalive `45 s`).

- **Web Plum Pierogi Favicon & PWA Manifest (`client/public/favicon.ico`, `client/index.html`, `client/public/manifest.json`, `client/src/app-icon.js`, `client/src/App.jsx`)**
  - Added the multi-resolution Plum Pierogi `favicon.ico` and cache-busted (`?v=5.0.5`) borderless `pierogi-dark-tile-192.png` icon links across `index.html`, `manifest.json`, `app-icon.js`, and the desktop workspace empty state, plus fixed UTF-8 text and `#100b10` theme colors in `manifest.json`.

#### Verification Summary

- Node.js regression & unit suites (`tests/regression-v505-battery-and-web-favicon.test.js`, `tests/app-icon.test.js`, `tests/regression-background-keepalive.test.js`, `tests/regression-v5-*.test.js`, `tests/server-connection.test.js`, `tests/connection-api.test.js`, etc.): **97/97 passed**.
- Android JVM unit tests (`LocalHostServiceTest`, `:app:testReleaseUnitTest`): **100% passed**.
- Rust tests: `server-rust` `api::tests` **10/10 passed**, `launcher-rust` **22/22 passed**, `installer-rust` **5/5 passed**.
- Silent `%TEMP%` sandbox install: passed (`28` files, `0` personal files bundled, `0` temp leftovers, seeded vault intact byte-for-byte, `favicon.ico` and `index-Dnl33Y46.js` verified).
- Android APK (`arm64-v8a`, `versionCode=128`, signed): installed in-place via `adb install -r` on `RXCY503028R` (`SM_A566E`), cold launch `489 ms`, `0` crashes in `logcat`.
- Local PC upgrade (`C:\Users\Administrator\AppData\Local\ModularChat`): `install-manifest.json` `"version": "5.0.5"`, `D:\ModularChat\data` verified untouched (`2589` files, `21177482606` bytes).

#### Artifacts

- Windows Installer: `ModularChat-5.0.5-Setup.exe` (`SHA256: 9D58EBE60ABEB8498C92DF3A65FCE2A8CFA5349178D1BCE88E99C7DFB3C6238E`, 11.44 MB, `11993088` bytes)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: 2802C1778A02C7FC848496600BF5A3CA370B370496B3D4C0E47C27DFEF9756BA`, 4.94 MB, `5179904` bytes)
- Android APK (`arm64-v8a`, `versionCode=128`, signed): `ModularChat-5.0.5-android.apk` (`SHA256: CFD7757FDD1E3196AEE5AEE8F1CA76B6E3B704B1BC434674AA69B041229DD48C`, 14.49 MB, `15196255` bytes)
