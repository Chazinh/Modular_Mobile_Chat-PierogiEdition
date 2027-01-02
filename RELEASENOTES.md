# ModularChat 5.1.1 — Pierogi Edition

ModularChat 5.1.1 (Pierogi Edition) fixes rapid Android & PC encrypted vault bloat caused by orphaned `sync_checkpoints` and oversized sync replay caches, adds immediate `VACUUM` space reclamation after emptying Trash, identifies the active device and adds one-tap bulk cleanup for stale historical pairings, and introduces automatic rotation for PC pre-start encrypted vault backups.

#### Fixes & Improvements

- **Encrypted Vault & Android Storage De-Bloating (`server-rust/src/store/{sync.rs,maintenance.rs,mod.rs}`)**
  - Fixed `sync_purge` trigger (`DROP TRIGGER IF EXISTS` + recreate) and `purge_conversation_rows_inner` leaving `sync_checkpoints` behind permanently after conversations were permanently deleted from Trash.
  - Tightened sync retention ceilings (`KEEP_CHECKPOINTS_PER_CONV` `32 -> 4` with a `12 MiB` per-peer byte cap, `KEEP_BATCHES_PER_PEER` `16 -> 4` / `KEEP_BATCH_BYTES_PER_PEER` `64 MiB -> 12 MiB`, and `KEEP_ACTIVE_SYNC_PEERS = 2`) and added global cleanup of orphaned conversation checkpoints and inactive historical `peer_id`s on `auto_prune`.
  - Lowered `reclaim_free_space()` (`VACUUM`) thresholds (`4 MiB` / `>= 16.7%` free or `>= 16 MiB` free) and triggered `reclaim_free_space()` immediately after `Request::PurgeTrash` commits so deleting chats and emptying Trash shrinks `modularchat.db.vault` right away.

- **Paired Devices Active Badge & Bulk Cleanup (`server-rust/src/{api.rs,store/mod.rs,store/manual.rs}`, `client/src/{api.js,components/PairedDevices.jsx,locales/en.json}`)**
  - Returned `currentDeviceId` from `GET /api/devices` and added `POST /api/devices/prune` (`Request::RevokeOtherDevices`) to revoke stale historical pairings in one tap while preserving the currently connected device and built-in local Android host entries.
  - Updated `PairedDevices.jsx` to highlight the current device with a **"This device" / "Este aparelho"** badge and show a **"Remove old (N)" / "Remover antigos (N)"** action.

- **PC Pre-Start Backup Rotation (`launcher-rust/src/server_proc.rs`)**
  - Added automatic rotation (`prune_old_start_backups`, keeping the latest `5` `start-*` encrypted snapshots) right after each verified pre-start backup succeeds, preventing multi-gigabyte buildup in `DATA_DIR/backups` while never touching manual backups.

#### Verification Summary

- JavaScript unit & anti-regression suites (including `regression-v511-storage-and-devices.test.js`, `regression-v510-ui-crop-composer-images.test.js`, `mobile-sync.test.js`, `identity-hygiene.test.js`): **106/106 passed**.
- Rust test suites: `server-rust` **166/166 passed** (`128` lib + `38` `sync_contracts`), `launcher-rust` **27/27 passed**, `installer-rust` **5/5 passed**.
- Android JVM unit tests (`:app:testReleaseUnitTest`), ARM64 `libmodularchat_server.so` (NDK `28.2.13676358`, `16 KiB` ELF LOAD alignment), and APK v2 signature verification (`apksigner`): **100% passed**.
- Live PC vault compaction (`D:\ModularChat\data\modularchat.db.vault`): **`518.66 MB -> 101.69 MB`** (`-80.4%`, `integrity_check=ok`), plus **67** old `start-*` backups rotated (`19.28 GB` freed, latest `5` verified snapshots preserved).
- Local PC upgrade (`C:\Users\Administrator\AppData\Local\ModularChat`): `install-manifest.json` `"version": "5.1.1"`, `--smoke-test` `exit=0`, Desktop shortcut `ModularChat 5.1.1.lnk` verified.
- Android APK (`arm64-v8a`, `versionCode=132`, signed): installed via `adb install -r` on `RXCY503028R` (`SM_A566E`), cold launch verified, `0` crashes in `logcat`.

#### Artifacts

- Windows Installer: `ModularChat-5.1.1-Setup.exe` (`SHA256: F517C428A29CFB2C8980ECEC038C6449B64E82608558E5D746D6511131D529CD`, 11.65 MB)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: DB68513229562D8A7010389D26003F92E6288281EC6377C7F296C3F8B7258FB5`, 5.20 MB)
- Android APK (`arm64-v8a`, `versionCode=132`, signed): `ModularChat-5.1.1-android.apk` (`SHA256: A00F18F6D025A996184CE8C7DCFFE67E2A9A1DDE48265F2692C0FC3BE3C12DD9`, 14.57 MB, `15282787` bytes)
