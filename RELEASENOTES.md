# ModularChat 5.0.6 — Pierogi Edition

ModularChat 5.0.6 (Pierogi Edition) fixes chronological event ordering in long-conversation memory past 100+ turns, adds an inline multi-version switcher over unbounded regenerated responses, brings Light Mode, a Dark/Light Pierogi icon selector, and auto-opening live terminal logs to the Windows PC Server Manager, and polishes the mobile QR scanner, pairing modal, persona editor, and offline side drawer.

#### Fixes & Improvements

- **Long-Conversation Memory Chronological Ordering (`server-rust/src/{context.rs,jobs.rs}`, `server-rust/src/store/{context.rs,jobs.rs,memory.rs}`)**
  - Stamped sequential turn markers (`[T#]` / `[T#–T#]`) onto consolidated episodes, recalled long-term facts, and recent conversation turns without injecting wall-clock timestamps (preventing anachronisms when characters discuss past events).
  - Sorted recalled long-term facts by source turn (`sourceSeq`) inside the prompt, enforced chronological order during episode consolidation and stratified timeline selection, and reinforced turn-order instructions in extraction prompts to stop middle-of-conversation event swapping.

- **Unbounded Multi-Version Regeneration & Inline Version Switcher (`server-rust/src/store/{repo.rs,turns.rs}`, `client/src/ui-helpers.js`, `client/src/components/ChatView.jsx`, `client/src/locales/en.json`)**
  - Added 1-based chronological `versionIndex` alongside `versionCount` on assistant messages and filtered in-flight `generating` rows out of `vcount`/`vindex` and `GET /versions` so version counts stay exact during live regeneration (unbounded multi-version history — 10, 12, 20+ alternatives preserved intact across HTTP and encrypted PC ↔ Mobile sync).
  - Added a compact inline `< X/Y >` switcher right in the assistant card footer using `pickAdjacentVersion` (wrapping cleanly across all saved versions), with the center pill opening `VersionsSheet` titled with the exact version count and highlighting the active version, plus in-flight/offline disabled guards on version and branch controls.

- **PC Server Manager Light Mode, Icon Switcher & Auto-Open Live Terminal (`launcher-rust/`)**
  - Added a Light / Dark UI theme toggle (`[data-theme="light"]`) with synchronized Windows DWM titlebar styling (`DwmSetWindowAttribute`) and persisted preference in `launcher-config.json`.
  - Added a Dark / Light Pierogi app icon selector updating both the live window/taskbar icon and header branding at runtime.
  - Restored automatic opening of the bottom live Terminal (`>_`) console drawer whenever starting or restarting the server.

- **Mobile QR Scanner, Pairing Modal, Persona Editor & Side Drawer Polish (`client/src/components/{QrScannerModal,QrPairingConfirmModal,ServerSetup,PersonaManager,HomeDrawer,SettingsDrawer,ChatList,ChatView}.jsx`, `client/src/{index.css,drawer.css}`)**
  - Suppressed Android WebView's stretched gray play-button placeholder before camera frames arrive in `QrScannerModal` (transparent 1×1 poster, `controls={false}`, `disablePictureInPicture`, fade-in on `onLoadedData`/`onPlaying`, and WebKit media-controls CSS suppression).
  - Portaled `QrPairingConfirmModal` to `document.body` (`z-[95]`) so opening pairing confirmation from the side drawer never leaves a black backdrop behind the drawer.
  - Enlarged the persona description editor (`rows={10}`, `h-[44dvh] min-h-[220px] max-h-[56dvh]`) while keeping auto sheet height and Android keyboard anti-flicker protection.
  - Removed the duplicate offline AutoHost / "Connect to PC" status card from the bottom of the mobile side drawers (`HomeDrawer.jsx`, `SettingsDrawer.jsx`) so it appears only on the main screens.

- **Fresh ARM64 AutoHost Runtime (`client/android/app/src/main/jniLibs/arm64-v8a/libmodularchat_server.so`)**
  - Recompiled embedded ARM64 `libmodularchat_server.so` with NDK `28.2.13676358` (ABI v1 exports and ELF LOAD alignment `>= 16 KiB` verified) so Android AutoHost includes the chronological memory and `versionIndex` backend updates.

#### Verification Summary

- Node.js regression & unit suites (`tests/*.test.js` + `tests/regression-v506-ui-and-camera.test.js` + `tests/rust-privacy.mjs`): **448/448** unit/regression tests passed, **51/51** targeted client/UI tests re-verified after the drawer deduplication fix, and **2/2** Rust vault privacy integration tests passed.
- Rust test suites: `server-rust` **235/235 passed** (`118` lib + `49` contracts + `18` legacy_ports + `5` chronological middle-memory + `4` 12-version regeneration/branch/sync + `3` trash + `38` sync_contracts), `launcher-rust` **23/23 passed**, `installer-rust` **5/5 passed** (**263/263 passed**, 0 failed).
- Android JVM unit tests (`:app:testReleaseUnitTest`) & signing (`apksigner` v2): **100% passed**.
- Silent `%TEMP%` sandbox install & `ModularChat.exe --smoke-test`: passed (`28` files including `index-DcyvpNK-.js` and `favicon.ico`, `0` personal files bundled, `0` temp leftovers, seeded vault intact byte-for-byte, `exit=0`).
- Android APK (`arm64-v8a`, `versionCode=129`, signed): installed in-place via `adb install -r` on `RXCY503028R` (`SM_A566E`), cold launch `492 ms`, `0` crashes in `logcat`.
- Local PC upgrade (`C:\Users\Administrator\AppData\Local\ModularChat`): `install-manifest.json` `"version": "5.0.6"`, `D:\ModularChat\data` verified untouched (`2690` files, `21628193764` bytes).

#### Artifacts

- Windows Installer: `ModularChat-5.0.6-Setup.exe` (`SHA256: 2410D904A910F568051071DE8E8AC5777705AF7877DF0C58B1A1DE08CDBA303E`, 11.47 MB, `12029952` bytes)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: A6616E719110D203072CF6EE767566A807C203D7E661F9E24C0656940CE6EAFF`, 5.00 MB, `5239296` bytes)
- Android APK (`arm64-v8a`, `versionCode=129`, signed): `ModularChat-5.0.6-android.apk` (`SHA256: 1AC9840896A15E67497072F914AC1A6E87015FEB8AD882CD1FEE668B30632EC7`, 14.50 MB, `15209319` bytes)
