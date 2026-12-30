# ModularChat 5.0.3 — Pierogi Edition

ModularChat 5.0.3 (Pierogi Edition) is a focused stability release hardening PC-to-mobile connectivity, eliminating false offline modals and reconnect thrashing, enabling TCP keepalive and host-identity caching on the Rust server, and extending timeouts for large (~395 MB) encrypted vaults.

#### Fixes & Improvements

- **Client Connection Resilience & Retry Discipline**
  - Removed the eager `setConnectionLossOpen(true)` call from `App.jsx` `refresh()` catch blocks so the reconnection modal opens strictly on confirmed `mc:pc-connection-lost` events.
  - Preserved the loaded chat list on the first transient `!e.status` PC error with a single `2500 ms` soft retry, and restored `'offline' -> 'online'` state via `confirmPcAlive()` on live SSE events (including `hello`).
  - Raised `PC_ACTIVE_TIMEOUT_MS` from `3500` to `5000 ms`, added `PC_MISS_COOLDOWN_MS = 2500` miss-counting hysteresis, clamped `softInvalidate()` to `lastProbeAt + 1500 ms` after recent probes, and coalesced `useResume` (`visibilitychange`, `mc:resume`, `online`) within `400 ms`.
  - Raised `request()` and `stream()` handshake timeouts from `15000` to `25000 ms` with fresh per-attempt signals, added up to 2 idempotent `GET` retries with cancellable `[350, 1000]` ms backoff (retrying DOMException `TimeoutError` `code === 23` cleanly while respecting caller aborts and never retrying non-GET/fixed-origin/embedded/`ApiError`/control-code errors), released leases before backoff, and delayed `failed(target)` until retries fail.
  - Extended `mobile-sync.js` timeouts from `15000` to `45000 ms` for large vaults and added a `1500 ms` silent reload grace in `ChatView.jsx` before flagging transient PC chat load errors offline.

- **Rust Server TCP Keepalive, Identity Caching & Large-Vault Startup**
  - Added `socket2` (`0.6.5`) and wrapped the bound `TcpListener` with `api::keepalive_listener` (`axum::serve::ListenerExt::tap_io`) to enable `TCP_NODELAY` and TCP keepalive (`20 s` idle, `10 s` interval) on accepted connections.
  - Cached PC host identity (`COMPUTERNAME` / UDP route / `GetAdaptersInfo`) with a `30 s` TTL to avoid repeated OS adapter probes per `/api/health` heartbeat, and tightened `/api/events` SSE keepalive from `20 s` to `15 s`.
  - Increased `Store::open_for_config` queue timeout from `30 s` to `45 s` for large-vault startup/open resilience, and aggregated duplicate-row unifications in `store/sync.rs` into one summary warning per table.

- **PC Server Manager, Installer & Android Version Bump**
  - Updated all PC Server Manager, Windows Installer, shortcut, and Android metadata (`versionCode=126`, `versionName="5.0.3"`) with freshly built `client/dist/` (`index-VVwIBSg3.js`), PC Rust server (`modularchat-server.exe`), and ARM64 JNI server library (`libmodularchat_server.so`).

#### Verification Summary

- Client Node.js tests: **120/121** on initial run (only failure was a hardcoded `'5.0.2'` version assertion in `tests/regression-v502-client-ux.test.js`); after updating `tests/regression-v502-client-ux.test.js` and `tests/lifecycle.test.js`, targeted re-run with `tests/regression-v503-connection-stability.test.js` passed **13/13** (0 failed).
- Rust server (`server-rust`): **212 passed, 0 failed, 3 ignored** (`--lib`: 114, `persistence`: 11, `sync_contracts`: 38, `contracts`: 49).
- PC Server Manager (`launcher-rust`): **22/22 passed**.
- Windows Installer (`installer-rust`): **5/5 passed**; silent `%TEMP%` sandbox install passed (`0` personal files bundled, `0` temp leftovers, seeded vault intact byte-for-byte, `index-VVwIBSg3.js` confirmed).
- Android APK (`arm64-v8a`, `versionCode=126`, signed): fresh ARM64 `libmodularchat_server.so` (16 KiB LOAD alignment, C ABI/JNI exports verified), `20/20` `client/dist/` ZIP entries matched by SHA-256 (`0` stale `index-BGeT1p63.js`), signing certificate matched `5.0.2`. (No ADB device was attached during build.)

#### Artifacts

- Windows Installer: `ModularChat-5.0.3-Setup.exe` (`SHA256: B0B8F6510D1906A5D0C43DC46E5E3C9DF661115A4DE6E868D538C52EABB556F1`, 11.28 MB)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: B2CA5D7F5D4309BE3B4B356398CE36D9157036940977CA579C41DC02F3E6AA95`, 4.94 MB)
- Android APK (`arm64-v8a`, `versionCode=126`, signed): `ModularChat-5.0.3-android.apk` (`SHA256: EEB7C772BE549120E3467C0E77A0F7B47CFF3E08EE5A986619591D4253B8933F`, 14.34 MB)
