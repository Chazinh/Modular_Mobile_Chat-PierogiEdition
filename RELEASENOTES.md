# ModularChat 5.0.4 — Pierogi Edition

ModularChat 5.0.4 (Pierogi Edition) permanently fixes the Windows stale-PID vault lock bug that could block server startup with `409` after a PC reboot or hard process stop when Windows recycled the dead server's PID to another process (such as `Explorer.EXE`).

#### Fixes & Improvements

- **Windows Kernel-Enforced Vault Lock (`server-rust/src/privacy.rs`, `server-rust/Cargo.toml`)**
  - Added the `Win32_Storage_FileSystem` feature to `windows-sys` (no new crates) and unified `Lock` across platforms to keep `file: fs::File` open without unlinking on drop (truncates to `0` bytes + `sync_all()` while locked, eliminating unlink races).
  - Acquires a non-blocking Win32 `LockFile` sentinel-byte lock at `0x7FFF_FFFF_FFFF_FFFE` (`ERROR_LOCK_VIOLATION` returns `409`). Windows automatically releases the lock on exit, crash, `TerminateProcess`, Job Object termination, or reboot, while keeping PID bytes (`0..128`) readable while a live instance holds the vault.

- **Recycled-PID Protection for Legacy Lock Files (`server-rust/src/privacy.rs`)**
  - Opens pre-existing lock files without truncating; invalid or self-PID entries are preserved verbatim with `409`.
  - Checks legacy unlocked PIDs with `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` (returning `false` for dead and `ERROR_ACCESS_DENIED` SYSTEM PIDs), `GetExitCodeProcess == STILL_ACTIVE`, `GetProcessTimes` (`creation_time <= lock_mtime + 2s`), and `QueryFullProcessImageNameW` (matching only `modularchat*`, `mc-contract*`, or the current executable stem). Recycled non-ModularChat PIDs recover cleanly on startup.
  - Added 3 `#[cfg(windows)]` anti-regression tests: `windows_lock_owner_image_matches_only_modularchat_or_current_exe`, `windows_lock_process_started_after_lock_respects_tolerance`, and `stale_lock_with_recycled_non_modularchat_pid_recovers_cleanly`.

- **Version Bump & Packaging**
  - Bumped PC Server Manager, Windows Installer, Desktop/Start Menu shortcuts, and Android metadata (`versionCode=127`, `versionName="5.0.4"`).
  - Web client (`client/dist/` `index-VVwIBSg3.js`) and ARM64 JNI libraries (`libmodularchat_server.so`, `libllama_server.so`) are unchanged from `5.0.3` with verified SHA-256 parity.

#### Verification Summary

- Rust server (`server-rust`): **215 passed, 0 failed, 3 ignored** (`--lib`: 117, `contracts`: 49, `persistence`: 11, `sync_contracts`: 38).
- PC Server Manager (`launcher-rust`): **22/22 passed**.
- Windows Installer (`installer-rust`): **5/5 passed**; silent `%TEMP%` sandbox install passed (`25` files, `0` personal files bundled, `0` temp leftovers, seeded vault intact byte-for-byte, `index-VVwIBSg3.js` and `modularchat-server.exe` SHA-256 verified).
- Node.js regression tests (`tests/regression-v502-client-ux.test.js`, `tests/regression-v503-connection-stability.test.js`): **12/12 passed**.
- Android APK (`arm64-v8a`, `versionCode=127`, signed): exact SHA-256 parity across `assets/public` and `jniLibs/arm64-v8a`, installed in-place via `adb install -r` on `RXCY503028R` (`SM_A566E`), cold launch `441 ms`, `0` crashes in `logcat`.
- Local PC upgrade (`C:\Users\Administrator\AppData\Local\ModularChat`): `install-manifest.json` `"version": "5.0.4"`, installed `modularchat-server.exe` SHA-256 matches `DA83103705E970A01803E6498196CB33CA2A64F78FACFE2BB5975722F17FA321`, `D:\ModularChat\data` untouched (`2515` files, `20342320054` bytes).

#### Artifacts

- Windows Installer: `ModularChat-5.0.4-Setup.exe` (`SHA256: F579B493C8F14A68A4DC3E572752BCED87B3A895A5C2C19EB5BE61C29B8BC9F5`, 11.29 MB, `11833856` bytes)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: C9348207DCDA35F722B89A517C7DD7CE6BD653C7E28733FB707E4D163694FC83`, 4.94 MB, `5179904` bytes)
- Android APK (`arm64-v8a`, `versionCode=127`, signed): `ModularChat-5.0.4-android.apk` (`SHA256: EB5CDFB9B40485A57DE84B380A4B95C1287D9804AF42A3F5602F65E88DCB8654`, 14.34 MB, `15035860` bytes)
