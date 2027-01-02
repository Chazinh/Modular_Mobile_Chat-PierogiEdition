# ModularChat 5.1.3 — Pierogi Edition

ModularChat 5.1.3 (Pierogi Edition) fixes the full-screen notepad cursor-jump bug in Personalization & Persona, enforces single-instance window restore in the PC Server Manager with crisp 7-resolution Dark/Light Pierogi icons synchronized across Desktop, Start Menu, Taskbar, and Web UI, adds a live Core Prompt editor to PC Server Settings, fixes mobile modal/keyboard layering, and refines narrative rules for natural `*asterisk*` character reactions without repetitive `"tom ..."` tags.

#### Fixes & Improvements

- **Full-Screen Notepad Caret & Scroll Stability (`client/src/components/FullscreenNotepadModal.jsx`)**
  - Fixed editing on upper lines in **Personalization** and **Persona** snapping the caret and scrolling to the bottom on every keystroke (caused by an inline `onDone` callback inside `useEffect(..., [open, onDone])` re-running `setSelectionRange(len, len)` on every controlled update).
- **PC Server Manager: Single-Instance Restore, Live Core Prompt Editor & Crisp Multi-Resolution Pierogi Icons (`launcher-rust/src/{main.rs,api.rs,i18n.rs,ui/index.html}`, `server-rust/src/api.rs`, `client/src/{app-icon.js,App.jsx}`, `assets/pierogi-{dark,light,}.ico`)**
  - Enforced single-instance execution in `ModularChat.exe` via local named mutex and process-verified window lookup: relaunching from Desktop/Start Menu restores and focuses the already-open window instead of opening duplicates.
  - Replaced the cropped `192×192` Light shortcut icon with proper 7-resolution (`16..256 px`) Windows ICOs built from the padded `512×512` Dark/Light masters, and applied both `set_window_icon` and `set_taskbar_icon`.
  - Synchronized Dark/Light Pierogi icon switching across Desktop, Start Menu, pinned Taskbar shortcuts (`User Pinned\TaskBar`), `DATA_DIR/app-icon.txt`, dynamic `GET /favicon.ico`, `GET /api/health` (`"appIcon"`), and live Desktop Web UI (`client/src/app-icon.js`).
  - Added a live **Core Prompt (`DATA_DIR/core-prompt.txt`)** editor in **Server Settings** (atomic save + restore default, applied immediately on the next reply without restarting the server) and moved the Dark/Light Pierogi icon toggle to the top-right bar next to the theme switch.
- **Natural `*asterisk*` Character Reactions & Voice Variety (`server-rust/src/{context.rs,style-examples.json,core-prompt.example.txt}`)**
  - Replaced legacy parenthetical tone instructions (`(Tom divertido)`) with explicit rules requiring all reactions, expressions, vocal nuances, and movements in `*asterisks*` — never in `()`, `[]`, or `{}` — and discouraging repetitive `"tom ..."` phrasing in favor of varied natural descriptions (`*voz embargada*`, `*voz animada*`, `*solta um riso curto*`).
- **Mobile UI Layering, Footer Polish & Keyboard Capsule Anchor (`client/src/{components/ConfirmProvider.jsx,components/Sheet.jsx,components/ChatView.jsx,drawer.css,index.css,glass.css}`)**
  - Raised confirmation sheets (`mc-confirm-overlay`, `z-index: 110`) and ChatView toasts (`z-[105]`) above `z-[95]` modals such as `SceneImageModal`.
  - Vertically centered assistant footer actions (`7px`/`7px` padding) with a subtle vertical divider between the scene-image action and Continue/Regenerate.
  - Anchored the collapsed mobile keyboard capsule cleanly at `bottom: 0` without sideways jump on tap.

#### Verification Summary

- JavaScript regression & i18n suites (`regression-chat-open-smoothness`, `regression-v510-ui-crop-composer-images`, `regression-v502-client-ux`, `press-feedback`, `i18n`): **24/24 passed**.
- Rust test suites: `server-rust` **131/131 lib tests passed**, `launcher-rust` **28/28 passed**, `installer-rust` **5/5 passed**.
- Android signed ARM64 APK (`versionCode=134`, `versionName=5.1.3`, NDK `28.2.13676358`, 16 KiB ELF LOAD alignment): built, signature/ELF/DEX/web-asset parity verified, and installed in-place via `adb install -r` on `RXCY503028R` preserving existing data.
- Local PC installation (`%LOCALAPPDATA%\ModularChat`): updated to `5.1.3`, `--smoke-test` verified (`ok: true`), shortcuts refreshed, personal vault untouched.

#### Artifacts

- Windows Installer: `ModularChat-5.1.3-Setup.exe` (`SHA256: 2A155D9A7183DF0467FD5A8B994D4724D737CD6A550B87638BEF264BD4E32999`, 12.43 MB)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: FA43C3D12C97B1758DAC67C8C7CF82BE7F656BCA3A6BA9B5633D1FA98B3D171A`, 5.77 MB)
- Android APK (`arm64-v8a`, `versionCode=134`, signed): `ModularChat-5.1.3-android.apk` (`SHA256: 7C104E1583DF7900DA69A7A24F7B05842F7FED72D81AD99D3FDB7EF24A299168`, 14.72 MB, `15438711` bytes)
