# Changelog

Project releases and changes are recorded here. Assessments do not represent
implemented features.

## Unreleased

- **Keep `*asterisk*` Reactions Strictly in Narration & Protect Dialogue Volume (`server-rust/src/{context.rs,style-examples.json}`)**:
  - Moved reaction/voice-nuance examples out of `Name: speech` lines into dedicated `*asterisk*` narration paragraphs, and explicitly instructed models that everything inside `*asterisks*` counts solely toward the narration percentage (`100 - dialogue%`), never toward spoken dialogue (`dialogue%`), preventing models from shrinking spoken lines by stuffing inline `*reactions*` inside dialogue blocks.

## Released

### ModularChat 5.1.3 (Pierogi Edition): Notepad Caret Fix, Single-Instance PC Manager, Live Core Prompt Editor, Multi-Resolution Pierogi ICOs & Natural `*asterisk*` Reactions — 2027-01-02

- **Full-Screen Notepad Caret & Scroll Stability (`client/src/components/FullscreenNotepadModal.jsx`)**:
  - Fixed a bug in **Personalization** and **Persona** full-screen notepad where typing on an upper line snapped the caret and scrolled to the bottom of the text on every keystroke, caused by an inline `onDone` callback inside `useEffect(..., [open, onDone])` re-running `setSelectionRange(len, len)` after each controlled `value` update. Stored `onDone` in a ref (`onDoneRef`) and gated initial focus strictly on `[open]` without resetting selection.
- **Fix Confirmation Sheet Layering Over Modals, Assistant Footer Alignment & Mobile Keyboard Capsule (`client/src/{components/ConfirmProvider.jsx,components/Sheet.jsx,components/ChatView.jsx,drawer.css,index.css,glass.css}`)**:
  - Raised `ConfirmProvider` bottom sheets via `overlayClassName="mc-confirm-overlay"` (`z-index: 110`) so delete/action confirmation dialogs always render interactively above `z-[90]`/`z-[95]` portal modals such as `SceneImageModal`, and elevated `ChatView` toast notices to `z-[105]`.
  - Vertically centered assistant footer actions (`padding-top: 7px` / `padding-bottom: 7px`) and added a subtle vertical hairline divider (`.mc-chat-action-divider`) centered between the scene-image button and Continue / Regenerate actions.
  - Fixed the mobile collapsed keyboard capsule (`.mc-composer-capsule`) floating `44–168 px` above the bottom edge over the last message footer because `.mc-glass-pill:not(.fixed):not(.absolute):not(.sticky)` overrode `position: absolute` with `position: relative`; added `absolute`, centered with `left: 0; right: 0; margin-inline: auto;` (also avoiding horizontal tap-jump on `:active`), and hid the collapsed character counter.
- **PC Server Manager: Core Prompt Editor, Single-Instance Restore & Multi-Resolution Pierogi Icons (`launcher-rust/src/{main.rs,api.rs,i18n.rs,ui/index.html}`, `server-rust/src/api.rs`, `client/src/{app-icon.js,App.jsx}`, `assets/pierogi-{dark,light,}.ico`)**:
  - Added a live **Core Prompt (`DATA_DIR/core-prompt.txt`)** editor card inside **Server Settings** with status badge (`Built-in default` vs. `Custom`), Explorer path link, character counter, **Save Core Prompt** (atomic write applied immediately on the next reply without restarting the server), and **Restore Default** (`POST /api/core-prompt/{save,reset}`).
  - Removed the redundant **Appearance & App Icon** card from **Server Settings** and moved the **Pierogi Dark / Light** desktop icon toggle to the top-right header right beside the theme toggle (`#btn-icon-toggle`), keeping Server Settings strictly focused on server configuration across EN / PT-BR / ZH-TW.
  - Enforced single-instance execution in `ModularChat.exe` via a local named mutex and process-verified window lookup: relaunching from the Desktop or Start Menu shortcut restores and focuses the already-open manager window instead of spawning a duplicate instance.
  - Replaced the cropped single-frame `192×192` Light Pierogi shortcut ICO with proper 7-resolution (`16..256 px`) Windows ICOs generated from the padded `512×512` Dark and Light masters, and applied both `set_window_icon` and `set_taskbar_icon` from the padded `512×512` PNGs.
  - Extended Dark/Light icon switching to refresh pinned Windows Taskbar shortcuts (`User Pinned\TaskBar`) alongside Desktop/Start Menu shortcuts (with per-shortcut `SHCNE_UPDATEITEM` + `SHCNE_ASSOCCHANGED` notifications), persist `DATA_DIR/app-icon.txt`, serve dynamic `GET /favicon.ico` + `"appIcon"` in `GET /api/health`, and live-sync the desktop Web browser favicon and empty-state icon (`client/src/app-icon.js`).
- **Character Reactions & Movements Strictly in `*asterisks*` with Natural Voice Variety (`server-rust/src/{context.rs,style-examples.json,core-prompt.example.txt}`)**:
  - Replaced the legacy `"Indicação de tom é opcional, entre parênteses, no fim da fala."` instruction and `(Tom divertido)` style example with explicit rules requiring all reactions, expressions, vocal nuances, and movements in `*asterisks*` — never in `()`, `[]`, or `{}` — and explicitly discouraging repetitive `"tom ..."` tags (`"tom divertido"`, `"tom bravo"`, `"em tom sério"`) in favor of natural varied phrasing (`*voz embargada*`, `*voz animada*`, `*solta um riso curto*`).
- **Version Bump (`5.1.3`, `versionCode=134`)**:
  - Bumped PC Manager, Windows installer, web client, and Android (`versionCode=134`, `versionName="5.1.3"`) metadata, shortcuts, and installers to `5.1.3`.

### ModularChat 5.1.2 (Pierogi Edition): 120 Hz GPU Chat-Open Animation, Scene Image `+1` Feedback Badge, Anti-Misclick Spacing & Modern Icon Viewer with Delete — 2027-01-01

- **120 Hz GPU-Composited Chat Open Animation (`client/src/{press-feedback.js,App.jsx,components/ChatView.jsx}`)**:
  - Replaced main-thread `borderRadius` and `boxShadow` per-frame repaints in `computeExpandFrames()` / `expandChatBox()` with pure GPU-compositor `transform` + `opacity` keyframes (`CHAT_OPEN_SPRING = { k: 460, c: 40 }`, ~`280 ms`) paired with a single-raster GPU rim overlay (`computeRimFrames()`), eliminating the ~3 FPS chat-open stutter on Android WebView.
  - Preserved `ChatList` visibly underneath `.mc-chat` (`z-[35]`) during `chatTransitioning` instead of tearing down its layout tree on frame 0, then hid it cleanly once the animation lands.
  - Kept `cachedChat()` and `getChat()` running concurrently during the expansion while gating heavy React commits (`setChat`, `loadCast`, `watchProviderCatalog`) via `whenTransitionIdle()`, starting initial render with a compact `16`-message slice (widening to `40` after idle) and preventing the empty-chat prompt from flashing before data loads.
- **Scene Image Visual Feedback, Anti-Misclick Spacing & Modern Viewer with Delete (`server-rust/src/{image_gen.rs,api.rs}`, `client/src/{components/ChatView.jsx,components/SceneImageModal.jsx,index.css,locales/en.json}`)**:
  - Added a GPU-animated `+1` arrival badge (`mc-img-plus-one`) above the message scene-image icon whenever a new image finishes generating (button click or `{IMG}` trigger), plus a persistent micro count badge (`mc-img-count-badge`: `1`, `2`, `3`…) showing attached images ready to open.
  - Separated the scene-image action icon from Continue / Regenerate (`mc-chat-action-image:not(:last-child)` with `margin-right: 14px`) to prevent thumb misclicks on mobile.
  - Redesigned `SceneImageModal` controls into modern circular smoked-plum acrylic icon buttons: **Delete (`Trash2`, with confirmation + cache eviction + live SSE `message_image` removal broadcast)** on the left, and **Regenerate (`RefreshCw`, auto-advancing to the newly generated image)** + **Save to Gallery (`Download` / `Check`)** on the right.
- **Runtime `DATA_DIR/core-prompt.txt` Loading & Core Prompt Optimization (`server-rust/src/{context.rs,api.rs,core-prompt.example.txt}`)**:
  - Replaced compile-time `include_str!("core-prompt.txt")` with the generic `core-prompt.example.txt` template plus runtime loading of `DATA_DIR/core-prompt.txt` (or `MC_CORE_PROMPT_FILE`), ensuring personal prompt overrides are never baked into public `.exe` or `.apk` release binaries and can be edited live without recompiling.
  - Deduplicated 7 redundant rule repetitions inside `core-prompt.example.txt` (5× anti-recap, 2× factual-vs-spoken, 3× voice/natural dialogue, 2× metagaming, 2× UTF-16 size limit), trimming prompt overhead by **~41%** (`7.28 KB -> 4.3 KB`, saving ~750 tokens per turn) while preserving every behavioral and factual-continuity rule.
- **Version Bump (`5.1.2`, `versionCode=133`)**:
  - Bumped PC Manager, Windows installer, web client, and Android (`versionCode=133`, `versionName="5.1.2"`) metadata and shortcuts to `5.1.2`.

### ModularChat 5.1.1 (Pierogi Edition): Vault & Android Storage De-Bloating, One-Tap Old Pairing Cleanup & Automatic PC Backup Rotation — 2027-01-01

- **Vault & Android Storage Bloat Fix (`server-rust/src/store/{sync.rs,maintenance.rs,mod.rs}`)**:
  - Fixed `sync_purge` trigger (`DROP TRIGGER IF EXISTS` + recreate) and `purge_conversation_rows_inner` leaving orphaned `sync_checkpoints` behind permanently after deleting/emptying conversations from Trash.
  - Tightened sync retention budgets to prevent rapid daily growth on Android and PC without touching active chats, memories, or embeddings: `KEEP_CHECKPOINTS_PER_CONV` `32 -> 4` with a `12 MiB` per-peer byte cap (always keeping the newest baseline per active conversation), `KEEP_BATCHES_PER_PEER` `16 -> 4` / `KEEP_BATCH_BYTES_PER_PEER` `64 MiB -> 12 MiB`, and global cleanup of orphaned conversation checkpoints and dead-install `peer_id`s (`KEEP_ACTIVE_SYNC_PEERS = 2`).
  - Lowered `reclaim_free_space()` (`VACUUM`) thresholds (`4 MiB` / `>= 16.7%` free or `>= 16 MiB` free) and invoked `reclaim_free_space()` immediately after `Request::PurgeTrash` commits so deleting chats and emptying Trash shrinks `modularchat.db.vault` on the spot.
- **Paired Devices Identification & Bulk Cleanup (`server-rust/src/{api.rs,store/mod.rs,store/manual.rs}`, `client/src/{api.js,components/PairedDevices.jsx,locales/en.json}`)**:
  - Returned `currentDeviceId` from `GET /api/devices` and added `POST /api/devices/prune` (`Request::RevokeOtherDevices`) to revoke stale historical pairings in one tap while preserving the currently connected device and built-in local Android host entries (with immediate cache + SSE invalidation).
  - Updated `PairedDevices.jsx` to highlight the active device with a **"This device" / "Este aparelho"** badge and expose a one-tap **"Remove old (N)" / "Remover antigos (N)"** action.
- **PC Pre-Start Backup Rotation (`launcher-rust/src/server_proc.rs`)**:
  - Added automatic rotation (`prune_old_start_backups`, keeping the latest `5` `start-*` encrypted snapshots) right after each verified pre-start backup succeeds, preventing multi-gigabyte accumulation in `DATA_DIR/backups` while never touching manual backups.
- **Version Bump (`5.1.1`, `versionCode=132`)**:
  - Bumped PC Manager, Windows installer, web client, and Android (`versionCode=132`, `versionName="5.1.1"`) metadata and shortcuts to `5.1.1`.

### ModularChat 5.1.0 (Pierogi Edition): Modular Scene Images (`1366x768`, `{IMG}`), Interactive Avatar Crop, Full-Screen Notepad, CLI Model Discovery & UI/Keyboard Polish — 2027-01-01

- **Modular Scene Image Generation (`server-rust/src/{image_gen.rs,api.rs,generation.rs}`, `client/src/components/{SceneImageModal.jsx,ChatView.jsx}`, `client/android/.../GalleryPlugin.java`, `launcher-rust/src/{cli_models.rs,api.rs,ui/index.html}`)**:
  - Added a compact scene-image action icon in the assistant message footer (beside Continue / Regenerate) and automatic `{IMG}` (case-insensitive) trigger parsing on sent user prompts.
  - Images stay indexed in app-local storage (`DATA_DIR/scene-images/`) and only open when clicked; the server locks output resolution to `1366x768` (`16:9` bicubic JPEG normalization) and supports modular backends configured in the PC Server Manager (**Antigravity CLI / Nano Banana 3** by default, **OpenAI-compatible `/v1/images/generations`**, or **Custom HTTP endpoint**, plus an optional visual style prompt).
  - Added an expanded scene-image viewer modal with multi-image navigation, regenerate action, and **Save to Gallery** (native Android `MediaStore` plugin saving to `Pictures/ModularChat/` and direct download on desktop/web).
- **PC Server Manager CLI Model Discovery & Gemini Neon `medium` (`launcher-rust/src/{cli_models.rs,api.rs,i18n.rs,ui/index.html}`, `server-rust/src/{presets.json,presets.rs,antigravity.rs}`, `client/src/{default-presets.js,api.js}`)**:
  - Added `medium` effort to **Gemini Neon** (`efforts: ["low", "medium"]`) alongside **Gemini Helium** (`low`, `medium`, `high`).
  - Added one-click Antigravity CLI model discovery (`agy models`) in the PC Server Manager's **Models & Providers** tab: detects available CLI models, efforts, and deep-thinking toggles, lets users add/remove models (such as Hydrogen, Carbon, or future CLI models) with one click, persists overrides to `DATA_DIR/antigravity-models.json`, and syncs repository presets automatically before compiling.
- **Interactive Avatar Crop & Zoom (`client/src/{avatar-crop.js,components/AvatarCropModal.jsx}`, `SettingsDrawer.jsx`, `PersonaManager.jsx`, `CastScreen.jsx`)**:
  - Added interactive pan/zoom/crop modal (mouse drag + wheel zoom, single-finger drag + two-finger pinch zoom, slider, and reset) across Chat avatar, Persona avatar, and Cast avatar pickers on both Web and Android, exporting crisp `384x384` JPEGs.
- **Full-Screen Centered Notepad for Personalization & Persona (`client/src/components/{FullscreenNotepadModal.jsx,SettingsDrawer.jsx,PersonaManager.jsx}`)**:
  - Removed `(.txt)` from the sidebar **Personalization** label and made tapping/clicking the writing field in both **Personalization** and **Persona** expand into a clean full-screen centered notepad (`max-w-[760px]`) with live character count.
- **UI Polish, Sidebar Overflow & Mobile Keyboard Fixes (`client/src/{components/AutoHostStatus.jsx,components/PcConnectionButton.jsx,components/SettingsDrawer.jsx,components/ChatList.jsx,components/ChatView.jsx,style-settings.js,ui-helpers.js,index.css,glass.css}`)**:
  - Shrunk the home-screen **Active Host** card into a compact single-row banner and collapsed vault-conflict recovery into a single **Resolve & connect** button instead of two side-by-side buttons.
  - Cleaned up the chat **Model & effort** screen by removing redundant `"In use:"` badges and explanatory subtitles while preserving the **Deep thinking mode** toggle and effort pills; shortened **History** action labels (`Clear history`, `Duplicate fresh chat`, `Delete chat`) so text never crowds button borders while keeping uniform typography.
  - Fixed **Style & limits (global)** occasionally showing a blank dash (`—`) after sidebar pulls, settings saves, or history clears by adding a host-scoped display cache with automatic transient abort/stale retry in `style-settings.js`.
  - Fixed the Desktop Web sidebar header overflowing across the divider at minimum drag width (`DESKTOP_SIDEBAR_MIN = 264`, `overflow: hidden`, compact header pills).
  - Fixed Android mobile keyboard sometimes requiring a second tap and lagging during expand by calling `flushSync` + synchronous `focus({ preventScroll: true })` inside the tap gesture and replacing layout-reflow `width`/`max-height` transitions with GPU-only `transform`/`opacity` animations.
- **Version Bump & Fresh PC/Android Runtime (`5.1.0`, `versionCode=131`)**:
  - Bumped all PC, client, installer, and Android (`versionCode=131`, `versionName="5.1.0"`) metadata, caches, and shortcuts to `5.1.0`.

### ModularChat 5.0.7 (Pierogi Edition): Factual vs. Spoken Memory Coherence, Witness & Thread Integrity, ACP Delta Hardening & Desktop Web UX — 2026-12-31

- **Occurred Facts vs. Spoken Hypotheses/Bluffs Discipline (`server-rust/src/{extraction-prompt.txt,extraction-schema.json,jobs.rs,context.rs}`)**:
  - Added strict separation between physical scene events (narration/actions) and spoken hypotheses, conditionals (e.g., *"could have opened the window"*), bluffs, or opinions across extraction prompts, episodic summarization/reduction prompts, and per-turn context reminders, stopping counterfactual dialogue from mutating established physical scene facts as early as ~26 messages.
  - Reordered `extraction-schema.json` enums to lead with `EVENT` (kind) and `private` (visibility) and bounded `facts` (`maxItems: 6`), `open_threads` (`maxItems: 3`), and `resolved_threads` (`maxItems: 6`), eliminating 100% `CHARACTER_FACT`/`public` collapse and 11–14 noisy facts per turn on small 4B local extractors while raising desktop `level 0` extraction `chunk_size` from `4000` to `6000` chars so continuation turns are not sliced mid-dialogue.
- **Scene Witness Completeness & Debunked Thread Resolution (`server-rust/src/{jobs.rs,store/memory.rs}`)**:
  - Fixed selective amnesia for physically present characters: for non-`SECRET` scene facts, all physically present characters not explicitly marked `unaware` now receive `knows (witnessed)` (canonicalizing short first names against `present` to prevent split entity keys), while absent characters and `SECRET` facts remain strictly isolated against metagaming.
  - Reordered `apply_extraction` to resolve `resolvedThreads` (with `overlap >= 0.65` and normalized substring matching) **before** inserting `openThreads` and blocked same-turn reopening of just-resolved/debunked threads so invalidated bluffs no longer linger indefinitely in `[THREADS ABERTAS]`.
- **History Ladder & Antigravity ACP Persistent Session Integrity (`server-rust/src/{context.rs,antigravity.rs}`)**:
  - Fixed `context::assemble` stalling at `level = 0` when `available.len() < ladder[1]` (e.g., 12 prior pairs with `preferred = 15`), stepping cleanly to the next strictly smaller rung under `softLimit` pressure instead of abruptly dropping history two turns later.
  - Assigned session-stable `[M#]` indices across persistent Antigravity ACP sessions so chronological memory sorting never reassigns `[M1]`/`[M2]` to different facts mid-session, scoped incremental closed-world rules strictly to newly delivered `[Mi]`, and emitted explicit thread-closure updates whenever previously open threads are resolved or debunked.
- **Desktop Web Status, Resizable Sidebar & Chat-Only Zoom (`client/src/{components/ChatList.jsx,components/ChatView.jsx,App.jsx,index.css,ui-helpers.js}`)**:
  - Treated `'browser'` PC sessions alongside `'pc'` as connected green (`mc-on`) so the desktop web status dot no longer stays amber.
  - Added a drag-resizable desktop sidebar divider (`mc-desktop-resizer`, `220–560 px`, persisted in `mc.desktopSidebarWidth`) and chat-pane-only zoom (`Ctrl/Cmd + / - / 0` and `Ctrl + wheel`, `70%–200%`, persisted in `mc.desktopChatZoom`).
- **Version Bump & Fresh PC/Android Runtime (`package.json`, `client/`, `launcher-rust/`, `installer-rust/`, `scripts/build-windows-release.ps1`)**:
  - Bumped all PC, client, installer, and Android (`versionCode=130`, `versionName="5.0.7"`) metadata and shortcuts to `5.0.7`, rebuilt Windows PC binaries (`modularchat-server.exe`, `ModularChat.exe`, `ModularChat-5.0.7-Setup.exe`) and Android ARM64 `libmodularchat_server.so` (NDK `28.2.13676358`, 16 KiB ELF alignment) + signed APK.

### ModularChat 5.0.6 (Pierogi Edition): Chronological Memory Ordering, Multi-Version Switcher, PC Light Mode & Mobile QR/Persona Polish — 2026-12-31

- **Long-Conversation Memory Chronological Ordering (`server-rust/src/context.rs`, `server-rust/src/jobs.rs`, `server-rust/src/store/context.rs`, `server-rust/src/store/jobs.rs`, `server-rust/src/store/memory.rs`)**:
  - Stamped explicit sequential turn markers (`[T#]` / `[T#–T#]`) onto consolidated episodes, recalled long-term facts, and recent conversation turns without adding wall-clock timestamps (avoiding chronological distortion when characters refer to past events).
  - Sorted recalled long-term facts by source turn (`sourceSeq`) inside the prompt, preserved strict turn progression during episode consolidation and stratified timeline selection, and reinforced turn-order preservation in extraction prompts to stop middle-of-conversation event-order swapping past ~100 turns.
- **Unbounded Multi-Version Regeneration & Inline Version Switcher (`server-rust/src/store/repo.rs`, `server-rust/src/store/turns.rs`, `client/src/ui-helpers.js`, `client/src/components/ChatView.jsx`, `client/src/locales/en.json`)**:
  - Added 1-based chronological `versionIndex` alongside `versionCount` on assistant messages and filtered in-flight `generating` rows out of `vcount`/`vindex` and `GET /versions` so counts stay accurate during active regenerations (preserving unbounded multi-version history — 10, 12, 20+ alternatives intact across HTTP and encrypted PC ↔ Mobile sync).
  - Added a compact inline `< X/Y >` version switcher directly in the assistant card footer using `pickAdjacentVersion` (wrapping seamlessly across all saved alternatives), with the center pill opening `VersionsSheet` titled with the exact total (`Alternatives for this response ({0})`) and highlighting the active version, plus in-flight/offline disabled guards on version and branch switches.
- **PC Server Manager Light Mode, Icon Switcher & Auto-Open Live Terminal (`launcher-rust/src/{config.rs,api.rs,main.rs,i18n.rs}`, `launcher-rust/src/ui/index.html`, `launcher-rust/build.rs`)**:
  - Added a Light / Dark UI theme switcher (`[data-theme="light"]`) with synchronized Windows DWM titlebar styling (`DwmSetWindowAttribute`) and persisted preference in `launcher-config.json`.
  - Added a Dark / Light Pierogi app icon selector updating both the live window/taskbar icon and header branding at runtime.
  - Restored automatic opening of the bottom live Terminal (`>_`) drawer whenever starting or restarting the server.
- **Mobile QR Scanner, Pairing Modal & Persona Editor Polish (`client/src/components/{QrScannerModal,QrPairingConfirmModal,ServerSetup,PersonaManager}.jsx`, `client/src/{index.css,drawer.css}`)**:
  - Suppressed Android WebView's stretched gray play-button placeholder before camera frames arrive in `QrScannerModal` (1×1 transparent poster, `controls={false}`, `disablePictureInPicture`, fade-in on `onLoadedData`/`onPlaying`, and WebKit media-controls CSS rules).
  - Portaled `QrPairingConfirmModal` to `document.body` (`z-[95]`) so opening pairing confirmation from the side drawer never leaves a black backdrop behind the drawer.
  - Enlarged the persona description editor (`rows={10}`, `h-[44dvh] min-h-[220px] max-h-[56dvh]`) while keeping auto sheet height and Android keyboard anti-flicker protection.
  - Removed the duplicate offline AutoHost / "Connect to PC" status card from the bottom of the mobile side drawers (`HomeDrawer.jsx`, `SettingsDrawer.jsx`) so it renders only on the main screens (`ChatList.jsx`, `ChatView.jsx`).
- **Version Bump, Fresh ARM64 AutoHost & Automated Regression Tests (`package.json`, `client/package.json`, `launcher-rust/`, `installer-rust/`, `scripts/build-windows-release.ps1`, `client/android/`, `server-rust/tests/`, `tests/`)**:
  - Bumped all PC, client, installer, and Android (`versionCode=129`, `versionName="5.0.6"`) metadata and shortcuts to `5.0.6`, and recompiled Android ARM64 `libmodularchat_server.so` (NDK `28.2.13676358`, 16 KiB ELF LOAD alignment) so embedded AutoHost includes the memory chronology and `versionIndex` improvements.
  - Added automated anti-regression coverage in `server-rust/tests/regression_regeneration_versions.rs` (12+ regenerations, in-flight filtering, version selection, failed empty attempt preservation, 12+ root/child user-edit branches, and encrypted PC ↔ Mobile sync parity), expanded `server-rust/tests/regression_long_conversation_middle_memory.rs`, `launcher-rust` unit tests, and `tests/regression-v506-ui-and-camera.test.js`.

### ModularChat 5.0.5 (Pierogi Edition): 120 Hz Battery Optimization & Web Plum Pierogi Favicon — 2026-12-30

- **120 Hz Mobile GPU & WebView Battery Optimization (`client/src/glass.css`, `client/src/drawer.css`, `client/src/index.css`, `client/index.html`)**:
  - Removed stacked full-screen `--mc-bg-grad` background images from `html` and `<body>` (dropped `bg-bgDark` from `<body>`) and simplified `--mc-bg-grad` from 4 layers to 3, eliminating 3× full-screen gradient overdraw while preserving the continuous plum ambient backdrop on every active screen.
  - Switched `.mc-assistant-card` and `.mc-user-bubble` to opaque pre-composited smoked-plum RGB tones matching their translucent equivalents so Chromium/Skia enables opaque occlusion culling during 120 Hz scrolling.
  - Reduced `backdrop-filter` blur radius on floating islands, sheets, and desktop headers from `20px`/`22px`/`18px` to `12px` (~64% fewer GPU blur samples per pixel), and removed redundant `backdrop-filter` from the 5 stacked `.mc-drawer-group` cards over the dark drawer scrim.
  - Added `visibility: hidden` and `backdrop-filter: none` to the hidden top-bar handle at rest and removed permanent idle `will-change: transform, opacity` layers on inactive top-bar overlays.
- **Large-Vault Mirror Sync Throttle & Screen-Off Local-Host Standby (`client/src/server-connection.js`, `client/android/.../LocalHostService.java`)**:
  - Increased active PC-to-phone mirror sync interval from `60 s` to `10 min` (`PC_SYNC_INTERVAL_MS = 600000`) and idle sync cap from `5 min` to `30 min` (`PC_IDLE_SYNC_INTERVAL_MS = 1800000`) — cutting repeated full-snapshot Wi-Fi transfers and full-vault (~400 MB) AES-256-GCM re-encryptions on the phone by 10× during active PC sessions while preserving instant sync on host switch.
  - Added `requestLocalStandby()` (`POST http://127.0.0.1:3011/api/local/standby`) in `LocalHostService` when the idle background keep-alive window expires (not generating), stopping embedded `libllama_server.so` and parking background jobs so they never burn CPU with the screen off; invalidates cached JS lifecycle state on resume when `keepAliveExpired` is reported.
- **Wi-Fi Radio, Keepalive & Storage I/O Efficiency (`client/src/hosting-pairing.js`, `client/src/App.jsx`, `client/src/server-connection.js`, `client/src/api.js`, `client/android/.../LocalHostService.java`, `server-rust/src/api.rs`)**:
  - Updated `savePcHostMeta` / `mergePcHealthMeta` to skip synchronous `localStorage.setItem` writes when PC hostname, LAN IP, MAC, and URLs are unchanged across periodic `/api/health` checks.
  - Bounded Android background `/api/events` SSE retention to a `90 s` grace window (`BG_SSE_GRACE_MS`) instead of keeping the stream open indefinitely after the app is minimized, allowing the Wi-Fi radio to sleep on longer background periods while keeping quick app switches warm.
  - Skipped redundant foreground `25 s` `/api/health` polls in `server-connection.js` when recent PC API traffic or SSE events already confirmed reachability via `confirmPcAlive()` (wired into successful PC responses in `api.js`), without altering resume probes or periodic sync schedules.
  - Tuned `LocalHostService` background keep-alive parameters for lower battery draw (`WIFI_LOCK_IDLE_GRACE_MS`: `120 s -> 45 s`, `IDLE_KEEPALIVE_MAX_MS`: `10 min -> 5 min`, `HEARTBEAT_HOT_INTERVAL_MS`: `20 s -> 30 s`, `HEARTBEAT_WARM_INTERVAL_MS`: `45 s -> 60 s`, `PC_ALIVE_FRESHNESS_MS`: `60 s -> 75 s`).
  - Spaced Rust server idle keepalives in `server-rust/src/api.rs` (`TCP_KEEPALIVE_TIME`: `20 s -> 45 s`, `TCP_KEEPALIVE_INTERVAL`: `10 s -> 15 s`, `/api/events` SSE `EVENTS_SSE_KEEPALIVE`: `15 s -> 45 s`; active generation streams remain `15 s`).
- **Web Favicon & PWA Manifest Refresh (`client/public/favicon.ico`, `client/index.html`, `client/public/manifest.json`, `client/src/app-icon.js`, `client/src/App.jsx`)**:
  - Added the multi-resolution Plum Pierogi `client/public/favicon.ico` (previously missing, causing browsers to hit the HTML fallback and retain stale cached icons) and added cache-busted `?v=5.0.5` links pointing to the borderless `pierogi-dark-tile-192.png` icon across `index.html`, `manifest.json`, `app-icon.js`, and the desktop empty state.
  - Fixed UTF-8 encoding and updated `manifest.json` `background_color` / `theme_color` to `#100b10`.
- **Version Bump & Automated Regression Tests (`package.json`, `client/package.json`, `launcher-rust/`, `installer-rust/`, `scripts/build-windows-release.ps1`, `client/android/`, `tests/`)**:
  - Bumped all PC, client, installer, and Android (`versionCode=128`, `versionName="5.0.5"`) version metadata and shortcuts to `5.0.5`.
  - Added automated anti-regression tests in `tests/regression-v505-battery-and-web-favicon.test.js`, `server-rust/src/api.rs` (`battery_friendly_keepalive_intervals_avoid_aggressive_radio_wakeups`), and updated `tests/app-icon.test.js` and `LocalHostServiceTest.java`.

### ModularChat 5.0.4 (Pierogi Edition): Windows Kernel Vault Lock & Reboot Recovery — 2026-12-30

- **Windows Kernel-Enforced Vault Lock (`server-rust/src/privacy.rs`, `server-rust/Cargo.toml`)**:
  - Added the `Win32_Storage_FileSystem` feature to `windows-sys` (no new crates) and unified `Lock` across platforms to hold `file: fs::File` without unlinking in `Drop` (truncating to `0` bytes + `sync_all()` while locked to eliminate unlink races).
  - Replaced Windows' PID-only lock with a non-blocking Win32 `LockFile` lock (`try_lock_windows_sentinel`) on a single sentinel byte at `0x7FFF_FFFF_FFFF_FFFE` (`ERROR_LOCK_VIOLATION` returns `409`). The OS kernel automatically releases the lock on exit, crash, `TerminateProcess`, Job Object termination, or PC reboot, while keeping PID bytes at `0..128` readable during live runs.
- **Recycled-PID Protection for Legacy Unlocked Lock Files (`server-rust/src/privacy.rs`)**:
  - Opens pre-existing lock files without truncation; preserves invalid or self-PID lock files verbatim with `409`.
  - Validates legacy unlocked PIDs via `is_live_legacy_windows_owner(pid, lock_mtime)` using `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` (dead and `ERROR_ACCESS_DENIED` SYSTEM PIDs return `false`), `GetExitCodeProcess == STILL_ACTIVE`, `GetProcessTimes` (`creation_time <= lock_mtime + 2s` via `process_started_after_lock`), and `QueryFullProcessImageNameW` (`is_modularchat_lock_owner_image` matching `modularchat*`, `mc-contract*`, or the current executable stem). Recycled non-ModularChat PIDs (such as `Explorer.EXE` after reboot) recover cleanly instead of blocking startup with `409`.
  - Updated Windows `active(pid)` to return `false` when `OpenProcess` returns `NULL` and use `STILL_ACTIVE`.
- **Version Bump & Automated Regression Tests (`package.json`, `client/package.json`, `launcher-rust/`, `installer-rust/`, `scripts/build-windows-release.ps1`, `client/android/`, `server-rust/src/privacy.rs`, `tests/regression-v503-connection-stability.test.js`)**:
  - Bumped all PC, client, installer, and Android (`versionCode=127`, `versionName="5.0.4"`) version metadata and shortcuts to `5.0.4` (no web client or Android Rust changes since `5.0.3`; reusing `index-VVwIBSg3.js` and ARM64 JNI libraries with exact SHA-256 parity).
  - Added `#[cfg(windows)]` anti-regression tests: `windows_lock_owner_image_matches_only_modularchat_or_current_exe`, `windows_lock_process_started_after_lock_respects_tolerance`, and `stale_lock_with_recycled_non_modularchat_pid_recovers_cleanly`.
  - Relaxed the hardcoded `'5.0.3'` version assertion in `tests/regression-v503-connection-stability.test.js` to match `/^5\.0\.\d+$/` and root/client parity (matching `tests/regression-v502-client-ux.test.js`).

### ModularChat 5.0.3 (Pierogi Edition): Connection Stability & 395 MB Vault Resilience — 2026-12-30

- **Client Connection Resilience & Retry Discipline (`client/src/App.jsx`, `client/src/server-connection.js`, `client/src/api.js`, `client/src/mobile-sync.js`, `client/src/lifecycle.js`, `client/src/components/ChatView.jsx`)**:
  - Removed `setConnectionLossOpen(true)` from `App.jsx` `refresh()` catch blocks so the reconnection modal opens exclusively via `mc:pc-connection-lost`; kept the existing chat list intact on the first transient `!e.status` PC error with a single `2500 ms` soft retry, and restored `'offline' -> 'online'` status via `confirmPcAlive()` on live SSE events (including `hello`).
  - Raised `PC_ACTIVE_TIMEOUT_MS` from `3500` to `5000 ms`, added `PC_MISS_COOLDOWN_MS = 2500` miss-counting hysteresis (`lastMissAt` / `lastProbeAt`, reset on healthy probes, non-PC targets, and reconfigure), clamped `softInvalidate()` to `lastProbeAt + 1500 ms` after recent probes, and exported `confirmPcAlive()`.
  - Raised `request()` and `stream()` handshake timeouts from `15000` to `25000 ms` with a fresh `AbortSignal.timeout(25000)` per attempt, added up to 2 idempotent `GET` retries with cancellable `[350, 1000]` ms backoff (checking `typeof error?.code === 'string'` so DOMException `TimeoutError` `code === 23` retries cleanly, while respecting caller aborts and skipping non-GET/fixed-origin/embedded/`ApiError`/control-code errors), released leases before backoff, and delayed `failed(target)` until retries fail.
  - Raised `mobile-sync.js` request timeout from `15000` to `45000 ms` for large vaults, coalesced `useResume` (`visibilitychange`, `mc:resume`, `online`) within `400 ms` in `lifecycle.js`, and added a `1500 ms` silent reload grace in `ChatView.jsx` before flagging transient PC chat load failures offline (manual retry passes `{ manual: true }`; live `mc:event` or `'online'` clears offline state).
- **Rust Server TCP Keepalive, Identity Caching & Large-Vault Startup (`server-rust/Cargo.toml`, `server-rust/Cargo.lock`, `server-rust/src/api.rs`, `server-rust/src/main.rs`, `server-rust/src/store/mod.rs`, `server-rust/src/store/sync.rs`)**:
  - Added `socket2 = "0.6"` (`0.6.5`) and wrapped the bound `TcpListener` with `api::keepalive_listener` (`axum::serve::ListenerExt::tap_io`) to enable `TCP_NODELAY` and TCP keepalive (`20 s` idle, `10 s` interval) on every accepted connection.
  - Cached PC host identity (`COMPUTERNAME` / UDP route / `GetAdaptersInfo`) with a `30 s` TTL (`OnceLock<RwLock<Option<(Instant, PcHostIdentity)>>>`) to eliminate repeated OS probes on each `/api/health` heartbeat, and tightened `/api/events` SSE keepalive from `20 s` to `15 s`.
  - Increased `Store::open_for_config` queue timeout from `30 s` to `45 s` for large-vault (~395 MB) startup/open resilience, and aggregated duplicate-row unifications in `store/sync.rs` `resolve_secondary_keys` to emit one summary warning per table instead of one warning per duplicate group.
- **Version Bump & Automated Regression Tests (`package.json`, `client/package.json`, `launcher-rust/`, `installer-rust/`, `scripts/build-windows-release.ps1`, `client/android/`, `server-rust/`, `tests/`)**:
  - Bumped all PC, client, installer, and Android (`versionCode=126`, `versionName="5.0.3"`) version metadata and shortcuts to `5.0.3`.
  - Added and updated regression coverage in `tests/regression-v503-connection-stability.test.js`, `tests/regression-connection-stability-and-stay-in-chat.test.js`, `tests/regression-v502-client-ux.test.js`, `tests/lifecycle.test.js`, `api::tests::pc_host_identity_cache_reuses_value_and_refreshes_after_ttl`, `api::tests::keepalive_listener_enables_nodelay_and_tcp_keepalive`, and `store::tests::open_for_config_uses_45s_timeout`.

### ModularChat 5.0.2 (Pierogi Edition) — 2026-12-30

- **Smooth Eye Care Sliders (`client/src/eyecare.js`, `client/src/components/HomeDrawer.jsx`, `client/src/components/GlobalSettings.jsx`)**:
  - Cached applied `:root` CSS variables via a `WeakMap` so unchanged custom properties are skipped on slider updates, and added single-`requestAnimationFrame` coalescing (`scheduleEyeCare`, `flushEyeCare`, `resetEyeCareCache`).
  - Extracted isolated `EyeCareControls` reused in both `HomeDrawer` and `GlobalSettings`, updating labels and previews directly during drags with zero parent React re-renders and debounced persistence (`180 ms` plus release/unmount flush).
- **Chat-Open Reliability & Restored Open Animation (`client/src/nav.js`, `client/src/press-feedback.js`, `client/src/glass.css`)**:
  - Fixed a stale `popstate` race in `nav.js` where delayed `history.go(-n)` callbacks from closing a previous layer could pop a newly opened chat (tracking `inFlightBack` and `layerSeq` while staying safe when WebViews swallow `popstate`).
  - Removed `background-attachment: fixed` from transformed and mobile surfaces in `glass.css` and hardened `press-feedback.js` (`computeExpandFrames`) with zero-rect guards, pre-resolved RGB rim colors, safe `flushSync`/`animate` handling, and a fallback cleanup timer to restore smooth chat-open scaling.
- **Compact Message Action Bar (`client/src/components/ChatView.jsx`, `client/src/index.css`)**:
  - Reduced the Regenerate / Continue action bar, version pill, and icon footprint inside assistant cards by roughly 30% (`25×25 px` buttons with generous invisible touch targets, `15 px` Continue, `14 px` Regenerate, `10 px` Layers, `12 px` Stop, and tighter footer padding).
- **Fullscreen Mobile QR Code Scanner (`client/src/components/QrScannerModal.jsx`, `client/src/locales/en.json`)**:
  - Rendered the scanner via `createPortal` to `document.body` so it fills the entire viewport (`fixed inset-0`) even when opened from the side drawer.
  - Upgraded the rear camera stream to ideal `1920×1080` with continuous autofocus, hardware zoom auto-selection and a `1× / 1.8× / 2.5×` toggle pill, a centered Plum Wine reticle with offscreen cropped-canvas fallback (`detectCroppedReticle`), compact bottom photo/paste actions, and full camera track cleanup on close/visibility changes.
- **Persona Editor Layout & Android Keyboard Stability (`client/src/components/PersonaManager.jsx`, `client/src/drawer.css`)**:
  - Removed the forced full-height sheet layout (`full`) so the editor wraps its content without excess empty space at the bottom, bounded the textarea height (`min-h-[112px] max-h-[34dvh]`), and disabled `backdrop-filter` on control/persona sheets and while inputs hold focus to eliminate Android keyboard resize flickering.
- **Plum Wine Palette Harmony (`client/src/components/ConnectionLossModal.jsx`, `client/src/components/ModelManager.jsx`, `client/src/index.css`)**:
  - Harmonized the automatic Wi-Fi reconnection modal, ping ring, `ModelManager` accents and shadows, and keyboard `button:focus-visible` outlines from leftover purple/violet tones to Plum Wine (`accentPurple` / `accentPurpleLight`).
- **PC Server Manager Enlarged Sidebar QR & Duplicate Removal (`launcher-rust/`, `installer-rust/`, `scripts/build-windows-release.ps1`)**:
  - Removed the duplicate large QR pairing card from the **Accounts & Pairing** tab along with unused styles, DOM refs, and locale keys.
  - Widened the left sidebar (`286 px -> 316 px`) and stacked a 3.67× larger QR code vertically (`192×192 px` quiet-zone container / `184×184 px` SVG) with click-to-zoom (`288×288 px` modal), single-line PC Name/MAC metadata, and untruncated headers across `en`, `pt-BR`, and `zh-TW` at `1180×720` (125% DPI).
- **Version Bump & Automated Regression Tests (`package.json`, `client/package.json`, `launcher-rust/`, `installer-rust/`, `client/android/`, `tests/`)**:
  - Bumped all PC, client, installer, and Android (`versionCode=125`) version metadata to `5.0.2` and added automated regression coverage in `tests/regression-v502-client-ux.test.js`, `launcher-rust` (`22/22`), and `installer-rust` (`5/5`).

### ModularChat 5.0.0 (Pierogi Edition): Sync 5.0, Plum Wine & Desktop Redesign, Native Rust PC Manager, QR Pairing, Fast Trash & Android Keep-Alive — 2026-12-29

- **Sync 5.0 & Auth Stability (centerpiece) (`client/src/server-connection.js`, `server-rust/src/auth.rs`, `server-rust/src/store/mod.rs`, `server-rust/src/api.rs`)**:
  - Active PC writes now reuse the validated session without blocking on fresh health probes or periodic full-vault syncs; `softInvalidate()` preserves the connection epoch across in-flight saves and resume jitter (`PC_ACTIVE_TIMEOUT_MS = 3500`, `PC_MAX_MISSES = 3`, `PC_HEARTBEAT_MS = 25000`).
  - Idle PC connections skip 60 s full periodic syncs via `syncDirty` tracking (marked by writes and SSE events), retaining a 5-minute safety ceiling (`PC_IDLE_SYNC_INTERVAL_MS = 300_000`).
  - Added a 300 s in-memory auth token cache in `server-rust/src/auth.rs` to eliminate SQLite thread contention during sync and vault flushes, guarded by a monotonic `revocation_epoch: Arc<AtomicU64>` on `Store` so both `DELETE /api/devices/:id` and direct `Request::RevokeDevice` calls invalidate cached tokens immediately.
  - Reclassified `Request::SyncStatus` as `Durability::Derived` so read-only status polls never trigger full-vault fsyncs (durable flushes remain in `SyncDelta`), and moved provider `/models` pre-warming outside the per-chat lock on generic route updates.
- **Plum Wine Smoked Acrylic Redesign & Desktop 2-Column Workspace (`client/src/glass.css`, `client/src/drawer.css`, `client/src/index.css`, `client/src/App.jsx`, `client/src/components/{ChatList,ChatView,SettingsDrawer,HomeDrawer}.jsx`, `client/src/locales/en.json`)**:
  - Unified continuous plum-obsidian ambient gradient across all screens, smoked-plum acrylic cards and floating islands with subtle 1 px plum-pearl iridescent rims, balanced editorial assistant cards with version footer dividers, Plum Wine user bubbles, and a compact composer.
  - Grouped the mobile side drawer into 5 smoked-plum acrylic staircase blocks and disabled `backdrop-filter` only while actively sliding/dragging (`.mc-drawer-moving`) to sustain 90/120 Hz.
  - Added a responsive Desktop / PC 2-column workspace at `>= 960 px` with a persistent 316 px sidebar chat list, docked acrylic header, empty-state hero, and Enter-to-send / Shift+Enter newline desktop composer.
  - Completed the English translation pass in `client/src/locales/en.json` (922 keys, adding 46 missing v5.0 strings and aligning context budget guidance to `~24k / ~27k / 32k`).
- **Updated Plum Wine Frosted Acrylic Pierogi Icons (`client/public/`, `client/android/app/src/main/res/`, `assets/pierogi.ico`, `docs/assets/icon-pierogi-{dark,light}.png`)**:
  - Replaced dark and light Pierogi icons across web/PWA, Android launcher & adaptive icons (5 densities, 40 PNGs; `#2B0C1F` dark / `#F0DCE8` light backgrounds), docs previews, and multi-resolution Windows ICO (`16, 24, 32, 48, 64, 128, 256` px).
- **Native Rust PC Server Manager & Windows `.exe` Installer (`launcher-rust/`, `installer-rust/`, `scripts/build-windows-release.ps1`, `dist-windows/`)**:
  - Built standalone `ModularChat.exe` (4.94 MB) and `ModularChat-5.0.0-Setup.exe` (11.27 MB) using native Rust (`tao` + `wry` Edge WebView2, `windows_subsystem = "windows"`, no Electron, no external console popups).
  - Supports **English, Brazilian Portuguese, and Traditional Chinese** (`en`, `pt-BR`, `zh-TW`) with Win32 `GetUserDefaultLocaleName` auto-detection and live titlebar switching.
  - Features a collapsible top-left `Terminal` (`>_`) console drawer (`290 px`, ANSI-stripped output + `NO_COLOR=1`), a compact bottom-left sidebar **Quick Mobile Pairing** card visible across all tabs (single primary active LAN IPv4 via UDP default-route probe with virtual adapter filtering for `vEthernet`/`WSL`/`Hyper-V`/`VirtualBox`/`VMware`/`Docker`/`Tailscale`, local SVG QR code, 6-digit code, PC hostname, and Windows MAC address), external ModularChat server detection via `/api/health` + auto-fetched `/api/pair/start`, a selectable **Build Output Folder** (`buildOutputDir`) right below **Compile / Update App**, a collapsible `Server Runtime` section (collapsed by default) with clickable paths opening Windows Explorer, Windows Job Object child cleanup, Antigravity CLI account switching, and UTF-8 BOM-safe atomic `launcher-config.json` / `providers.json` / `remote-llm.json` persistence.
  - Installer extracts strictly into `%TEMP%\ModularChat-Setup-<pid>-<rand>\` with RAII cleanup and never bundles, overwrites, or deletes personal data (`data/`, vaults, keys, `.env`, `providers.json`, `remote-llm.json`, `backups/`).
- **Trash Fixes & Bulk Purge Speedups (`server-rust/src/store/maintenance.rs`, `client/src/trash-helpers.js`, `client/src/components/{TrashPanel,HomeDrawer,GlobalSettings,ChatList}.jsx`, `client/src/App.jsx`, `client/src/api.js`)**:
  - Replaced per-message FTS5/derived loops in `purge_conversation_rows` with child-to-parent set-based bulk `DELETE`s (also cleaning `memory_knowledge` and evicting `timeline_cache`), `purge_conversations_batch` (single FTS5 sweep per 500 chats), and `FtsPurgeBatch`, preserving `sync_tombstones` and all sync contracts.
  - Added shared `TrashPanel.jsx` and `createTrashActions` with item metadata (type, count, preview, date, days remaining), distinct Plum Wine **Restore** and red **Delete permanently** buttons with confirmation and spinners, per-item/all busy locks, visible status/error banners, IndexedDB cache removal on purge, stale-request cancellation on post-mutation refresh, automatic exit from `archivedView` on restore, and active chat clearing on desktop sidebar deletion.
- **Protected Hosting & One-Tap QR Code Wi-Fi Pairing (`client/src/hosting-pairing.js`, `client/src/components/{HostingPanel,QrScannerModal,QrPairingConfirmModal,PairedDevices,ServerSetup}.jsx`, `client/src/App.jsx`, `client/src/api.js`, `client/android/app/src/main/AndroidManifest.xml`, `server-rust/src/api.rs`)**:
  - Hidden and protected the built-in `"Android local"` loopback credential from deletion on both client and server (`403 PROTECTED_LOCAL_HOST` in `DELETE /api/devices/:id`).
  - Exposed `hostName`, primary `lanIp`, and Windows `macAddress` on PC `GET /api/health` and `POST /api/pair` (omitted on Android) and persisted live metadata into the Hosting PC card.
  - Added `QrScannerModal` (rear-camera `BarcodeDetector` + image upload + paste fallback), `QrPairingConfirmModal` (one-tap accept card showing PC name, LAN IP, MAC, and 6-digit code), strict QR payload parsing (primary URL, `modularchat://pair` deep link, JSON; rejects loopback, public HTTP, embedded credentials, and non-6-digit codes), optional Android `CAMERA` permission, and `modularchat://pair` intent filter.
- **32k Long-Conversation Memory & Ceiling-Hit Editorial Repair (`server-rust/src/{context,jobs,generation,style_policy,antigravity}.rs`, `server-rust/src/store/{context,jobs,memory}.rs`, `client/src/components/SettingsDrawer.jsx`)**:
  - Added stratified timeline selection (`select_stratified_timeline`, caps 32/24/14, sentence-clean clipping), `[ARCOS ANTERIORES RELEVANTES]` with 3-turn rolling ACP dedup, retrieved memory quota `8 -> 14` (+6 private), scene-prioritized relationships (`16`), Map-Reduce multi-chunk episode consolidation (`<= 1,200` UTF-16 cap, grouping `>= 8` turns), fuzzy `replaces` superseding (preserving `KINSHIP`/pinned facts), stratified open threads, scene-aware `sceneEntities` boost (`0.45`), short-turn embedding enrichment (`< 180` chars), and synchronized retrieval windows.
  - Set default context budget to the `32,000`-token sweet spot (`soft = 27,200`, `target = 23,664`) across backend, `SettingsDrawer.jsx`, and `en.json`.
  - Added focused `ceiling_edit_body` / `ceiling_edit_instruction` editorial repair when a reply hits hard `bot_limit`, avoiding unnecessary rewrites of concise completed Antigravity turns.
- **Model Catalog, Local Memory & MemoryScreen Fixes (`server-rust/src/{presets.json,presets.rs,antigravity.rs,local.rs}`, `client/src/{api.js,default-presets.js,components/SettingsDrawer.jsx,components/MemoryScreen.jsx}`, `start-server.ps1`)**:
  - Added **Gemini Neon** (`antigravity:gemini-4-neon`, `PRESET_VERSION = 15`, low effort + toggleable deep thinking, hiding single-effort bars via `showEffortSelector`); removed in-app `AntigravityCliConfig` drawer shortcuts (now managed in the PC Server Manager).
  - Auto-falls back from stale `LOCAL_CHAT_MODEL`/`LOCAL_EMBED_MODEL`/`LLAMA_SERVER` env paths to detected installed files and adds `repeat_penalty: 1.06` / `presence_penalty: 0.2` to `LocalModels::chat_json`.
  - Fixed false mobile local-model warning in `MemoryScreen.jsx` via `shouldShowLocalMemoryWarning` (displays `"managed by PC"` when connected to PC/browser or in deferred/standby mode).
- **Android Background Keep-Alive, Android 16 Live Updates & Battery Separation (`client/android/`, `server-rust/src/{local/mobile.rs,jobs.rs}`, `client/src/{App.jsx,lifecycle.js,local-host.js,server-connection.js}`)**:
  - Added Android 16 Live Updates (`POST_PROMOTED_NOTIFICATIONS`, `setRequestPromotedOngoing`, `setShortCriticalText`), silent `IMPORTANCE_DEFAULT` `FOREGROUND_SERVICE_IMMEDIATE` channel (`VISIBILITY_SECRET`), one-time Android 13+ `POST_NOTIFICATIONS` prompt, and `onTimeout` cleanup.
  - Bounded PC keep-alive: `WifiLock` capped at 2 min idle / 30 min generating (never in local mode), adaptive `/api/health` heartbeat (15 s generating / 20 s hot / 45 s warm; 10 min idle cap) with strict URL validation and zero credentials sent to the service, warm resume without blocking full sync when `pcAlive=true`, persistent background `/api/events` SSE on Android native, cached Android Keystore `SecretKey`, and zero-wakeup standby separation while connected to PC (`standby_drained` + `Notify`, `mobile_standby_idle()`).
- **Automated Tests & Version Bump (`package.json`, `client/package.json`, `server-rust/tests/`, `tests/`)**:
  - Bumped `package.json` and `client/package.json` to `5.0.0`.
  - Fixed `stop(..., None)` compile signatures in `backend_boundaries.rs` and `m2_concurrency_and_safeguards.rs`, updated `tests/server-connection.test.js` for `syncDirty` / 300 s idle ceiling, fixed Desktop `useTopBar` / `TopBarMotion` null-ref crash on `>= 960 px` viewports (`client/src/gestures.js`, `top-bar-motion.js`, `ChatView.jsx`), restored `60px` `ChatRow` avatars with snug padding (`ChatList.jsx`, `index.css`), restored full expressive open + unclipped reverse-close staircase drawer animation (`client/src/drawer-motion.js`, `drawer.css`), stripped ANSI escape sequences in `launcher-rust/src/logs.rs` (`NO_COLOR=1`), handled UTF-8 BOM configs, fixed installer DPI layout (`900x640`), detected externally running servers for QR pairing, and added regression coverage across Rust (`regression_trash_individual_and_bulk`, `regression_context_40k_and_ceiling_repair`, `regression_long_conversation_middle_memory`, `auth::`, `api::tests`), Node (`regression-trash-e2e-and-ui`, `regression-hosting-and-qr-pairing`, `regression-background-keepalive`, `regression-v5-redesign-and-stability`, `drawer-motion`), Launcher (21/21), Installer (5/5), and Android JUnit (`LocalHostServiceTest`, `versionCode=124`).

### ModularChat 4.3.12: Cast Lifecycle & Kinship Lock, 6 GB VRAM Local Memory Model, Context Slider Debounce & Instant Stop/Edit — 2026-12-28

- **Cast lifecycle cleanup on history clear & duplicate (`server-rust/src/store/repo.rs`, `server-rust/src/store/turns.rs`, `client/src/components/ChatView.jsx`)**:
  - `Database::clear` now deletes derived narrative cast entries (`source='narrative' AND kind!='user'`) and re-syncs card cast via `reanalyze_cast`, preventing infinite cast accumulation when clearing chat history to start a clean conversation.
  - `Database::duplicate` no longer copies old narrative cast into newly duplicated clean conversations, `Database::restore_batch` restores narrative cast names from active `character_states` when undoing from trash, `Database::delete_derived` prunes unconfirmed narrative cast orphaned by deleted/re-extracted turns, and `ChatView` refreshes `loadCast()` on `onHistoryCleared`.
- **Character role & kinship drift lock (`server-rust/src/store/manual.rs`, `server-rust/src/store/memory.rs`, `server-rust/src/store/jobs.rs`, `server-rust/src/memory_prompt.rs`, `server-rust/src/jobs.rs`, `server-rust/src/extraction-prompt.txt`, `server-rust/src/context.rs`)**:
  - `Database::save_cast` locks established non-empty character descriptions against silent narrative overwrites (merging only new `aliases`, while still permitting manual edits and card upgrades).
  - Hardened dynamic relationship updates in `apply_extraction` with kinship signature preservation, gender/role conflict rejection (e.g., blocking `"mãe de X"` → `"irmão de Z"` flips), and source-text proximity grounding for third-party kinship claims.
  - Injected `ELENCO CONHECIDO` and `RELAÇÕES ESTABELECIDAS` into desktop and compact extraction prompts, plus `[ELENCO CONHECIDO — identidades e papéis estabelecidos]` into live turn context.
- **6 GB VRAM PC local memory model upgrade (`server-rust/src/local.rs`, `scripts/download-memory-models.py`, `client/src/huggingface.js`)**:
  - Prioritized `DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.Q6_K.gguf` (3.32 GiB, uncensored Qwen3.5-4B base fitting 100% inside 6 GB VRAM with 16k `q8_0` KV cache) and `Qwen3.5-4B` Q6_K/Q5_K_M/Q4_K_M over `Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf` on desktop auto-detection.
  - Added `--preset` (`deepseek-v4-4b-q6`, `qwen3.5-4b-q6`, `qwen3.5-4b-q5`, `qwen3.5-9b`), `--install-pc`, `--dest`, and `--skip-embed` with SHA-256 verification to `scripts/download-memory-models.py`, and exposed PC 6 GB VRAM entries in `CURATED_MODELS`.
- **Context pairs slider debounce (`client/src/components/SettingsDrawer.jsx`, `client/src/ui-helpers.js`)**:
  - Replaced un-debounced per-tick `PUT /api/chats/:id` writes on `Pares recentes preferidos` with local state + 400 ms `createDebouncedSaver` (flushing on back/close/unmount), eliminating UI stutter, back-to-back vault encryptions, and brief PC disconnects while adjusting context pairs.
- **Edit user messages while generating & reliable edit-and-resend (`client/src/components/ChatView.jsx`, `server-rust/src/antigravity.rs`, `server-rust/src/generation.rs`, `server-rust/src/store/context.rs`)**:
  - Allowed opening the message menu and editing/deleting sent user messages while `busy === true`, automatically interrupting the active generation before sending `{ mode: 'edit' }`.
  - Excluded `"edit"` from `antigravity::can_reuse_session` so edited turns always close stale ACP sessions and seed a clean branch with the edited text; cleared old `priorParts` in `store/context.rs` when `overrideUserText` is set.
- **Instant single-tap stop generation (`server-rust/src/generation.rs`, `server-rust/src/antigravity.rs`, `server-rust/src/api.rs`, `client/src/api.js`, `client/src/components/ChatView.jsx`)**:
  - Stopped `Manager::run` from dropping Antigravity `stream_turn` before `session/cancel` and session cleanup run, added an RAII process drop guard and setup-phase cancellation checks, and lowered post-cancel ACP drain timeout from 3 s to 600 ms.
  - Added `active` stop target + `opId` pre-begin cancellation ring (`GENERATION_CANCELLED` / HTTP 499) on the server, skipped style assessment on cancelled runs, removed the 6 s `StreamCard` revert timer, enlarged the Stop touch target, and forced immediate `finishRun` reconciliation after server stop confirmation.
- **Automated regression tests (`server-rust/tests/regression_cast_lifecycle_and_role_lock.rs`, `server-rust/tests/regression_edit_and_stop_generation.rs`, `tests/regression-cast-clear-and-lock.test.js`, `tests/regression-slider-edit-and-stop.test.js`)**:
  - Added Rust and Node regression tests covering cast cleanup on history clear, role/kinship locking, 6 GB VRAM model priority, ACP `session/cancel` delivery + edit session isolation, pre-begin `opId` cancellation, debounced pair slider coalescing/flushing, and edit/stop UI flows.

### ModularChat 4.3.11: Automatic MSVC Toolset Fallback in Windows Server Launcher — 2026-12-27

- **Windows MSVC toolset auto-detection (`start-server.ps1`)**:
  - Added `Find-MsvcDevCmd` so `start-server.ps1` detects when MSVC's `link.exe` is not on `PATH` (ignoring non-MSVC `link.exe` binaries such as Git's) and scans installed Visual Studio `VC\Tools\MSVC` directories in descending version order, skipping incomplete stub folders (e.g. `14.51.36231` containing only `Auxiliary`) to select the newest complete toolset with `bin\Hostx64\x64\link.exe`.
  - Runs `cargo build --release` inside `VsDevCmd.bat -arch=x64 -host_arch=x64 -vcvars_ver=<version>` when a fallback toolset is resolved, preventing `linker link.exe not found` build failures on launcher startup (including option `[3]`).
- **Automated regression tests (`tests/start-server-msvc.ps1`, `tests/start-server-msvc.test.js`)**:
  - Added PowerShell/Node regression tests verifying stub-folder skipping, Git `link.exe` false-positive immunity, no-op when MSVC `link.exe` is already on `PATH`, and `$null` fallback when no complete toolset is installed.

### ModularChat 4.3.10: Larger Send Button Touch Target — 2026-12-27

- **Send button hitbox (`client/src/components/ChatView.jsx`)**:
  - Enlarged the composer send button touch target from 36×36 px to 44×44 px (~22%) with an invisible `before:-inset-1` pseudo-element, so taps near the button no longer fall through and close the chat. The visual size of the button is unchanged.
  - UI-only change, not device-tested; no automated UI test infrastructure exists in the client.

### ModularChat 4.3.9: Long-Term Keyword & Nickname Memory Recall Fix, Witness Knowledge Healing & Decoupled Embedding Startup — 2026-12-26

- **Long-term keyword & nickname trigger scanner (`server-rust/src/rules.rs`, `server-rust/src/store/context.rs`)**:
  - Filtered Portuguese stopwords out of automatic FTS5 `OR` retrieval queries (`rules::fts(..., true)`) so everyday function words no longer match thousands of rows and crowd out rare keywords or nicknames.
  - Auto-resolved `entityKeys` from active `characters` (`name_key` and `aliases_json`) when callers do not pass explicit `entityKeys`, linking nicknames to their canonical characters.
  - Added rare-term anchor detection (by document frequency in the conversation corpus) with priority slots in `candidates` and `raw`, a fallback scan over episode-hidden `interaction_notes` and historical `relationships` when no atomic memory matches, and paired-turn context (`user` + `assistant` chunks of the same old interaction) so unextracted nicknames still recover who they refer to.
- **Witness knowledge persistence & read-time healing (`server-rust/src/store/memory.rs`)**:
  - Accepted physically present witnesses in `apply_extraction` even when `via` (`heard`/`told`/`received`/`discovered`) has non-verbatim `evidence`, and expanded the 0-knowledge fallback to cover non-`SECRET` public facts (`CHARACTER_FACT`, `PREFERENCE`, `LOCATION`).
  - Added read-time healing in `knowledge_at` for already-persisted non-`SECRET` memories with 0 knowledge rows using `scene_states.present_json` of their source turn, restoring knowledge for characters who were present while keeping absent characters `unaware` (zero metagaming).
- **32k context budget preservation (`server-rust/src/context.rs`)**:
  - Stopped the `target < total <= soft` deadband (`23.6k–27.2k`) from wiping `[TRECHOS ORIGINAIS ANTIGOS CITADOS]` (`raw`) and slashing retrieved memories from 8 to 3 while keeping all 15 recent pairs; `secondary` and `quota` now only reduce after `total > soft` at the floor of the history ladder, preserving at least 2 top raw excerpts unless `total > hard`.
- **Helium ACP re-triggered recall (`server-rust/src/antigravity.rs`)**:
  - Kept pinned memories deduplicated session-wide, while dynamic retrieved memories and `[TRECHOS ORIGINAIS ANTIGOS CITADOS]` now use a 3-turn rolling window (`recent_recall_turns`) so long-term facts re-triggered by keywords later in a persistent ACP session are re-delivered cleanly.
- **Decoupled embedding timeout & background warmup (`server-rust/src/generation.rs`, `server-rust/src/local.rs`, `server-rust/src/main.rs`)**:
  - Separated the optional embedding call (6 s timeout + non-blocking `fast_fingerprint()`) from `Request::Retrieve` + `context::assemble` (dedicated 12 s timeout), preventing cold `embeddinggemma-300M` startup or vault flush from cancelling lexical long-term retrieval and falling back to `retrievalMethod: "none"`.
  - Added non-blocking desktop `LocalModels::warmup()` on startup so `embeddinggemma-300M` is ready before the first turn.
- **Nickname/alias extraction (`server-rust/src/extraction-schema.json`, `server-rust/src/extraction-prompt.txt`, `server-rust/src/jobs.rs`)**:
  - Added optional `cast[].aliases` to the extraction schema and sanitizer, and instructed extraction prompts to preserve coined nicknames, codewords, and titles verbatim with their origin context.
- **Automated regression tests (`server-rust/tests/regression_long_term_nickname_recall.rs`, `server-rust/src/antigravity.rs`)**:
  - Added end-to-end Rust tests covering 90-message nickname recall in a crowded corpus with present/absent epistemic isolation and legacy 0-knowledge healing, unextracted nickname paired-turn recall inside the `target..soft` budget deadband, lexical fallback under hanging embeddings, and ACP re-delivery after >3 turns.

### ModularChat 4.3.8: Gemini Helium Token Optimization, Antigravity CLI Backend, Colab Gemma 4 Launcher & Model Catalog Cleanup — 2026-12-25

- **Gemini Helium token optimization (`server-rust/src/antigravity.rs`, `server-rust/src/generation.rs`, `server-rust/src/context.rs`, `server-rust/src/style_policy.rs`, `server-rust/src/core-prompt.example.txt`)**:
  - **ACP delta context**: on a reused `agy acp` session only changed context is sent (new memories, timeline/relations/threads, scene/time and `[Lembrete: ...]` are omitted when unchanged), tracked by `SessionContextState` (delivered line hashes capped at 512, scene/time/knowledge/NPC-set/style hashes) persisted with `#[serde(default)]` so existing session files keep loading.
  - **Closed-world knowledge compaction**: the per-character `NÃO sabe e não pode agir sobre ...` lists and the redundant user `persona` line collapse into a single one-line closed-world rule.
  - **Rolling session window**: a session rotates after `window_pairs + 8` ACP turns instead of growing without bound; `repair` mode never reuses the main session.
  - **Workspace isolation**: `agy acp` runs in `%LOCALAPPDATA%\ModularChat\antigravity-workspace` (override: `MC_ANTIGRAVITY_WORKSPACE_DIR`) with an empty `.git` boundary, so it can no longer walk up into a parent repository and load its rule files.
  - **Style repair isolation**: on Antigravity, repair only runs for hard violations (server cap, wrong language, size or extreme ratio miss), in a disposable session; the accepted text is recorded back into the main session (`record_accepted_repair`) instead of invalidating it.
  - **Token calibration**: Antigravity turns no longer record `RecordUsage`, so cumulative agent prompt tokens stop poisoning `token_calibration`.
  - **Stable `system_hash` and shorter prompt**: `style_policy::turn_instruction_stable` removes the per-turn NPC count from the system prompt (the per-turn limit stays in the `[Lembrete]` tail); the POV matrix (~1,950 → ~1,030 chars), `token_hint` and the duplicated metagaming/absence rules were condensed without losing any tested directive.
  - **`low` effort exposed and default** for Gemini Helium (`efforts: low/medium/high`, `defaultEffort: low`, `PRESET_VERSION` 14); `mergeWithDefaults` in `client/src/api.js` now also refreshes a stale cached `defaultEffort`, and the ChatView fallback switch uses `low`.
- **Antigravity CLI backend & launcher (`server-rust/src/antigravity.rs`, `server-rust/src/config.rs`, `server-rust/src/main.rs`, `start-server.ps1`, `start-server.bat`)**: Gemini Helium (`antigravity:gemini-helium`) runs through the isolated `agy acp` profile with Google login/logout options in the launcher; the server starts without a providers file when the CLI is available.
- **Remote Colab LLM (Gemma 4 31B) (`scripts/colab-gemma4.py`, `scripts/start-colab-gemma4.ps1`, `start-gemma4.bat`, `.env.example`, `client/src/components/SettingsDrawer.jsx`)**: launcher with keep-alive, status, stop and account switch, plus remote-LLM settings. The launcher no longer hardcodes personal paths: the secrets file defaults to `<data dir>\colab-llm-secrets.json` and the Colab CLI is resolved from `MC_COLAB_EXE` or `PATH`.
- **Model catalog cleanup (`server-rust/src/presets.json`, `server-rust/src/presets.rs`, `client/src/default-presets.js`)**: retired presets and routes (DeepSeek, Claude, Gemini Argon/Hydrogen, GLM) migrate old conversations to the default Helium preset while keeping a valid effort override.
- **Housekeeping**: Python bytecode caches are Git-ignored; example gateway URLs in docs and tests use `example.workers.dev`.
- **Automated regression tests**: new `server-rust/tests/antigravity_helium_cli.rs` (delta dedup, closed-world compaction, `.git` boundary, `RecordUsage` skip, isolated repair session, post-restart `session/resume`), `system_prompt_hash_stays_stable_across_npc_count_and_pov_matrix_is_compact` in `server-rust/tests/context_contracts.rs`, `tests/regression-helium-token-optimizations.test.js`, `server-rust/tests/remote_llm_colab.rs` and the Colab launcher tests. Obsolete tests tied to the old `30 pairs / 128k` context defaults and to retired routes were removed (`tests/api.test.js`, `tests/provenance-runtime.test.js` and ten Rust cases), and mock-HTTP fixtures now start with `MC_ANTIGRAVITY_DISABLED=1` so they never spawn a real `agy.exe`.

### ModularChat 4.3.7: Local Wi-Fi Stability, Stay-in-Chat Recovery, OpenAI Preset Removal & Colab Gateway Worker — 2026-12-13

- **Local Wi-Fi connection stability & hysteresis (`client/src/server-connection.js`, `client/src/api.js`)**:
  - Raised PC health-probe timeouts from `400 ms` to `1200 ms` (initial) and `2500 ms` when already connected to the PC host, eliminating false disconnects from brief Wi-Fi jitter.
  - Added 2-miss hysteresis (`pcMisses`) before dropping an active PC connection to the embedded local host or emitting `PC_CONNECTION_LOST`.
  - Stopped `navigator.connection` `change` events from immediately invalidating and aborting active PC requests; instead they schedule a gentle 500 ms probe.
  - Marked background `/api/events` SSE (`subscribeEvents`) as `passive: true` so transient background stream drops no longer call `failed(target)` or trigger `mc:pc-connection-lost`, and removed premature modal dispatch from `connectionFailed()`.
- **Keep open conversation on connection switches (`client/src/App.jsx`, `client/src/components/ChatView.jsx`)**:
  - Removed `setOpenId(null)` and `setChats([])` from the `mc:connection-change` handler so host oscillations never kick the user out of the open chat back to the chat list menu; the active chat refreshes in place and `ConnectionLossModal` closes automatically once PC connectivity recovers.
  - Updated `ChatView.load()` to ignore `STALE_CONNECTION` errors instead of marking the view offline.
- **OpenAI model preset removed (`server-rust/src/presets.json`, `server-rust/src/presets.rs`, `client/src/default-presets.js`, `client/src/api.js`)**:
  - Removed `gpt-6-2-sol` (`Gpt-sol-6.2`) from server and client default presets and retired its ID and route marks (`gpt-6.2-sol`, `gpt-sol-6.2`) so existing conversations migrate cleanly to `deepseek-v41-flash` and legacy server/cache entries stay hidden (generic OpenAI-compatible wire protocol remains intact).
- **Cloudflare Worker Colab gateway with strongly consistent Durable Object (`scripts/colab-gateway-worker.js`)**:
  - Added the Cloudflare Worker gateway using a SQLite-backed Durable Object (`UpstreamState` / `UPSTREAM_DO`) to eliminate 60-second per-PoP KV stale tunnel reads that caused HTTP 530 (Error 1033), plus `DELETE /_admin/upstream` cleanup, one automatic retry on HTTP 530 re-reading the DO, and clean JSON `503` (`COLAB_TUNNEL_530`) fallback instead of raw HTML 530.
- **Automated regression tests (`tests/regression-connection-stability-and-stay-in-chat.test.js`, `tests/regression-gpt-sol-62.test.js`, `tests/regression-colab-gateway-worker.test.js`, `tests/server-connection.test.js`, `server-rust/src/presets.rs`, `server-rust/tests/context_contracts.rs`)**:
  - Added regression coverage for 2500 ms probe / 2-miss hysteresis, gentle `navigator.connection` handling, passive SSE errors, staying in the open chat across `mc:connection-change`, OpenAI preset retirement/filtering, and Worker Durable Object 530 retry + `DELETE` clearing.

### ModularChat 4.3.6: GPT 6.2 Sol System Mode, Style-Repair Acceptance & Dialogue/Monologue Reconciliation — 2026-11-27

- **GPT 6.2 Sol `systemMode` restored to `"system"` (`server-rust/src/presets.json`)**:
  - Removed `"systemMode": "user_prefix"` from `gpt-6-2-sol`: on 9Router `CodexExecutor` (`responsesLite`), omitting `role: "system"` caused `instructions` to fall back to the built-in Codex coding-agent developer prompt, overriding story and style rules. Restoring `"system"` places ModularChat's rules directly in the Codex `developer` prompt slot.
- **Dialogue/monologue cap reconciliation for low-cast scenes (`server-rust/src/style_policy.rs`, `server-rust/src/context.rs`)**:
  - Resolved the mathematical contradiction between `monologueChars` (e.g., `300`), `dialoguePct` (e.g., `70%`), and `botChars` (`1,500`) in single-speaker scenes, which previously capped all dialogue in a 1-character reply at ≤300 chars (`~15–20%` speech) while simultaneously demanding `70%` speech.
  - Added `effective_monologue_limit` and `effective_monologue_for_text` to scale the effective per-character speech cap proportionally to the configured dialogue ratio when `speakers == 1` with `dialoguePct >= 50%` (or in `target` mode across present speakers), while keeping strict `monologueChars` enforcement in multi-speaker `maximum`-mode scenes and short replies.
  - Updated `turn_instruction_for` and the per-turn `[Lembrete: ...]` tail (`ESTILO E LIMITES OBRIGATÓRIOS: ...`) to compute active NPC count from `scene_resolution.effective_present` (excluding persona) and advertise the reconciled speech limit without telling the model to shrink dialogue below the user's configured ratio.
  - Updated `instruction_settings` so style-repair prompts only ask to condense speech when `monologueOk == false`, and explicitly direct replacing excess `*asteriscos*` narration with `"Nome: fala"` lines (or vice versa) whenever `ratioOk == false`.
- **Style-repair acceptance & server-capped recovery (`server-rust/src/style_policy.rs`, `server-rust/src/generation.rs`)**:
  - Added `style_policy::accept_repair` to accept genuine score improvements without regressing already-passing `sizeOk`/`monologueOk` checks, language compliance, or the hard character ceiling.
  - Allowed locally capped drafts (`capped` without upstream `length`/`max_tokens` exhaustion) to enter style repair and upgrade `status` to `"complete"` when the condensed repair is accepted.
- **Automated regression tests (`server-rust/src/style_policy.rs`, `server-rust/src/presets.rs`, `server-rust/tests/context_contracts.rs`)**:
  - Added `reconciles_monologue_cap_with_dialogue_ratio_in_single_speaker_scenes` and `accept_repair_keeps_real_improvements_without_regressing_passing_checks` in `style_policy.rs`, updated `gpt_sol_62_resolves_with_low_medium_high_efforts` for `"system"` mode, and expanded `gpt_sol_62_uses_system_mode_and_tail_reinforces_style_and_size` to cover both single-speaker reconciliation and multi-speaker strict limits.

### ModularChat 4.3.5: GPT 6.2 Sol Style/Size Compliance & Codex Effort Tracking — 2026-11-27

- **GPT 6.2 Sol prompt delivery & per-turn style/size reinforcement (`server-rust/src/presets.json`, `server-rust/src/context.rs`)**:
  - Switched `gpt-6-2-sol` to `systemMode: "user_prefix"` so Codex (`responsesLite`) routes do not demote style and size rules into a `developer` message under `codex_cli_rs` defaults.
  - Added compact per-turn reinforcement in the `[Lembrete: ...]` tail (`tamanho máximo até ...` / `tamanho alvo ~...`, dialogue/narration percentage split, and `monologueChars` cap), ensuring routes that strip `max_tokens` (such as `cx/gpt-6.2-sol`) receive explicit size and style constraints right before generation.
- **Codex effort tracking & route validation (`server-rust/src/router_log.rs`, `scripts/validate-routes.mjs`)**:
  - Updated `router_log::provider_effort` fallback arm to read `/reasoning/effort` when 9Router rewrites `reasoning_effort` into `reasoning.effort`.
  - Added `openai: ['reasoning_effort']` to `FAMILY_SHAPES` in `scripts/validate-routes.mjs`.
- **Automated regression tests (`server-rust/src/presets.rs`, `server-rust/src/router_log.rs`, `server-rust/tests/context_contracts.rs`)**:
  - Added regression assertions covering `gpt-6-2-sol` `user_prefix` mode, `[Lembrete:]` size/ratio/monologue formatting in `maximum` and `target` modes, and `provider_effort` parsing for `openai` Codex payloads.

### ModularChat 4.3.4: Bounded Context Window, Unprocessed Backlog Cap, Upstream Safeguards & Gpt-sol-6.2 — 2026-11-27

- **Bounded context window, unprocessed backlog cap & memory-preserving compression (`server-rust/src/context.rs`, `server-rust/src/store/context.rs`, `client/src/components/SettingsDrawer.jsx`, `client/src/locales/en.json`, `.env.example`)**:
  - Default `pair_limits` changed from `30` preferred / `20` min pairs to `15` preferred (~30 messages, aligned with `queue_episodes`) / `8` min pairs, and `pairs_to_load` no longer over-fetches 30 pairs.
  - `default_context_hard_limit` lowered from `128_000` to `32_000` tokens (target ~24k, soft ~27k; overridable via `MC_DEFAULT_CONTEXT_HARD_LIMIT` or per-chat `settings.context.hardLimit`).
  - Added `MAX_INLINE_UNPROCESSED = 2`: backlogs of >2 older unprocessed turns outside the recent window are no longer loaded from SQLite or re-injected verbatim into prompts (preserving exact `sync.lag` / `olderPending` reporting and `pendingTurnsOmitted` diagnostics) and ladder-dropped recent pairs are never re-injected via `unprocessed`.
  - Capped `[LINHA DO TEMPO ANTERIOR]` at 12 entries (8 when reduced) when `!summarized_history`, added smoother intermediate rungs to shared `history_ladder`, and prioritized condensing timeline and stepping down raw history before trimming retrieved memories.
  - Updated Context drawer UI default (`15` pairs / `~30 msgs`), lowered slider minimum from `20` to `8`, and updated guideline budget copy and English translations.
- **Upstream concurrency & memory-job safeguards (`server-rust/src/providers.rs`, `server-rust/src/generation.rs`, `server-rust/src/jobs.rs`, `server-rust/src/memory_backend.rs`, `server-rust/src/store/jobs.rs`, `server-rust/src/store/schema.sql`, `providers.example.json`)**:
  - Added per-upstream outbound concurrency limiting (`maxConcurrent` / `MC_UPSTREAM_MAX_CONCURRENT`), token-limit retry with prompt compaction in generation, and bounded memory job deferrals/cooldowns (`deferrals` column).
- **`Gpt-sol-6.2` model profile (`server-rust/src/presets.json`, `server-rust/src/presets.rs`, `client/src/default-presets.js`, `client/src/api.js`)**:
  - Added `gpt-6-2-sol` (`Gpt-sol-6.2`) preset with `low`/`medium`/`high` efforts and route normalization.
- **Prompt naturalness & Android release tooling (`server-rust/src/core-prompt.example.txt`, `server-rust/src/style_policy.rs`, `scripts/build-release-android.ps1`)**:
  - Refined anti-recap / naturalness directives in prompt templates and added `-SkipLlama` + dynamic build-tools fallback in `scripts/build-release-android.ps1`.
- **Automated regression tests (`server-rust/tests/context_contracts.rs`, `server-rust/tests/m2_concurrency_and_safeguards.rs`, `server-rust/tests/prompt_naturalness.rs`, `tests/regression-gpt-sol-62.test.js`, `tests/regression-m2-safeguards.test.js`)**:
  - Added `bounded_context_defaults_and_unprocessed_backlog_cap` plus concurrency, prompt naturalness, and `Gpt-sol-6.2` regression tests.

### ModularChat 4.3.3: Hydrogen Empty-Response Recovery, Preset Sync & Auto-Rebuild Launcher — 2026-11-12

- **Hydrogen empty-response fix & generic preset recovery (`server-rust/src/presets.rs`, `client/src/api.js`)**:
  - Conversations stored or requested as `presetId: "generic"` (or an unknown preset) with a Hydrogen or Argon route now resolve through `effective_preset` / `for_route` in `migrate`, `resolve_available`, and `request`, preserving `reasoning_effort` and the thinking token reserve (`>= 2048` on `low`) instead of omitting `reasoning_effort` and starving output tokens inside thinking.
  - `normalizeChatPreset` in `client/src/api.js` now promotes `generic` / missing presets matching Hydrogen or Argon routes to `gemini-4-hydrogen` / `gemini-4-argon-medium`.
  - `mergeWithDefaults` now accepts `{ injectMissing = true }` and `api.presets()` passes `{ injectMissing: false }`, preventing the UI from advertising presets absent from the connected server while preserving defaults for offline fallback.
  - Removed the silent `"Preset desconhecido"` fallback to `'generic'` (and local cache `presetId` spoofing) in `createChat` and `updateChat`.
- **Automatic release server rebuild on stale binary (`start-server.ps1`)**:
  - Added `Test-ServerBuildStale` so `start-server.ps1` runs `cargo build --release` whenever `server-rust/src/**`, `Cargo.toml`, `Cargo.lock`, or `.cargo/config.toml` are newer than `modularchat-server.exe`.
- **Automated regression tests (`server-rust/tests/regression_hydrogen_generic_recovery.rs`, `tests/regression-hydrogen-preset-and-no-silent-generic.test.js`)**:
  - Added Rust tests verifying `Hydrogen` recovery from `"generic"` and `low` effort token/reasoning controls.
  - Added JS tests verifying Hydrogen/Argon preset normalization, strict `api.presets()` filtering, no silent `generic` fallback in `createChat`/`updateChat`, and `Test-ServerBuildStale` detection.

### ModularChat 4.3.2: Hydrogen Profile, Gemini 3.8 Removed — 2026-11-12

- **Model profiles (`server-rust/src/presets.json`, `client/src/default-presets.js`, `client/src/api.js`)**: added the Hydrogen profile (fallback group `Hydrogen`: `ag/gemini-4-hydrogen-high`, `ag/gemini-4-hydrogen-low`; 1.0M context, 66k max output) and removed the Gemini 3.8 Flash profile.
- **Tests**: model-specific tests removed or repointed (models are modular and need no per-model tests); the remaining tests that cited Gemini 3.8 now use Hydrogen.

### ModularChat 4.3.1: Long Chats Sync Again (32 MiB Sync Limit) — 2026-11-11

- **Phone could not connect: "Delta excede 8 MiB" (`server-rust/src/store/sync.rs`, `client/src/mobile-sync.js`)**:
  - A conversation is synced whole, never split or truncated. A long chat (1311 embeddings = 5.4 MiB of base64 plus history, memories and episodes) passed the 8 MiB request/snapshot limit, so every phone connection failed with `SYNC_TOO_LARGE`.
  - `MAX_BYTES` is now 32 MiB on both sides (the `maxBytes` contract must match: update the PC server and the app together).
  - Replay answers kept per peer in the in-memory database are now also bounded by size (64 MiB per peer, newest always kept), so the larger limit cannot bring back the 1 GiB in-memory exhaustion fixed in 4.1.10.
- **Tests**: a conversation larger than the old 8 MiB limit syncs whole; replay answers bounded by bytes; page/batch splitting tests now scale with the limit.

### ModularChat 4.3.0: Duplicate Chat Opens the Copy, Pairing & Data-Loss Hardening, Keyboard Scrolling — 2026-11-10

- **New/duplicated chat kept writing into the old chat (`client/src/components/SettingsDrawer.jsx`, `client/src/App.jsx`, `client/src/api.js`)**:
  - "Duplicar personagem em conversa limpa" created the copy on the server (a new tab appeared) but only reloaded the current chat, so messages, character card and memory kept going to the original conversation. It now opens the copy (`onOpenChat`), and `api.duplicateChat` returns the normalized, cached new conversation.
- **Security (`server-rust/src/api.rs`, `server-rust/src/auth.rs`, `start-server.ps1`)**:
  - Android: `/api/pair/start` is no longer public on the embedded host, where every installed app is loopback and could fetch the pairing code and read the chats.
  - DNS rebinding: requests whose `Host` is a name other than `localhost`/an IP literal are refused unless listed in `MC_ALLOWED_HOSTS`; `start-server.ps1` adds the HTTPS gateway domain from `hosting/caddy/state.json`.
  - Pairing brute force: a code is burned after 10 wrong guesses from any source; loopback (the gateway's shared address) is no longer locked out by per-IP failures.
  - Revoking a device now ends its already-open `/api/events` stream (`{"type":"devices","revoked":id}`).
- **Data integrity (`server-rust/src/store/*`, `server-rust/src/generation.rs`, `server-rust/src/jobs.rs`)**:
  - Emptying the trash with consecutive deleted messages (P→A→B→C) relinked C to an already purged message and cut the start of the conversation; the parent is now re-read per purge.
  - The 30-day trash now actually expires (`auto_prune` calls `purge_expired`; busy chats are skipped instead of aborting the purge).
  - A vault write failure after a committed transaction no longer answers an error (clients retried and created duplicates); the flush timer keeps retrying.
  - Generations/jobs can no longer stay `running` forever: `FinishGeneration`/`FinishJob`/`DeferJob` retry transient store failures (`Store::call_retrying`) and orphaned `running` rows of a chat are interrupted when a new turn starts (`Request::RecoverConversation`).
  - A transient error in the 2-second partial checkpoint no longer truncates the reply.
- **Performance and context**: sync snapshots encode embedding BLOBs straight to base64 (no JSON node per byte); editing an old reply scopes the episode lookup to its chat; `invalidate` uses one query for the whole path (new index `ix_jobs_interaction`); the phone's compact mode aligns the retrieval window with its 6-pair history.
- **Android app**:
  - Chat: touching/scrolling the history while typing no longer closes the keyboard.
  - PC address/pairing screen: the form scrolls completely with the keyboard open (centered with auto margins instead of a `justify-center` scroller).
  - The send confirmation keeps text typed while the message was in flight; a failure clearing the send receipt no longer leaves the chat stuck busy; browser pairing keeps the token if the cache key request fails; "Sair" on the biometric lock stops the local host service.
  - Local models: nothing is downloaded automatically (only via the model manager); a stale partial chat-model download (`.part`, ~GBs from interrupted/older automatic downloads) is removed when the local host verifies its models.
- **`start-server.ps1`**: no longer kills every `modularchat-server.exe` (a `-Sandbox` start used to kill production); port checks only consider listening sockets (TIME_WAIT no longer aborts a restart).
- **Tests**: regression tests for every fix above (Rust: auth, api, persistence, sync, context, model files; JS: duplicate, trash chain, client fixes, keyboard). Model-catalog tests tied to specific volatile models (GLM, Gemini, Argon, MiniMax route/preset lists) were removed at the owner's request; generic mechanics tests remain.
- **Not changed**: retention of `sync_retained`/`sync_removed` (still grows with deletions) — pruning it on one peer changes snapshot hashes and needs a coordinated sync change.

### ModularChat 4.2.0: Robust SSE Boundary Parsing, Isolated Origin Recovery & Contract Alignment — 2026-11-10

- **Exact SSE Event Separator Slicing (`client/src/api.js`)**:
  - Fixed an issue in `readSSE` where mixed or variable CRLF line separators (`\r\n\n`, `\n\r\n`, 3 chars) were incorrectly sliced assuming fixed 4-character boundaries when leading with `\r`.
  - Replaced fixed length offset slicing with dynamic regex match length (`match.index + match[0].length`), preventing corrupt event boundaries, truncated event streams, or dropped `d` characters from subsequent `data:` lines.
- **Isolated Origin Recovery (`client/src/server-connection.js`)**:
  - Ensured that recovering operations or connections bound to a fixed origin (`wantLocal`, specific PC, or recovery target) ignores failures in background automatic target resolution.
  - Attached `.catch(() => {})` when waiting for `pending.promise`, ensuring that an in-flight server selection or network probe rejection does not derail or abort the recovery of a known local or origin target.
- **Client Bundle Update (`client/dist/index.html`)**:
  - Updated production bundle entrypoint to reference the compiled release artifact `index-Br5iegoa.js`.
- **Route Contract Test Alignment (`server-rust/tests/contracts.rs`)**:
  - Updated contract test `gemini_has_routes_per_effort_level` to match the 4.1.8 routing schema where preset `groupRoute` (`Gemini`) is placed first followed by the effort-tier routes (`ag/gemini-3.8-flash-low`, `medium`, `high`).
- **Automated Anti-Regression Tests (`tests/regression-sse-separator-and-origin-recovery.test.js`)**:
  - Added automated test asserting correct event extraction across all separator permutations (`\r\n\n`, `\n\r\n`, `\r\n\r\n`, `\n\n`).
  - Added automated test verifying that fixed-origin target acquisition succeeds even when concurrent automatic PC switching encounters an unavailable endpoint.

### ModularChat 4.1.10: In-Memory SQLite Vault Exhaustion & Sync Snapshot Bloat Fix — 2026-11-10

- **Bounded Sync Batches and Merge Checkpoints (`server-rust/src/store/sync.rs`)**:
  - Resolved `SQLite: database or disk is full` errors during phone-to-server connection and synchronization.
  - Identified root cause in SQLite's default 1 GiB in-memory database ceiling (`SQLITE_MEMDB_DEFAULT_MAXSIZE`): unbounded accumulation of full sync snapshots in `sync_batches` (replay responses) and `sync_checkpoints` (merge bases) bloated the in-memory encrypted vault to over 900 MiB.
  - Implemented `trim_sync_batches`: bounds replay answers to the newest 16 batches per peer (`KEEP_BATCHES_PER_PEER`). Older batches are safely pruned after each insert or batch recording.
  - Implemented `trim_sync_checkpoints`: bounds sync merge bases to the newest 32 checkpoints per conversation for each peer (`KEEP_CHECKPOINTS_PER_CONV`). Older checkpoints are pruned after checkpoint insertion.
- **Automated Space Reclaim and Vacuuming (`server-rust/src/store/maintenance.rs`, `server-rust/src/store/mod.rs`)**:
  - Integrated `trim_sync_batches(None)` and `trim_sync_checkpoints(None, None)` into `auto_prune` (runs on startup and during the 24-hour maintenance cycle) to clean legacy accumulated sync bloat.
  - Added `reclaim_free_space()`: automatically issues a `VACUUM` when database freelist pages exceed 32 MiB and constitute more than 25% of total page count, defragmenting and shrinking the in-memory database before writing to the vault file.
  - Reduced sample real-world vault size from ~931 MB to ~169 MB on open, restoring database head room and preventing SQLite memory exhaustion.
- **Automated Anti-Regression Tests (`server-rust/src/store/sync.rs`)**:
  - Added unit test `sync_replay_answers_and_checkpoints_stay_bounded_per_peer` verifying peer-isolated and global retention boundaries for batches and checkpoints.
  - Added unit test `pruning_sync_garbage_shrinks_the_database` validating that pruning large sync batches triggers space reclaim and dramatically reduces SQLite page count.

### ModularChat 4.1.9: Disconnect-During-Send Synchronization & Stream Resumption Fix — 2026-11-10

- **Resilient PC Connection on In-Flight Generations (`client/src/server-connection.js`)**:
  - Fixed a critical regression where closing or disconnecting the mobile app while a message was generating on the PC trapped the app on the Android local host upon reopening.
  - `server-connection.js` now persists the active target kind (`mc.active_kind`) so that when the app reopens after being closed, `wasPc` is properly identified.
  - When the PC server is reachable but temporarily busy generating (`failure.code === 'BUSY'`), `resolveTarget()` keeps the PC connection active and schedules a 10-second sync retry instead of discarding the PC and falling back to the Android embedded host.
  - Fixed `onStatus` reporting to correctly attribute the `BUSY` status to the PC server (`kind: 'pc'`), preventing false local errors and allowing `ChatView` to remain connected to the PC stream.
- **Authoritative Operation Recovery & Ambiguous Write Prevention (`server-rust/src/api.rs`, `server-rust/src/store/mod.rs`, `server-rust/src/generation.rs`, `client/src/api.js`, `client/src/components/ChatView.jsx`)**:
  - Implemented the `GET /api/chats/:id/operations/:op_id` endpoint on the server, allowing the client to deterministically check whether an in-flight operation with a given `opId` was received, is currently running, or already completed.
  - Updated `Generation::info()` to include `opId` in generation snapshots, enabling strict client-side validation against pending operation receipts.
  - Extended `store.call(Request::GenerationByOp)` to check both the `generations` table and the `operations` table, properly returning completed non-streaming edits and finished turns.
  - Updated `client/src/api.js:queryOperation` to query `/api/chats/:id/operations/:op_id`, eliminating false `AMBIGUOUS_WRITE` (409) errors when the server has already finalized the turn.
  - Registered `OPERATION_NOT_FOUND` in `staleReceiptError` so that if a message never reached the server before the disconnect, the orphan receipt is discarded cleanly and the composer unlocked without requiring manual cache resets.
  - In `ChatView.jsx`, `load(pending)` on mount and `resume` now passes the pending operation receipt, ensuring chat state is reconciled against the origin server where the message was dispatched.
  - If an operation finished while the client was offline, `recoverPending` reloads the completed conversation from origin and clears the pending receipt cleanly.
- **Automated Anti-Regression Tests (`tests/regression-disconnect-sync-resumption.test.js`, `server-rust/tests/regression_operations_resumption.rs`)**:
  - Added comprehensive automated Node tests covering PC connection preservation on `BUSY` restart, operation query by `opId`, and stale receipt cleanup for missing operations.
  - Added Rust integration tests validating `GenerationByOp` behavior for active, completed, and non-existent operation records.

### ModularChat 4.1.8: Instant Preset Fallback, Fluid Drawer Staircase Submenus and Argon Profile Fix — 2026-11-10

- **Argon Profile Routing and Selection Fix (`server-rust/src/presets.rs`, `server-rust/src/presets.json`)**:
  - Eliminated the HTTP 400 "Route unavailable or disabled" error when selecting the Argon model (`gemini-4-argon-medium`).
  - Added `ag/gemini-4-argon-medium` to `unlistedRoutes` guaranteeing continuous availability of active model routes even without explicit advertisement in the catalog.
  - Generalized insertion of `groupRoute` at the top of the list for all presets with active routes.
  - Expanded regex match patterns to cover prefix and slug variations (`(^|/)argon($|-)`).
  - Recompiled and deployed Windows server release binary and Android ARM64 native library with direct update via ADB.
  - Created automated Rust regression test (`server-rust/tests/regression_argon_routes.rs`) and extended Node test (`tests/regression-argon-and-simplified-model-ui.test.js`).
- **Automatic Background Server Cleanup on Launch (`start-server.bat`, `start-server.ps1`)**:
  - `start-server.bat` now executes `taskkill /f /im modularchat-server.exe` at the very beginning to immediately terminate any zombie or prior background instances before opening the menu or starting the server.
  - `start-server.ps1` proactively terminates any running `modularchat-server.exe` process (listening on the port, referenced in vault locks, or active in the OS) and cleans up stale `modularchat.db.vault.lock` files.
  - Added automated anti-regression validations in `tests/start-server-9router.ps1`.
- **Infinite Loading Fix in "Model and effort" (`client/src/provider-catalog.js`, `client/src/components/SettingsDrawer.jsx`, `client/src/components/ChatView.jsx`)**:
  - Fixed an issue where the "Model and effort" drawer tab was stuck indefinitely displaying "Loading presets from active server...".
  - `ModelPage` and `SettingsDrawer` now use `effectivePresets` with immediate fallback to default presets (`DEFAULT_PRESETS`), ensuring instant list display while remote catalog loads.
  - Preset state in `ChatView` is now pre-populated with client defaults instead of `null`.
  - `watchProviderCatalog` no longer clears cached presets when connection snapshots transition during device bootstrap, and immediately falls back to cache on network failures or timeouts.
- **Staircase Animation and Subpage Structural Layout Fix (`client/src/components/SettingsDrawer.jsx`)**:
  - Fixed visual layout distortion where the drawer menu broke layout when retracted while subpages (like "Model and effort") were open.
  - `SubPage` now renders directly inside `.mc-drawer-main-scroller` within a unified `StairList`, eliminating the intermediate flex wrapper that caused horizontal blowout when the scroller received `.mc-stair-free`.
  - Subpage header and footer integrated as legitimate `StairList` items (with `mc-stair` classes and `sticky top-0 z-20` header), enabling continuous staircase transitions identical to the main drawer menu.
  - Added automatic stagger motion chain release (`stagger.release()`) on page navigation to dynamically gather newly visible DOM nodes.
- **Automated Anti-Regression Validation (`tests/regression-model-presets-fallback-and-drawer-staircase.test.js`)**:
  - Created automated tests covering empty/null preset fallback, `watchProviderCatalog` resilience across connection snapshot transitions, direct `.mc-drawer-main-scroller` rendering, and header inclusion in `StairList`.

### ModularChat 4.1.7: Perfil Argon, Modo Pensamento Profundo e Simplificação de Modelos — 2026-11-10

- **Perfil Argon (`server-rust/src/presets.json`, `client/src/default-presets.js`, `client/src/api.js`)**:
  - Adicionado o perfil oficial "Argon" (`ag/gemini-4-argon-medium` e grupo fallback `Argon`).
  - Configurado com context window de 1.0M (1.000.000 tokens), teto de saída de 262k (262.144 tokens), suporte multimodal e raciocínio.
  - Fixado exclusivamente com nível de esforço `low` (`efforts: ["low"]`, `defaultEffort: "low"`), respeitando a diretriz de baixo esforço.
  - Removido o filtro restritivo de exclusão do Argon em `RETIRED_ROUTE_MARKS` no Rust, permitindo a seleção normal do perfil e de suas rotas.
- **Simplificação da Interface de Modelos (`client/src/components/SettingsDrawer.jsx`, `client/src/locales/en.json`)**:
  - Removida a seleção visual de rotas/endpoints do Gemini 3.8 Flash e dos demais modelos, deixando o painel limpo e intuitivo para o usuário.
  - Mantidos apenas o toggle de **Modo pensamento profundo** e a seleção de **Nível de esforço** (`low`, `medium`, `high`).
  - Habilitado o controle de ligar/desligar Modo Pensamento Profundo no Gemini 3.8 Flash (`thinkingCanDisable: true`), permitindo ao usuário alternar o raciocínio facilmente.
  - O chaveamento de sub-rotas por nível de esforço continua sendo resolvido automaticamente nos bastidores sem expor detalhes técnicos de backend.
- **Testes de Regressão Automatizados (`tests/regression-argon-and-simplified-model-ui.test.js`, `tests/default-presets.test.js`, `server-rust/tests/regression_send_and_memory.rs`)**:
  - Criado teste automatizado cobrindo o perfil Argon, esforço low exclusivo, suporte ao toggle de pensamento profundo e ausência de seletores visuais de rotas.
  - Atualizados testes de regressão Rust e JS para validar a inclusão e resolução do perfil Argon.
- Corrigido bloqueio da fila de memória durante consultas periódicas de sincronização: `GET /api/sync/status` apenas observa o estado e não cancela inferências em andamento. Transferências em `/api/sync/delta` mantêm a pausa de segurança e o bloqueio de conversas ocupadas.
- A conexão inicial/reconexão do Android solicita `pauseMemory=1` para sincronizar sem ficar presa em `BUSY` de memória; a pausa só ocorre após autenticação, devolve a tentativa interrompida e nunca interrompe uma geração do usuário. Consultas periódicas continuam passivas.
- Adicionados testes de regressão para consulta passiva, conexão durante extração de memória e proteção de gerações do usuário.

### ModularChat 4.1.6: catálogo narrativo e memória exclusivamente local — 2026-11-08

- Removidos Gemma 4, MiniMax, Nemotron 3.5 Super e Muse Spark do seletor narrativo “Modelo e esforço”, incluindo catálogos em cache e rotas genéricas anunciadas pelo servidor.
- Preservados os contratos históricos das conversas, suas mensagens e os modelos locais de memória: Nemotron 3.5 Bolt E4B Q4_K_M e embeddinggemma. O Bolt não é uma opção narrativa do 9Router; os perfis locais do Android também não são exibidos em “Modelo e esforço”.
- Corrigida a reconciliação final dos cofres: comparação por hash completo com embeddings compatíveis e por contentHash quando incompatíveis; a promoção ao PC continua exigindo convergência.
- Memória em modo local não troca automaticamente para 9Router/API. Ausência de modelo local adia jobs sem consumir tentativas; modo API exige consentimento e destino explícitos. JSON incompleto não é aceito como extração válida.
- Corrigida a escolha de npm/npx no pipeline Android quando existem múltiplas instalações no PATH, preservando assinatura e dados durante atualização.
- Ajustados os testes existentes do catálogo e mantidos os testes de sincronização, política de memória e launcher adicionados durante as correções anteriores.

### ModularChat 4.1.5: Android Vault Reopening, Keystore JNI Resilience & Desktop Loopback Memory Extraction — 2026-11-08

- **Vault Lock Reopen & Android Keystore Resilience (`server-rust/src/privacy.rs`, `server-rust/src/android_jni.rs`, `client/android/app/src/main/java/io/github/modularchat/pierogiedition/NativeVaultKey.java`)**:
  - Fixed issue where reopening the mobile app caused a 409 "O cofre já está aberto por outro servidor" error due to checking whether the dead previous PID (or own current PID when kept in cache) was active. On Android, kernel file locks exclusively guard vault access and untrusted_app SELinux denials no longer misclassify dead processes as active writers.
  - Enhanced `NativeVaultKey.java` to safeguard key retrieval from Android KeyStore against null aliases and added verbose error logging to logcat via JNI.
- **Client Model Manager Download Status (`client/src/components/ModelManager.jsx`, `tests/autohost-ui.test.js`)**:
  - Fixed issue where un-downloaded models with phase "pending" were misclassified as active downloads, incorrectly showing "Baixando" and a progress bar in the mobile UI.
  - Added anti-regression test `ModelManager: modelos ausentes ou com phase pending não exibem badge baixando`.
- **Desktop Memory Backend Loopback Prioritization & Queue Recovery (`server-rust/src/memory_backend.rs`, `server-rust/src/jobs.rs`, `server-rust/src/store/mod.rs`)**:
  - Resolved issue where memory extraction jobs were blocked and deferred indefinitely because the default loopback route selected `Deepseek`, which failed with HTTP 429/402 on OpenRouter due to insufficient credit headroom with 3200 requested max tokens.
  - Prioritized fast, free loopback candidates (`Nemotron`, `Gemini`) on 9Router and expanded quota/credit error reclassification.
  - Re-budgeted extraction headroom to accommodate reasoning tokens without exceeding credit limits, and enabled partial valid JSON recovery on length finish reasons.
  - Enhanced `RequeueJobs` to automatically unstick deferred jobs on server launch.
- **Anti-Regression Test Suite (`server-rust/tests/regression_desktop_memory_fallback.rs`)**:
  - Added unit test `test_regression_loopback_prefers_nemotron_over_deepseek` verifying loopback candidate resolution order.
  - Added unit test `test_regression_openrouter_credits_error_handling_and_requeue` verifying credit error handling and startup queue recovery.

### ModularChat 4.1.4: NVIDIA Nemotron 3.5 Bolt E4B 4GB Local Memory Model Migration — 2026-10-23

- **NVIDIA Nemotron 3.5 Bolt E4B 4GB Official Pin (`server-rust/src/local/model_files.rs`, `server-rust/src/local.rs`)**:
  - Migrated the default pinned local memory model to NVIDIA's newly released `nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-4GB` in medium quantization (`Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf`, 6.18 GB).
  - Pinned exact revision `4008514238a0b4ae17af3988818f75bf084541a5` and SHA-256 `5442bfb3b1384ff3774c9989e9457dad81bbb5830fbcf96adfdde40078831d5a`.
  - Updated desktop `LOCAL_CHAT_MODEL` fallback search list to prioritize `Nemotron-3.5-Bolt-E4B-Q4_K_M.gguf`.
- **Client Curated Models & Model Manager (`client/src/huggingface.js`, `client/src/components/ModelManager.jsx`, `client/dist/`)**:
  - Updated curated model list to feature Nemotron 3.5 Bolt E4B 4GB as the recommended official chat model for local execution and memory extraction.
  - Rebuilt production client assets (`client/dist`).
- **Route Presets & Diagnostics (`server-rust/src/presets.json`, `server-rust/src/providers.rs`)**:
  - Updated `mobile-local` preset label to `Nemotron 3.5 Bolt E4B (local no celular)`.
  - Updated local diagnostic route to report `model: "Nemotron-3.5-Bolt-E4B-4GB"`.
- **Anti-Regression Test Suite (`server-rust/src/local/mobile_tests.rs`)**:
  - Updated pin verification test assertions for the 6.18 GB medium GGUF file.
  - Added new regression test `regression_nemotron_35_bolt_pin_and_diagnostic` validating model pin metadata, Hugging Face resolve URL, and local diagnostic reporting.

### ModularChat 4.1.3: Sonnet Multilingual Token Budget & Sentence Trimming, GLM 5.3 & 5.2 Direct Routes, MiniMax Resilience & Route Validator — 2026-10-23

- **Sonnet Thinking-Disabled Multilingual Token Headroom (`server-rust/src/presets.rs`)**:
  - Resolved issue where Claude Sonnet truncated Portuguese replies and reported token limit errors (`"limite de tokens atingido"`) when reasoning was toggled off (`thinkingEnabled: false`).
  - Added dedicated multilingual token headroom (`480 + ((hard - 1200) * 4).div_ceil(5)`) for larger character targets without reasoning, preventing provider-side `max_tokens` cutoffs while strictly preserving baseline unit contracts for standard targets and thinking-enabled runs.
- **Provider-Length Sentence Trimming Protection (`server-rust/src/generation.rs`)**:
  - Extended sentence boundary trimmer to trigger whenever upstream reports finish reason `"length"` or `"max_tokens"`, ensuring replies cut by token ceilings never end in half-sentences, severed words, or dangling dialogue tags.
- **GLM 5.3 & 5.2 Direct Routes and Catalog Exposure (`server-rust/src/presets.json`, `client/src/default-presets.js`, `client/src/api.js`)**:
  - Expanded `glm-52` regex matcher to `glm-5\.[23](?:[^0-9]|$)` to discover both 5.2 and 5.3 models while rejecting arbitrary subversions to `generic`.
  - Added `openrouter/z-ai/glm-5.3-flash`, `openrouter/z-ai/glm-5.2`, and `oc/glm-5.3-flash-free` to `preferredRoutes` and `unlistedRoutes`, guaranteeing GLM 5.3 and working GLM 5.2 appear in the model selection drawer even when unlisted by upstream `/v1/models`.
  - Updated 9Router GLM combo to route to working OpenRouter endpoints with automatic fallback.
- **MiniMax & Provider Route Resiliency (`scripts/validate-routes.mjs`, `%APPDATA%\9router\db\data.sqlite`)**:
  - Replaced deprecated `oc/minimax-m3.1-flash-free` in 9Router `MiniMaxM3.1` combo with verified `openrouter/minimax/minimax-m3.1-flash` and `openrouter/minimax/minimax-01`.
  - Added `nemotron`, `minimax`, and `gemma` families to route validator `FAMILY_SHAPES` with safe fallback for shape execution.
- **Automated Anti-Regression Suites**:
  - Added `server-rust/tests/regression_sonnet_glm_routes.rs` covering Sonnet multilingual token headroom, sentence boundary trimming on length cutoff, GLM 5.3 route matching, catalog discovery, and generic boundary isolation.
  - Added GLM 5.3 and 5.2 route validation assertions to `tests/default-presets.test.js`.

### ModularChat 4.0.3: GLM Dual Routes, Muse Spark 64k Context, Reasoning Toggle Filtering & Dynamic Scroll Indicator — 2026-10-22

- **GLM Preset Dual Route Exposure (`server-rust/src/presets.json`, `server-rust/src/presets.rs`, `client/src/api.js`, `client/src/default-presets.js`)**:
  - Configured both active routes (`GLM` group route and `cbai/glm-5.2`) for preset `glm-52`, placing `groupRoute` at index 0.
  - Preserved user-selected reasoning effort when switching between GLM routes.
  - Added automated anti-regression suites `server-rust/tests/regression_glm_routes.rs` (7 tests) and `tests/regression-glm-routes.test.js` (6 tests).
- **Muse Spark Large Payload & High-Capacity Context Resilience (`server-rust/src/context.rs`, `server-rust/src/rules.rs`, `server-rust/src/store/turns.rs`, `server-rust/src/generation.rs`, `client/src/components/ChatView.jsx`)**:
  - Extended input character limit for Muse Spark from 6,000 to 64,000 in both frontend compositor/edit sheets and backend turn validation without HTTP 422 rejections.
  - Removed static 128k token clamp in context assembly, dynamically scaling up to 1M tokens.
  - Added adaptive history pruning, max token clamping, and automatic route fallback on upstream 402/413/503 errors.
  - Added automated anti-regression suite `server-rust/tests/regression_muse_large_context.rs` (4 tests).
- **Reasoning Toggle Conditional Restriction (`server-rust/src/presets.json`, `client/src/components/SettingsDrawer.jsx`)**:
  - Removed erroneous `thinkingCanDisable: true` from `mobile-local` preset.
  - Implemented `isReasoningModel(preset)` to strictly hide deep thinking controls and disclaimers on non-reasoning models (`mobile-local`, `generic`).
  - Added automated anti-regression suites `tests/regression-reasoning-toggle.test.js` (5 tests) and updated `server-rust/tests/thinking_controls.rs`.
- **Dynamic Scroll-to-Bottom Arrow Behavior (`client/src/components/ChatView.jsx`)**:
  - Fixed persistent scroll-down arrow by binding visibility strictly to `!stuck` with 16px subpixel tolerance (`isAtBottom`).
  - Automatically resets `newContent` on scroll-to-end, immediately re-shows arrow when scrolling up, and smoothly scrolls and hides upon clicking.
  - Added automated anti-regression suite `tests/regression-scroll-indicator.test.js` (12 tests).

### ModularChat 4.0.2: Pairing Code Window Extension, Number Coercion & Connection Resilience — 2026-10-22

- **Pairing Code Window Extension (`server-rust/src/auth.rs`, `server-rust/src/main.rs`, `client/src/components/HomeDrawer.jsx`, `client/src/components/GlobalSettings.jsx`, `client/src/components/ServerSetup.jsx`)**:
  - Increased pairing code time-to-live (TTL) from 300 seconds (5 minutes) to 900 seconds (15 minutes), resolving issues where boot-time generated codes expired before users finished entering network settings on mobile.
  - Updated server startup banner, web UI, and mobile client labels to reflect the 15-minute window (`(15 min)`).
  - Maintained code renewal behavior on PC reopening while ensuring new codes receive the full 15-minute duration.
- **Robust Code Input Coercion & Differentiated Diagnostic Errors (`server-rust/src/auth.rs`)**:
  - Enabled safe coercion for both string and numeric JSON payloads (`{ code: 123456 }` formats cleanly to 6-digit zero-padded string).
  - Replaced ambiguous generic error (`"Código inválido ou expirado."`) with differentiated status messages: `"Código incorreto. Confira os 6 dígitos."`, `"Código expirado. Gere um novo código no PC."`, and `"Nenhum código ativo no momento. Gere um novo código no PC."`.
  - Automatically clears failed IP attempt history upon successful pairing to prevent accidental rate limit lockouts.
- **Client Synchronization Retry Protection (`client/src/components/ServerSetup.jsx`)**:
  - Preserved `pairedPc` credential mapping when post-pairing synchronization encounters temporary network or auth race conditions, allowing users to retry connection without falsely re-submitting the consumed pairing code.
- **Anti-Regression Verification**:
  - Added automated unit tests in `server-rust/src/auth.rs` verifying 15-minute survival past 300 seconds, number input coercion, and differentiated error messages. All 340+ tests passing 100%.

### ModularChat 4.0.1: Gemma 4 Model Integration & Mobile Chat Catalog Fix — 2026-10-21

- **Gemma 4 Preset & Route Discovery (`server-rust/src/presets.json`, `client/src/default-presets.js`, `client/src/api.js`)**:
  - Registered `gemma-4` preset with 9Router combo fallback route `Gemma4` and upstream route `openrouter/google/gemma-4-31b-it:free`.
  - Added `gemma-4` to `PUBLIC_PRESETS` in `client/src/api.js` and `DEFAULT_PRESETS` in `client/src/default-presets.js`, ensuring Gemma 4 is properly exposed in the in-chat model picker.
  - Implemented automatic route normalization in `normalizeChatPreset` for `Gemma4` and `openrouter/google/gemma-4-31b-it:free` without conflicting with local embedding models (`embeddinggemma`).
  - Added automated anti-regression test suite `tests/regression-gemma-4.test.js` and extended `tests/default-presets.test.js` and `server-rust/tests/multiagent_rp_config.rs`.
- **Unrestricted Safety Wire Compliance & Upstream Schema Protection (`server-rust/src/generation.rs`, `server-rust/src/presets.rs`, `server-rust/src/providers.rs`, `server-rust/tests/unrestricted_safety.rs`)**:
  - Removed injection of `safetySettings` and `safety_settings` into outgoing wire requests across all providers, resolving upstream rejection (`{"error": {"type": "invalid_request_error"}}`) from OpenAI-compatible endpoints (DeepSeek, Claude, GLM, 9Router, OpenRouter).
  - Preserved internal `unrestrictedSafety` metadata within `plan.controls` while strictly scrubbing wire request bodies so models run unconstrained without triggering schema validation errors.

### ModularChat 4.0.0: Redesigned Memory Architecture, Epistemic Scene Isolation & POV Disambiguation — 2026-10-21

- **Epistemic Scene Presence Tracking & Anti-Metagaming Engine (`server-rust/src/context.rs`, `server-rust/src/jobs.rs`, `server-rust/src/store/context.rs`, `server-rust/src/store/memory.rs`)**:
  - Implemented dynamic per-turn presence tracking and annotation across conversation history so absent characters never receive contextual disclosure of dialogue or events outside their presence.
  - Added deterministic N-1 scene cache invalidation on explicit movement/location transitions, completely eliminating ghost characters lingering across room boundaries.
  - Added spatial boundary and idiomatic phrase masking in Portuguese (e.g., preventing figurative expressions like "entra em pânico" or "sai do sério" from falsely triggering scene transitions).
  - Enforced deterministic witness validation in memory events: absent personas and NPCs are strictly excluded from witnessed fact creation unless explicitly informed in scene.
- **Entity Possession & Kinship Disambiguation with 4-Level POV Matrix (`server-rust/src/context.rs`, `server-rust/src/extraction-schema.json`, `server-rust/src/extraction-prompt.txt`, `server-rust/src/jobs.rs`, `server-rust/src/store/memory.rs`)**:
  - Excised the toxic negative tail directive `(trate como 'sua mãe/família', nunca como 'minha')` that inverted pronouns across multi-NPC dialogue.
  - Integrated the formal 4-level Point-of-View (POV) perspective matrix:
    1. *Level 1 (Narration & Actions)*: strict 3rd-person nominative with explicit character names ("a mãe de Alex", "o carro de Lia").
    2. *Level 2 (NPC to Player)*: 2nd-person for user's belongings ("sua mãe") and 1st-person for speaker's own family ("minha mãe").
    3. *Level 3 (Inter-NPC Dialogue / Choral)*: mandatory 3rd-person nominative ("a mãe de Alex") when speaking to other NPCs, never "sua mãe".
    4. *Level 4 (Speaker Self-Reference)*: exclusive 1st-person ownership without cross-entity possession bleed.
  - Extended extraction schema and prompt with first-class `KINSHIP` (with reciprocal inverse derivation like parent_of <-> child_of) and `POSSESSION`/`INVENTORY` classes.
- **Token-Aware Adaptive History Ladder & Narrative Cohesion (`server-rust/src/context.rs`, `server-rust/src/jobs.rs`)**:
  - Redesigned adaptive history ladder: retains the user's full preferred history (up to 30 pairs) under normal token budgets without premature compression to 16/8 pairs, stepping down only when approaching softLimit (110k tokens).
  - Aligned RAG memory retrieval window symmetrically with the active dialogue ladder, eliminating dead-zone gaps.
  - Introduced rich 5-dimension episodic compression prompt in `jobs.rs` capturing persona emotional subtext, boundary anchors, transition continuity, and nominative 3rd-person perspective with single-bullet formatting.
- **Character Card Preservation, Cast Heuristics & Model Pacing Harmonization (`server-rust/src/context.rs`, `server-rust/src/cast.rs`, `server-rust/src/style_policy.rs`, `server-rust/src/api.rs`)**:
  - Replaced destructive `{{char}}` substitution with `resolve_char_replacement`, anchoring character cards to canonical names or singular descriptors rather than corrupting fields with "o narrador e os personagens".
  - Updated `cast::from_card` to recognize single-word character names ("Elena", "Mira", "Kael") under section headers (`words >= 1`).
  - Harmonized `turn_instruction` in `style_policy.rs` with core prompt guidelines, unfreezing Claude Sonnet and allowing natural choral banter, apartes, and cross-interactions among multiple NPCs.
  - Added prominent `[DIRETRIZES GLOBAIS DE PERSONALIZAÇÃO DO CHAT]` header and bidirectional tail anchor to ensure global customization text is actively respected across long contexts.
  - Hardened sidecar `character.txt` synchronization in `api.rs` with strict symlink and hardlink rejection.
- **Comprehensive Anti-Regression Test Coverage**:
  - Added 42 new automated unit, integration, and adversarial probe tests across `server-rust/tests/adversarial_presence_probes.rs`, `adversarial_entity_disambiguation_probes.rs`, `adversarial_memory_cohesion_probes.rs`, `adversarial_m4_probes.rs`, and benchmark suites `adversarial_challenger_m2_2_perf.rs` and `adversarial_challenger_m3_2_perf.rs`.
  - Workspace test suite: 100% passing (342 tests, 0 failures).

### ModularChat 3.6.0: Optional Mobile AI Model Downloads with Live Hugging Face Integration — 2026-10-21

- **First-Boot Non-Intrusive Model Activation & AutoHost Status Dot (`server-rust/src/local/mobile.rs`, `server-rust/src/local/model_files.rs`, `client/src/glass.css`, `client/src/components/ChatList.jsx`, `client/src/components/ChatView.jsx`, `client/src/components/AutoHostStatus.jsx`)**:
  - `Mobile::activate()` now executes non-intrusive local verification (`verify_existing`) instead of automatic provisioning, guaranteeing that conversational models and embeddings libraries are never automatically downloaded on first launch or local host activation.
  - Top-bar indicator dot (`.mc-bar-dot`) is now strictly green (`.mc-on`) when connected to the PC host, and warm amber/yellow (`.mc-local`) when running standalone in AutoHost mode.
  - Suppressed idle download progress bars in `AutoHostStatus.jsx` when downloads are not actively in-flight (`downloading`/`verifying`).
  - Added anti-regression test `activate_does_not_automatically_download_models` in `server-rust/src/local/mobile_tests.rs`.
- **Optional Model Downloads in Android Home Drawer (`client/src/components/HomeDrawer.jsx`, `client/src/components/ModelManager.jsx`)**:
  - Integrated "Modelos de IA" (`opcional · Hugging Face`) into the main side drawer with native liquid-glass subpage navigation.
  - Made local model downloading explicitly optional, clarifying that the application functions normally with cloud API providers (DeepSeek, 9Router, OpenRouter).
  - Provided separate cards for downloaded and active models (`✓ Ativo` badge) versus available models, showing language support, format tags, precision and speed meters with pink gradient fills, download progress bars, and model deletion with confirmation.
- **Direct Hugging Face API Integration (`client/src/huggingface.js`)**:
  - Added live querying against Hugging Face API (`https://huggingface.co/api/models`) filtered for GGUF model formats, with real-time search, category filtering (All, Chat, Memory), and offline curated catalog fallback.
  - Implemented automatic metric estimation (precision, speed) based on model parameter architecture and tags.
- **On-Demand Local Model Download & Deletion Endpoints (`server-rust/src/api.rs`, `server-rust/src/local/mobile.rs`, `server-rust/src/local/model_files.rs`, `server-rust/src/local.rs`)**:
  - Added `POST /api/local/models/download` to provision chat or embedding models on demand without forcing full bundles.
  - Added `POST/DELETE /api/local/models/delete` and `DELETE /api/local/models/:kind` with safe subprocess shutdown, disk file deletion, and digest cache invalidation to free mobile storage.
  - Added client bindings `api.downloadLocalModel` and `api.deleteLocalModel`.
- **Anti-Regression Test Coverage (`server-rust/src/local/mobile_tests.rs`, `tests/huggingface-models.test.js`)**:
  - Added Rust integration test `android_local_api_model_download_and_delete` verifying single-model download, query/path-based deletion, and input validation.
  - Added JavaScript unit test suite `tests/huggingface-models.test.js` covering byte formatting, rating estimation, repository name sanitation, and API failure fallbacks.

### ModularChat 3.5.10: Structured Format Caching, Level 0 Budget Calibration & Job Recovery — 2026-10-21

- **Structured Format Negotiation Caching (`server-rust/src/providers.rs`, `server-rust/src/memory_backend.rs`)**:
  - Added thread-safe `format_cache` in `RuntimeProviders` to retain provider and model structured response capability (`json_object` vs `json_schema`).
  - Negotiates format on the first extraction request and caches the winning capability in memory; subsequent memory extractions and reviews immediately use the supported format without triggering upstream HTTP 400 errors, eliminating redundant round-trip latencies and `fallback=1` warnings.
- **Level 0 Token Budget & Chunk Calibration (`server-rust/src/jobs.rs`, `server-rust/src/memory_backend.rs`)**:
  - Calibrated level 0 chunk input limit from 5,000 to 4,000 characters and increased output token allocation from 2,200 to 3,200 tokens (preventing `finish_reason: "length"` cutoffs on narrative-rich turns that triggered 502 incomplete errors).
  - Raised default memory API `max_tokens` ceiling from 3,000 to 3,500.
  - Desktop loopback model fallback now defaults to 9Router's resilient `Deepseek` multi-provider combo route rather than single free-tier endpoints (`oc/deepseek-v4.1-flash-free`).
- **Automatic Recovery of Stalled Memory Extraction Jobs (`server-rust/src/store/mod.rs`)**:
  - Extended startup `Request::RequeueJobs` to reset failed jobs caused by `%response_format%`, `%schema%`, `%incompleto%`, or `%502%`, automatically recovering and processing stalled historical turns on server launch.
- **Anti-Regression Coverage (`server-rust/tests/regression_desktop_memory_fallback.rs`)**:
  - Added automated end-to-end regression `regression_desktop_format_cache_and_requeue` verifying:
    1. First call negotiates from `json_schema` to `json_object` with local schema preservation.
    2. Format is cached in `RuntimeProviders`.
    3. Second call directly issues `json_object` with zero rejected requests.
    4. Failed memory extraction jobs with schema/format errors are automatically requeued and claimed on server startup.
  - Rust test suite: 100% passed (65 unit tests, 35 sync contracts, 7 safety, 3 thinking, 3 runner stop, 3 desktop memory regressions). Full JS/client test suite passed.

### ModularChat 3.5.0: Secondary Unique Key Convergence in Sync — 2026-10-20

- **Duplicate Logical Rows No Longer Break the Sync (`server-rust/src/store/sync.rs`)**:
  - Fixed the 409 `Colisão de IDs/chaves únicas.` that blocked the Android connection when both devices had created the same logical row with different ids (cast character by `(conv_id, name_key)`, message part by `(interaction_id, idx)` or generation by `(conv_id, op_id)`).
  - The merge now keeps one row per secondary unique key: the oldest record keeps the identity, the newest contributes the content and the replaced row only fills what the winner left empty (aliases are unioned and the confirmation flag is preserved).
  - A row that both sides changed since the last common ancestor is now converged by the same deterministic rule (newest content, immutable identity) instead of being refused as a generic divergence, so the phone and the PC reach the same record.
  - The references of the replaced row (version, generation and operation) follow the surviving row, so no message, memory or checkpoint is lost.
  - The destination releases the key its own stale row still holds before applying the peer row; a row of another conversation that owns the key is refused by name.
  - Two rows that disagree about what the character is (`kind`) cannot be joined without changing who the user is: the batch is refused with the named reason `UNIQUE_KEY_CONFLICT:characters:<conv_id>:<name_key>` and nothing is overwritten.
- **MiniMax Memory Extraction Compatibility (`server-rust/src/memory_backend.rs`)**:
  - Include the complete JSON schema in the model instructions from the first request: some providers accept `json_schema` but ignore it. Local schema validation, consent, destination, token budgets and the 1 MiB response bound remain enforced.
  - Negotiate only explicit capability rejections on the same model/provider: unsupported structured formats, mandatory reasoning, and a provider's pre-generation compound-schema rejection wrapped in an HTTP 200 error envelope. No replay on timeout, partial response, generic HTTP 400, rate limit or server error.
  - When reasoning is mandatory, use low effort within the existing output budget so thinking does not exhaust all tokens before the JSON. Do not persist upstream error bodies or conversation content in diagnostic logs.
- **Anti-Regression Coverage**:
  - Sync regressions cover duplicate logical characters, destination key replacement and named conflicts for incompatible character kinds.
  - Memory regressions reproduce format negotiation, ignored schemas, wrapped schema rejection and mandatory reasoning; both new regressions fail against the previous implementation and pass with the fix. Existing rejection/no-rerouting contracts remain green.
  - Rust suite: **273 passed**, 5 explicitly ignored, 0 failed (`sync_contracts` 35 passed). JavaScript suite: **347 passed**, 3 explicitly skipped, 0 failed. Web and signed Android builds passed.
- **Real-Device Synthetic Bench and Release Gate**:
  - In the isolated Android measurement package, 16 MiniMax turns completed with the final PC runtime. Three additional concurrent chats completed 14 requests, including an idempotent replay without a duplicate turn. Earlier diagnostic turns are not counted in these final-run totals.
  - The four test conversations drained to zero pending/failed jobs and zero processing lag: 72 visible memories and 5 episodes. All 23 soak health samples passed; this is bounded test evidence, not a guarantee of unlimited stability or model accuracy.
  - Android and PC manifests matched for all four conversations after a server restart. A synthetic same-name character collision converged; an Android write made while the PC was stopped arrived after reconnect. Encrypted vault integrity passed. The isolated device bench used an ADB USB tunnel, not a LAN/firewall validation.
  - Signed ARM64 APK `versionName 3.5.0 / versionCode 90`, SHA-256 `617ABA21B2BD035EFC156A9E3E7B6EC428BE157094AFCA735250E6FACB614AA4`, installed with `adb install -r`, preserving existing application data and signing identity.
  - The PC runs binary SHA-256 `0E1F308CA1EE397B719A412872452503BA82414DB9CC204C9C06D25AF41B835B`; a verified encrypted backup was made before replacing the previous process.
  - **Publication pending:** the primary release app still requires the owner's fingerprint. Final synchronization of the existing production conversations over their normal connection has not been verified; keep the replacement release in draft until that check completes.

### ModularChat 3.4.2: Pending Sync Receipt Recovery — 2026-10-20

- **Pending Receipt Recovery on the Android Client (`client/src/mobile-sync.js`)**:
  - Fixed the dead-end `PENDING_BATCH_CHANGED` ("O snapshot de um lote pendente mudou") that blocked reconnection after the 3.4.1 upgrade, when the stored pending receipt referenced a snapshot that no longer exists.
  - A deterministic atomic rejection (HTTP 4xx other than auth/conflict/rate-limit, and `BATCH_REUSE`) now discards the irreproducible receipt instead of blocking every later attempt; the source keeps the data and the next attempt replans the batch.
  - A legacy receipt without a recorded outcome is discarded only when the destination still holds the receipt's base version, which proves the batch was never applied; an absent conversation keeps the exact replay.
  - A receipt whose source snapshot changed is discarded so the fresh manifests reconcile; no conversation, memory or checkpoint is discarded.
- **Anti-Regression Coverage (`tests/mobile-sync.test.js`)**:
  - Added regressions for a stale receipt delivering the new snapshot with a new `batchId`, for a pending receipt with a divergent source hash, for a concurrent change during a normal transfer, for an atomic 4xx rejection and for a provably unapplied legacy receipt.
  - JavaScript suite: **347 passed**, 3 explicitly skipped, 0 failed.

### ModularChat 3.4.1: Public Settings Temperature Sync Hotfix — 2026-10-20

- **Android Sync Public Settings Validation (`server-rust/src/store/sync.rs`)**:
  - Fixed rejection of the Store's own `temperature: 1.0` during sync due to the JSON representation difference between `1` and `1.0`, preventing `Settings públicos fora dos limites do Store.` during Android connection.
  - Public settings validation remains strict: limits, private fields and snapshot hashes are still checked.
- **Regression Coverage (`server-rust/tests/sync_contracts.rs`)**:
  - Added three regressions covering settings roundtrip, hash preservation and replay; all 121 Store temperatures from 0.20 to 1.40; and rejection of invalid limits, private fields and invalid hashes.
- **Validation Status**:
  - Passed 268 Rust tests (including 32 sync contracts) and 343 JavaScript tests; 5 Rust and 3 JavaScript tests remain explicitly ignored/skipped.
  - Updated stale regression expectations for the existing adaptive history, configurable model effort and recoverable sync-conflict contracts without changing their production behavior.
  - Built the Windows server and signed ARM64 Android APK, verified the existing signing certificate, and installed Android versionCode 83 with an in-place update preserving application data.

### ModularChat 3.4.0: Mobile Sync Loop Resolution, Queue Convergence & Resilient Memory Extraction — 2026-10-20

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Sync Loop Recovery & Client Conflict Resolution (`mobile-sync.js`)**:
  - Resolved infinite conflict loop when synchronizing prolonged conversation turns (~13–16+ turns) between mobile and PC.
  - When resolving conflicts with `prefer-pc`, now tracks preferred baseline without immediate re-trigger of conflicting pushback payloads.
  - Broadened auto-recovery triggers to handle `JOB_DEFINITION_DIVERGED`, `MERGE_VALIDATE`, and structural merge conflict warnings gracefully.
- **Deterministic Runtime Convergence & Job Metadata Normalization (`store/sync.rs`)**:
  - Fixed job runtime metadata merging (`merge_job_runtime`) across devices when execution `error` strings diverged.
  - Strictly isolated runtime-only fields (`status`, `attempts`, `updated_at`, `error`) so un-synced database columns like `error` are stripped before snapshot validation, eliminating `MERGE_VALIDATE: Campo/tabela não permitido no sync: error`.
  - Prevented completed receipts (`done` / `skipped`) from being overridden or invalidated by conflicting failed attempts.
  - Fixed conversation `character_rev` calculation during three-way merges to dynamically resolve to `max(rev)` across all merged character revisions, eliminating spurious `character_rev não aponta à última revisão` validation errors.
- **Resilient Memory Extraction & Fallback (`memory_backend.rs`)**:
  - Added automatic fallback retry for memory extraction when upstream model endpoints return HTTP 400 (`response_format unavailable` / schema rejection).
  - Retries first with `json_object` and subsequently without `response_format`, maintaining local client schema validation to prevent background job amnesia and failure cascades.
- **Anti-Regression Test Suite (`server-rust/src/store/sync.rs`, `sync_contracts.rs`)**:
  - Added `test_merge_job_runtime_handles_error_divergence_and_rank` to guarantee error string divergence convergence.
  - Added `test_merge_job_runtime_keeps_local_terminal_status` verifying terminal status retention.
  - Added `test_merge_snapshot_character_rev_calculation` verifying multi-peer character revision consistency.
  - Executed full 29-contract `sync_contracts` test suite with 100% pass rate.

### ModularChat 3.3.3: Preset Ordering, Native MiniMax Host Resolution & Kinship Perspective Memory Isolation — 2026-10-20

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Model Preset Ordering ("Outro modelo" Always Last) (`SettingsDrawer.jsx`, `api.js`)**:
  - Enforced that "Outro modelo" (`generic`) is strictly sorted to the very end of the model list across both the API data merger (`mergeWithDefaults`) and the drawer UI (`ModelPage`).
  - Placed `minimax-m31` above `generic` among standard models.
- **Embedded ARM64 Host MiniMax Resolution & Client Fallback (`libmodularchat_server.so`, `api.js`, `SettingsDrawer.jsx`, `ChatView.jsx`)**:
  - Embedded `minimax-m31` into the native ARM64 Android host (`libmodularchat_server.so`) `presets.json` table, resolving `400 "Preset desconhecido."` natively.
  - Implemented automatic fallback retry in `createChat` and `updateChat` to handle older server runtimes transparently.
  - Normalized loaded chat presets via `normalizeChatPreset` so MiniMax routes display with their canonical label and full controls.
- **Kinship & Pronoun Perspective Memory Isolation ("sua mãe" vs "minha mãe") (`core-prompt.txt`, `extraction-prompt.txt`, `context.rs`, `jobs.rs`)**:
  - Added strict `DISTINÇÃO DE PARENTESCO E POSSE (MINHA / SUA)` to core prompts, forbidding characters from confusing the user's family with their own.
  - Updated memory extraction instructions to convert 1st/2nd person possessives into explicit subject names (e.g. "a mãe de {{persona}}"), preventing ambiguous pronouns in stored facts.
  - Injected kinship distinction reminders in the prompt tail immediately prior to generation.
  - Increased short-term memory verbatim cutoff from 5 to 15 interactions, preventing premature history truncation and conversational amnesia.
- **Anti-Regression Unit Tests (`tests/regression-effort-and-minimax.test.js`)**:
  - Added tests verifying generic preset terminal ordering and chat normalization.

### ModularChat 3.3.2: MiniMax Discovery, Deep Thinking Controls & Gemini Effort Fix — 2026-10-20

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **MiniMax M3.1 Preset Discovery & Cache Resilience (`api.js`, `default-presets.js`, `presets.json`)**:
  - Implemented `mergeWithDefaults()` in `api.js` (`cachedPresets()` and `presets()`) to ensure new presets and updated routes are automatically merged over stale IndexedDB cache.
  - Added route `oc/minimax-m3.1-flash-free` alongside `openrouter/minimax/minimax-m3.1-flash:free` under fallback group `MiniMaxM3.1`.
- **Deep Thinking Toggle & Effort Level Controls (`SettingsDrawer.jsx`, `default-presets.js`, `presets.json`)**:
  - Restored deep thinking toggle switch whenever models support thinking (`thinkingCanDisable || (thinking && thinking !== 'none')`).
  - Added `low`, `medium`, and `high` effort buttons for DeepSeek V4.1, GLM, Muse Spark, Nemotron 3.5, and MiniMax M3.1.
  - Removed `thinkingDefault: false` from Muse, Nemotron, and MiniMax so thinking begins enabled.
- **Gemini Effort Selection Fix (`SettingsDrawer.jsx`)**:
  - Fixed effort selection on the `Gemini` fallback group route, allowing switching between `low`, `medium`, and `high` without disabling buttons or forcing exit from group fallback.
- **Anti-Regression Unit Tests (`tests/regression-effort-and-minimax.test.js`)**:
  - Added regression test suite verifying MiniMax routes, low/medium/high efforts, thinking availability, and cache merging.

### ModularChat 3.3.1: MiniMax M3.1 Preset & 9Router Combo Integration — 2026-10-19

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **MiniMax M3.1 Model Preset (`presets.json`, `default-presets.js`, `api.js`, `presets.rs`)**:
  - Added `minimax-m31` preset with 9Router combo fallback route `MiniMaxM3.1` and upstream route `openrouter/minimax/minimax-m3.1-flash:free`.
  - Configured with 1.0M context (`1048576` tokens), 131k max output (`131072` tokens), reasoning/thinking toggle with omission when disabled, temperature sampling, and 16k provider reserve.
  - Added `minimax-m31` to `PUBLIC_PRESETS` in `client/src/api.js` and `DEFAULT_PRESETS` in `client/src/default-presets.js`.
  - Incremented `PRESET_VERSION` to 11 in `presets.rs`.

- **Anti-Regression Unit Tests (`default-presets.test.js`, `multiagent_rp_config.rs`)**:
  - Added automated tests verifying route resolution, groupRoute integrity, and public catalog availability for `minimax-m31`.

### ModularChat 3.3.0: Model Creativity Narrative Slider, Trash Purge & Clear Controls — 2026-10-19

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Model Creativity Slider & Narrative Adherence Control (`StyleForm.jsx`, `context.rs`, `presets.rs`, `maintenance.rs`)**:
  - Added a global model creativity slider in the "Estilo" side menu to control narrative adherence ("termômetro do seguimento narrativo") ranging from strictly faithful (0.2–0.5) to balanced (0.8) and highly creative/inventive (1.0–1.4).
  - Injected dynamic narrative guidance into `core-prompt.txt` based on the configured temperature, balancing story continuity with character spontaneity and organic scene twists.
  - Linked global temperature settings to route sampling in `presets.rs`, dispatching temperature and `top_p: 0.95` to models when chats do not specify an individual override.
  - Synchronized `temperature` across PC and mobile devices via `PUBLIC_SETTINGS` and `SETTINGS`.

- **Trash Management & Complete Clear Functionality (`HomeDrawer.jsx`, `api.js`, `en.json`)**:
  - Added an "Esvaziar lixeira" (Empty trash) option to permanently clear all deleted chats and messages at once with confirmation.
  - Added per-item permanent deletion buttons alongside the restore button for selective trash cleanup.
  - Updated English locale dictionaries in `en.json` for all new creativity and trash controls.

- **Anti-Regression Unit Tests (`global-settings.test.js`, `style-settings.test.js`, `app-character-trash-backup.test.js`)**:
  - Added automated tests covering global temperature normalization, range clamping, queue persistence, and complete trash purging.

### ModularChat 3.1.27: Coral Multi-Agent RP Dynamics, Global Safety Controls, Muse Spark & Nemotron 3.5 Presets — 2026-10-19

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Multi-Agent Roleplay Pacing & Coral Dynamics (`core-prompt.txt`, `presets.json`, `presets.rs`)**:
  - Adopted optimized multi-agent roleplay parameters for conversational fluidity and pacing (`temperature: 1.0` dynamic, `top_p: 0.95`, non-thinking mode for RP dialogue).
  - Switched `deepseek-v41-flash` and `glm-52` from `"sampling": "default"` to `"sampling": "temperature"`, activating real-time temperature slider controls in the UI and transmitting `top_p: 0.95`.
  - Injected global `ELENCO E MULTI-AGENTES` narrative guidelines into `core-prompt.txt`, ensuring vocal distinctiveness, authentic cross-character interaction, and natural colloquial prose across all models.

- **Muse Spark & Nemotron 3.5 Super Presets with 9Router Group Routes (`presets.json`, `default-presets.js`, `api.js`)**:
  - Added `nemotron-35` preset with 9Router combo fallback route `Nemotron`, upstream route `oc-router/nvidia/nemotron-3.5-super-v1:free`, 128k context, 64k max output, and temperature sampling.
  - Reactivated `muse-spark-13` as a selectable preset with 9Router combo fallback route `Muse`, upstream route `oc-router/meta/muse-spark-open`, 1.0M context, 131k max output, and temperature sampling.
  - Updated `PUBLIC_PRESETS` in `api.js` and `DEFAULT_PRESETS` in `default-presets.js` to surface both models in the UI model picker.

- **Global Unrestricted Safety Policy Forwarding (`generation.rs`, `presets.rs`, `providers.rs`)**:
  - Injected global safety configuration (`BLOCK_NONE` across harassment, hate speech, sexual content, and dangerous content) into model generation plans and chat requests across all compatible providers, preventing spurious content policy blocks in benign creative roleplay.

- **Automated Anti-Regression Unit Tests (`multiagent_rp_config.rs`, `unrestricted_safety.rs`, `contracts.rs`, `default-presets.test.js`)**:
  - Added test suites verifying temperature and top_p sampling propagation, system prompt multi-agent injection, unrestricted safety controls, and client default preset route ordering.

### ModularChat 3.1.26: Mobile Sync Conflict Resolution, UI Recovery, and Runner Test Isolation — 2026-10-18

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Mobile Sync Conflict Resolution & UI Recovery (`mobile-sync.js`, `private-storage.js`, `server-connection.js`, `PcConnectionButton.jsx`, `ServerSetup.jsx`, `api.js`)**:
  - Implemented client-side conflict resolution handling for mobile synchronization divergences (`resolveConflict`, `clearConflict`, `resolveStrategy: 'prefer-pc'`).
  - Added `clearPrivateConflicts()` to purge persisted conflict batches from secure local storage upon resolution.
  - Added user-facing recovery banner and conflict resolution action in `PcConnectionButton.jsx` and `ServerSetup.jsx`, enabling one-click divergence recovery directly on mobile devices without manual data wipes.
  - Propagated conflict resolution parameters through `switchToPc` and `switchToLocal` connection transitions.

- **Integration Test Runner Isolation & Fallback Claiming (`server-rust/src/jobs.rs`, `server-rust/src/memory_backend.rs`)**:
  - Added explicit check for empty `MC_TEST_LOCAL_URL` in `memory_backend.rs` so integration tests isolating unavailable local models do not fall back to router mocks.
  - Updated desktop runner cycle in `jobs.rs` to fall back to `MemoryBackend::Local` when no upstream backend is resolved, enabling jobs to be claimed and deferred with "indisponível" as expected by runner integration tests.

- **Automated Anti-Regression Unit Tests (`tests/mobile-sync.test.js`)**:
  - Added automated test suite verifying conflict batch detection, resolution strategy execution, private storage cleanup, and store synchronization.


### ModularChat 3.1.25: Desktop Memory Upstream Fallback, Resilient JSON Extraction, and 9Router Key Discovery — 2026-10-18

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Desktop Memory Upstream Fallback & Status Visibility (`jobs.rs`, `memory_backend.rs`, `api.rs`)**:
  - Replaced desktop-specific local-only runner gate with dynamic backend resolution via `MemoryBackend::resolve`, enabling background memory extraction on PC using upstream models (9Router / OpenRouter) when local GGUF models are not active.
  - Added `desktop_upstream_model` inspection and surfaced active upstream memory provider status in `/api/status` under `local.chat` on desktop environments.
  - Enabled memory policy inspection and updates on desktop without requiring mobile mode restrictions.

- **Resilient Memory Parsing & Portuguese Alias Support (`memory_backend.rs`, `jobs.rs`)**:
  - Enhanced `parse_model_content` and `parse_json_content` in `memory_backend.rs` to support SSE stream formats (`data: ...`), automatically strip `<think>...</think>` reasoning tokens and markdown code blocks, and locate balanced JSON boundaries.
  - Upgraded `sanitize_extraction` in `jobs.rs` to support Portuguese schema keys (`resumo`, `fatos`, `cena`, `personagens`, `relacionamentos`, `pendencias`, `resolvidas`) and synthesize summary from extracted facts when omitted, eliminating false 502 extraction errors.

- **Automated 9Router Key Discovery & Preflight Expansion (`providers.rs`)**:
  - Implemented `read_local_9router_key` in `providers.rs` to automatically discover active API keys from `%APPDATA%\9router\db\data.sqlite` when environment variables are unset.
  - Expanded preflight models response limit to 1MB and added case-insensitive model matching to seamlessly handle large upstream catalogs.

- **Dedicated Integration Test Suite (`regression_desktop_memory_fallback.rs`)**:
  - Added comprehensive regression tests validating desktop memory upstream resolution, thinking tag filtering, JSON code block extraction, Portuguese alias normalization, and status reporting.


### ModularChat 3.1.24: 9Router Group Fallback Routes, Mobile Sync Pushback, and Backup Isolation — 2026-10-17

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **9Router Combo Group Routes with Automatic Fallback (`SettingsDrawer.jsx`, `default-presets.js`, `presets.json`, `presets.rs`)**:
  - Integrated 9Router group routes (`Deepseek`, `Gemini`, `Sonnet`, `Opus`, `GLM`) across default presets with automatic fallback, prioritizing group endpoints first in public route ordering.
  - Added visual indicator `(fallback automático 9Router)` in `SettingsDrawer.jsx` to clearly identify combo group routes.
  - Retired inactive presets and routes (`nvidia/z-ai/glm-5.2`), streamlining the active model catalog to core maintained endpoints.

- **Mobile Sync Pushback Reconciler & Connection Resilience (`mobile-sync.js`, `server-connection.js`)**:
  - Added pushback reconciliation in `mobile-sync.js` when mobile store merges diverge from PC after pull, ensuring complete bidirectional convergence across synchronized stores.
  - Prevented active PC connections from dropping during periodic background sync checks upon encountering transient `HASH_DIVERGENCE`, scheduling retries without interrupting active chat sessions.

- **Local Runtime & Repository Hygiene (`local.rs`, `scripts/run-all-tests.mjs`, `identity-hygiene.test.js`)**:
  - Standardized local GGUF model home directory exclusively to `ModularChat-local` in `server-rust/src/local.rs`.
  - Added Windows `.cmd` shell invocation support in `scripts/run-all-tests.mjs`.

- **Comprehensive Git Protection for Backups, Artifacts, and Caches (`.gitignore`, `tests/identity-hygiene.test.js`)**:
  - Expanded `.gitignore` with strict blocking rules for backup directories (`*backup*/`, `*bckp*/`, `*copia*/`, `*copy*/`, `backups/`, `backup/`), backup extensions (`*.bak`, `*.backup`, `*.old`, `*.orig`), temporary directories and files (`tmp/`, `temp/`, `.task-temp/`, `*.tmp`, `*.temp`), session reports (`*relatorio*`), and local scratchpads, with explicit exemptions for test fixtures (`!tests/app-character-trash-backup.test.js`).
  - Added automated test coverage in `identity-hygiene.test.js` to prevent regressions in repository exclusion rules.


### ModularChat 3.1.23: Precise Model Routes, Argon Exclusion, and 9Router Environment Isolation — 2026-10-17

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Model Preset & Route Alignment (`default-presets.js`, `presets.json`, `presets.rs`)**:
  - Removed artificial 9Router combo titles (`Deepseek`, `Opus`, `Sonnet`, `Gemini`, `Kimi`, `Muse`, `GLM`, `Step5-preview`) from model preset route listings, keeping strictly valid routing endpoints.
  - Added real screenshot-verified routes: `oc/deepseek-v4.1-flash-free` (DeepSeek V4.1 Flash), `nvidia/z-ai/glm-5.2` (GLM), `gemini/gemini-3.8-flash` (Gemini 3.8 Flash), and verified routes for Claude Opus 5.5, Sonnet 5.5, Kimi K3, Muse Spark 1.3, and Step 5 Preview.
  - Explicitly excluded Argon (`ag/gemini-4-argon-high`) and registered `"argon"` under `RETIRED_ROUTE_MARKS` in Rust to programmatically prevent Argon routes from being selected or exposed even if advertised by an upstream proxy.

- **9Router Environment Isolation (`start-server.ps1`)**:
  - Isolated the process environment when launching 9Router from `start-server.ps1` via a `try/finally` block that temporarily unsets `DATA_DIR`. This ensures 9Router always loads its canonical database at `%APPDATA%\9router\db\data.sqlite` rather than inheriting ModularChat's server data directory.

- **Automated Regression Test Suite (`regression_send_and_memory.rs`, `default-presets.test.js`, `start-server-9router.ps1`)**:
  - Added Rust test `regression_screenshot_model_routes_and_argon_exclusion` verifying Argon rejection, route availability, preset mapping, and exclusion from public presets.
  - Added JS test asserting presence of valid routes, exclusion of combo titles, and absence of Argon across all presets.
  - Added PowerShell Scenario 4d testing `DATA_DIR` environment isolation during 9Router process launch and restoring the caller's environment.


### ModularChat 3.1.22: CodeBuddy HTTP 400 Channel Verification Fix, Memory Deadlock Resolution, and 9Router Automation — 2026-10-16

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Upstream CodeBuddy / DeepSeek HTTP 400 Fix (`presets.json`, `presets.rs`, `generation.rs`)**:
  - Enforced `user_prefix` mode for DeepSeek, CBAI and CodeBuddy routes, eliminating rejected `role: "system"` payload envelopes that triggered upstream channel verification error `11128 ("request illegal")`.
  - Added full response text inspection and JSON parsing for upstream provider errors in `generation.rs`, surfacing clear diagnostic messages instead of masking them behind generic HTTP status codes.

- **Memory Background Queue Deadlock & Thrashing Resolution (`jobs.rs`, `store/jobs.rs`, `local.rs`)**:
  - Pre-checked `backend.available()` before claiming jobs in `cycle_work`, preventing unavailable memory runtimes from thrashing tasks in and out of the `running` state.
  - Reset error states on job claim (`error = NULL`) and added a deferral ceiling (`attempts >= 5`) in `defer_job` to permanently prevent infinite retry loops.
  - Ensured `ModularChat-local` in `local.rs` discovers local GGUF models (`Qwen3.5-9B`, `embeddinggemma`) and `llama-server.exe` immediately.
  - Adapted `MemoryBackend::Api` to map `role: "system"` into compliant `user`/`assistant` instruction turns for external memory model APIs.

- **Automated 9Router Launcher & Dedicated Regression Test Suite (`start-server.ps1`, `start-server.bat`, `regression_send_and_memory.rs`)**:
  - Integrated `-With9Router` parameter and interactive launcher menu in `start-server.ps1` and `start-server.bat` to detect and spin up the 9Router gateway on port 20128 automatically.
  - Added dedicated regression test suite (`server-rust/tests/regression_send_and_memory.rs`) validating system-free payload emission, CodeBuddy route resolution, and memory claim safeguards.


### ModularChat 3.1.21: Model Providers, Crash-Free Error Handling, and Vault Baseline Recovery — 2026-10-16

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Model Catalog, Provider Restoration & Crash Fix (`client/src/components/ChatView.jsx`, `api.js`, `SettingsDrawer.jsx`)**:
  - Fixed `ReferenceError: isNative is not defined` in `ChatView.jsx`, ensuring error messages render cleanly without unmounting React components or showing a blank screen. Message drafts and chat history are preserved.
  - Enabled generic and server-advertised model routes (including OpenCode DeepSeek variants like `oc/deepseek-v4.1-flash-free`) under "Outros modelos do servidor" without requiring hardcoded client presets or inventing unsupported thinking/effort controls.
  - Eliminated artificial cache invalidation that required `gemini-38-flash` in cached catalogs, maintaining loaded models across provider combinations.

- **Explicit Local vs Remote Execution & PC Reconnection (`server-rust/src/generation.rs`, `AutoHostStatus.jsx`, `PcConnectionButton.jsx`)**:
  - Eliminated silent fallback of remote model routes to local Qwen when running on the Android host. Unconfigured remote models now return HTTP 409 (`REMOTE_MODEL_UNAVAILABLE`), preventing physical context limits of local models from being erroneously applied to remote models.
  - Added dedicated **"Conectar ao PC"** action button to the Android status panel and chat error views, allowing one-tap reconnection to the paired PC with real-time feedback and cancellation without re-requesting a pairing code.

- **Vault Checkpoint Baseline Recovery & Queue Metadata Merge (`client/src/mobile-sync.js`, `server-rust/src/store/sync.rs`)**:
  - Safe baseline comparison recovery between PC and mobile vaults using verified historical checkpoint hashes (`checkpointHashes`), preventing divergence locks when the client's private baseline marker is lost.
  - Deterministic queue execution metadata merging (`merge_job_runtime`), resolving false `ROW_DIVERGED:jobs` conflicts between devices while ensuring completed/skipped tasks are never re-executed.


### ModularChat 3.1.17: Historical Relationship Links, Sync Snapshots, and Background Memory Prioritization — 2026-10-16

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Historical Relationship Consistency & Snapshot Normalization (`server-rust/src/store/turns.rs`, `sync.rs`)**:
  - Reprocessing turns restores earlier relationship rows before removing a derived revision, eliminating dangling `superseded_by` links across sync cycles.
  - Wire snapshots normalize historical relationships whose replacement targets no longer exist, maintaining conversation vault integrity while strictly rejecting invalid cross-conversation references.
  - Added `sync-check` CLI diagnostic (`server-rust/src/main.rs`, `store/mod.rs`) for in-memory vault snapshot validation without exporting conversation plaintext or credentials.

- **Background Memory Preemption & Sync Prioritization (`server-rust/src/jobs.rs`, `api.rs`)**:
  - Authenticated sync requests preemptively pause background memory inference without spending job retry attempts, returning tasks to the queue safely.
  - Pause duration is bounded (30s) and shared across concurrent sync requests, automatically resuming tasks with a 1s grace margin once replication concludes.
  - Periodic connection checks observe busy workers (`&observe=1`) without interrupting active inference or disconnecting healthy PC sessions.

- **Real-Time Pairing Wait & Controlled Sync Retry (`client/src/pc-pairing.js`, `ServerSetup.jsx`)**:
  - When pairing succeeds while the server is processing background memory (`BUSY`), the client commits the pairing and safely retries only the synchronization phase every 10 seconds for up to 5 minutes without re-requesting or replaying the one-time pairing code.
  - Added real-time user feedback ("Pareamento salvo. Aguardando o trabalho ativo terminar...") with cancellation support.


### ModularChat 3.1.14: Public Proxy Pairing Bootstrap, Code Expiration Renewal, and Loopback Guidance — 2026-10-16

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

> [!NOTE]
> **Version Alignment Transition (`3.1.14`)**: Starting with this release, git tags, release headers, and commits transition from the arbitrary `2.x` numbering scheme to align strictly 1:1 with the internal mobile application package version (`3.1.14`, build 65). This guarantees direct traceability between the version reported inside the Android client UI ("About / Version") and repository tags/releases.


- **Public Proxy Pairing Bootstrap (`Caddyfile.template`)**:
  - Configured `@pareamento_publico` route in Caddy reverse proxy allowing `/api/health`, `/api/pair`, and `/api/pair/info` to reach the backend service without requiring a pre-existing Bearer authentication token.
  - Resolves "Aparelho não pareado" when bootstrapping connection from mobile over public domains or reverse proxies.

- **Pairing Code Retention & Window Renewal (`server-rust/src/auth.rs`)**:
  - Preserves the active 6-digit pairing code on repeated renewal requests while resetting the 300-second expiration window, preventing race conditions and invalidation while the user types the code on mobile.
  - Added unit and contract tests verifying pairing bootstrap ignores revoked tokens while preserving device data security.

- **Stale Credential Omission on Pairing (`client/src/api.js`)**:
  - Explicitly omits outdated `Authorization` headers during pairing initiation and code submission, ensuring clean authentication handshakes.

- **Mobile Loopback Detection & Guidance (`ServerSetup.jsx`, `server-address.js`, `server-connection.js`)**:
  - Rejects loopback addresses (`127.0.0.1`, `localhost`) on native Android platforms, presenting immediate localized guidance directing users to configure the PC's local network (LAN) IP.
  - Updated `client/src/locales/en.json` with comprehensive English guidance for connection setup.

- **LAN Server Connection Guidance (`start-server.ps1`)**:
  - Enhanced `Write-ConnectionAddresses` output formatting: highlights local LAN IP addresses in green specifically for mobile device pairing, and flags loopback in yellow for PC browser use only.


### ModularChat 2.2: LAN Connectivity, Real-Time Device Pairing, and Sync Conflict Recovery — 2026-10-16

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **LAN HTTP Connectivity & Server Discovery**:
  - Unified server address handling in `client/src/server-address.js`, supporting plain HTTP for recognized local subnet IPs (`192.168.*`, `10.*`, `172.16-31.*`, `localhost`, `*.local`) while enforcing HTTPS for internet hostnames.
  - Enabled local cleartext traffic support in Android (`network_security_config.xml` and `AndroidManifest.xml`), allowing fluid mobile pairing with local PC servers over home Wi-Fi without TLS certificate friction.
  - Added live latency measurement probe (`/api/health`) and real-time connectivity testing in `ServerSetup.jsx` and quick host switching in `GlobalSettings.jsx`.
  - Added `open-firewall.ps1` for one-click persistent Windows Firewall rule creation (TCP 3000, LocalSubnet, Private & Public profiles).

- **Paired Devices Management & Real-Time Sync (`PairedDevices.jsx`)**:
  - Extracted shared `PairedDevices.jsx` component used across both `HomeDrawer` and `GlobalSettings` with 44px touch targets, optimistic immediate deletion, live device counter updates, and touch debounce.
  - Added backend device revocation events (`devices` SSE broadcast in `server-rust/src/api.rs`) ensuring synchronized device list state across active sessions.
  - Robust HTTP 409 conflict recovery (`PUBLIC_SETTINGS_BATCH`) in `client/src/mobile-sync.js`, safely handling divergent batches, known-baseline prioritization, and idempotent receipts.

### ModularChat 2.1: Performance & Security Consolidation, Context Optimization, and Bounded HTTP — 2026-10-16

_Development assisted by Artificial Intelligence (multi-agent collaboration)._

- **Context, Memory & Extraction Optimizations**:
  - Excluded redundant raw messages already represented by recent or pending turn pairs (`context.rs`), preserving cross-speaker turn provenance.
  - Unicode-safe overlapping interval merging in UTF-16, memory deduplication in prompts (`memory_prompt.rs`), and Jaccard similarity curation protected with `checked_sub`.
  - Removed artificial `CONTEXT_TOO_LARGE` veto, preserving actual provider capacity limits and diagnostics.
  - Isolated runner shutdown synchronization (`runner_stop.rs` with `send_replace`).

- **Local Provider Discovery & Security Hardening**:
  - Bounded HTTP client (`bounded_http.rs`) with payload size caps (128 KiB models, 16 KiB health), 650ms deadlines, and single-flight queries.
  - Local discovery for loopback daemons (`local_discovery.rs`) with strict separation of native OpenCode serve vs OpenCode Zen HTTPS.
  - AES-256-GCM cipher scratch buffer zeroizing upon sealing error branches.
  - Scroll and reading position restoration fixes in `ChatView.jsx`, stabilizing bottom anchors across device scales and message retries.

### ModularChat 2.0: Android Keystore vault, adaptive context reduction, direct JNI, and FLAG_SECURE — 2026-10-15

- **Android Keystore Hardware Vault (`NativeVaultKey.java`)**: Integrated Android Keystore-backed AES-256-GCM envelope encryption (`MCKEYKS1`). The SQLite database key is protected directly inside hardware/TEE-backed Keystore storage with authenticated associated data. Implemented automatic transparent migration from legacy software envelopes (`MCKEY001`) with cryptographic round-trip verification, atomic replacement, and strict tampering rejection.
- **Adaptive Context History & Prompt Optimization**: Dynamically compresses conversation context from 10 down to 8 or 6 turn pairs under token budget pressure when preceding turns are covered by non-empty episodic summaries (~59.6% token reduction in benchmarks). Streamlined prompt assembly with unified textual provenance, clean narrative scene/time presentation, and isolated style repair prompts that avoid re-transmitting full conversation histories.
- **Direct Rust JNI Export & CMake Bridge Elimination**: Replaced the legacy intermediate C bridge (`native_host_bridge.c`, `mc_android_host.h`, and CMake build files) with direct JNI bindings via the `jni` crate (`server-rust/src/android_jni.rs`). `NativeHost.java` directly binds and executes `libmodularchat_server.so` with 16 KiB page alignment verification.
- **Android Security Hardening & Safe UUID Generation**: Restored mandatory `FLAG_SECURE` window protection prior to view construction on release builds. Restricted WebView debugging strictly to `FLAG_DEBUGGABLE` packages. Replaced UUID fallback generation in `client/src/api.js` with cryptographically secure `crypto.getRandomValues` (RFC 4122 v4 compliant), failing safely if secure random generation is unavailable.
- **Prompt Caching Support**: Added explicit cache breakpoint markers for `openrouter.ai` endpoints on the primary system prompt without disrupting compatible 9Router or third-party provider contracts.
- **PC Connection Loss Recovery & Local Fallback Modal**: Introduced `ConnectionLossModal.jsx` along with `mc:pc-connection-lost` event handling in `server-connection.js` and `App.jsx`, enabling graceful background retry or instant one-tap switching to local AutoHost when a paired PC server disconnects.



- **Mobile-to-PC Pairing & Network Connection Resiliency**: Parameterized probe deadlines in `client/src/server-connection.js` (`available(server, key, signal, timeoutMs)`), enforcing a 3,000ms minimum timeout on explicit PC targets to accommodate TLS 1.3 key exchange and handshake overhead over local Wi-Fi without false-positive `ORIGIN_UNAVAILABLE` aborts.
- **Android Host Card Suppression in PC Mode**: Automatically suppress the Android AutoHost status card (`AutoHostStatus.jsx`) and pause background status polling whenever connected to a PC server (`config.kind === 'pc'`), eliminating unnecessary polling overhead and UI clutter.
- **Local Mobile Model Route Isolation & Execution Safeguards**: Filtered out local mobile models (`mobile-local` and `mobile-api`) from preset listings in `client/src/api.js` and `client/src/components/SettingsDrawer.jsx` when connected to a PC. Added protective client-side interception in `client/src/components/ChatView.jsx` and `api.js` to prevent executing local mobile routes on PC backends.
- **Model Selector Grey/Black Screen Fix**: Resolved an unhandled `ReferenceError: config is not defined` in `SettingsDrawer.jsx` by explicitly importing `config` from `api.js`. Added confirmation prompts (`confirm(tr("Deseja criar uma nova conversa?"))`) before creating chats from the drawer.
- **Home Drawer & Cascading Navigation**: Introduced `client/src/components/HomeDrawer.jsx` providing a unified liquid-glass drawer experience for the main home screen (`ChatList.jsx`), with smooth spring animations, global style controls, reading settings, and server resets.
- **Comprehensive English Localization Overhaul**: Modernized English translations in `client/src/locales/en.json`, adopting cleaner naming conventions (e.g., "Chats" instead of "Conversations") and industry-standard character/AI terminology ("Character card", "Reasoning", "Model & effort", "Continue scene", "Regenerate response").
- **Application Showcase Banner**: Added 2560x1440 high-resolution presentation showcase graphic (`assets/showcase.png`, `showcase.png`) and updated `README.md` to display edge-to-edge mockup visuals without system bars or camera punch-holes.

### Home screen connection warning fix, TLS handshake deadline, and AutoHost settings — 2026-10-14

- **Ghost Connection Banner Elimination**: In `client/src/App.jsx`, ensured `setConnectionError('')` is explicitly triggered upon successful chat list refreshes (`refresh()`), pull-to-refresh actions (`checkNow()`), and connection state changes (`connectionChanged()`). Protected `ChatList` from rendering stale error banners when the active connection state is confirmed `online` (`error || (status === 'online' ? '' : connectionError)`).
- **TLS Handshake Probe Deadline Adjustment**: In `client/src/server-connection.js`, adjusted probe timeouts in `available()` to use a 2,500ms deadline when probing external PC endpoints (`const deadline = local() ? 400 : 2500;`), accommodating initial TLS 1.3 handshakes (ECC key exchange, certificate chain transmission, and Android TrustManager validation over physical Wi-Fi) without false-positive connection aborts, while preserving the 400ms budget for local embedded host fallback.
- **AutoHost Status & Mobile Provider Settings**: Integrated standalone AutoHost monitoring and local provider setup interfaces (`client/src/components/AutoHostStatus.jsx`, `client/src/components/LocalHostSettings.jsx`, `client/src/autohost-status.js`, `client/src/mobile-settings.js`), allowing manual server setup and direct model management on standalone mobile installations.

### Memory extraction limits, interpersonal relationships, job queue deadlock fix, and connection resilience — 2026-10-14

- **Memory Extraction Engine Optimization**: Capped fact extraction to 5–7 essential facts per turn (`server-rust/src/extraction-prompt.txt`, `server-rust/src/jobs.rs`). Restricted `knowledge` mapping strictly to characters directly involved in each fact rather than exhaustively citing all present entities in scenes with 8–9 characters, permanently resolving local LLM token budget overflow (`finish_reason: length` / HTTP 502).
- **Interpersonal Relationships & Narrative Threads**: Updated prompt contracts and background runners to emit explicit `{ "a": "...", "b": "...", "description": "..." }` relationship objects as well as open and resolved narrative threads (`open_threads` and `resolved_threads`).
- **Deleted Conversations & Job Queue Deadlock Fix**: In `server-rust/src/store/jobs.rs`, `store/repo.rs`, and `store/mod.rs`, immediately mark all associated pending/running/failed background tasks as `skipped` upon deleting a conversation (`delete_conv`). Return `gone: true` in `job_input` if a referenced conversation is missing from the database vault, instantly discarding stranded tasks. Automatically reset budget-failed jobs (`error LIKE '%orçamento%'`) back to `pending` on startup (`RequeueJobs`).
- **Camera and Scroll Anchor Stability on Chat Retry**: In `client/src/components/ChatView.jsx`, preserved bottom scroll pinning (`el.scrollTop = el.scrollHeight`) whenever `stuck` is active. Reset `readingRef.current` to `null` and anchored the view to the bottom upon sending, continuing, or retrying interrupted responses to eliminate backward scroll jumps.
- **Mobile Background Connection Resilience**: In `client/src/server-connection.js`, resolved function shadowing by renaming parameters to `newLocal` and `newRemote`. Updated the lifecycle listener to ignore `hidden` visibility transitions, keeping network connections, streams, and leases alive while minimized, and only triggering revalidation when the app returns to `visible`.
- **Cross-Device Mobile Sync & Standalone Host**: Integrated standalone local host adapter (`client/src/local-host.js`) and bidirectional SQLite replication protocol (`client/src/mobile-sync.js`, `server-rust/src/store/sync.rs`) with atomic conflict rollback and 17 dedicated connection test fixtures.

### Side drawer layout refinements and spacing polish — 2026-10-14

- **New Chat Button Layout**: Removed the outer rectangular wrapper container around the "New Chat" button in `SettingsDrawer.jsx`, embedding the button directly into the transparent panel with rounded clipping (`overflow-hidden rounded-full py-[18px]`).
- **Drawer Internal Spacing Polish**: Expanded internal padding (+2px) across main side drawer items in `SettingsDrawer.jsx` and `drawer.css` (`.mc-row` padding updated to `10px 16px 10px 10px`, avatar bubble to `py-3 pl-3 pr-[18px]`, thinking bubble to `px-[18px] py-3.5`, and sampling info to `px-[18px] py-4`), providing cleaner margins around labels and icons.

### Mobile UI refinements, compact composer capsule, gesture tuning and portal screens — 2026-10-14

- **Compact Composer Capsule**: Introduced a compact 68px floating input capsule displaying a keyboard icon when collapsed. Expands on tap with focus; collapses on tap outside, back navigation, or virtual keyboard dismissal while preserving message drafts.
- **Card-to-Chat Seamless Expansion**: Chat opening now expands smoothly from the tapped chat card's bounding rectangle (`press-feedback.js`), popping the glass rim at the target apex without disjoint circular overlays.
- **Custom Brain Vector Icon**: Added custom dual-hemisphere vector graphic component (`BrainIcon.jsx`) used for conversation memory access and pending memory indicators.
- **Portal Rendering for Sheets and Screens**: Rendered secondary views (`CastScreen`, `MemoryScreen`, `PersonaManager`, `StyleForm`) via React portals to `document.body` to decouple them from transformed drawer parent containers.
- **Gesture and Scroll Improvements**: Enforced single-owner native scrolling for reading history, removed competing elastic offsets from history and drawer panel, and prevented drawer unmount glitches during mid-gesture reversals.
- **Home List & Typography Refinements**: Adjusted chat card margins (12px horizontal, 8px vertical padding) and intrinsic layout estimates (76px). Synchronized conversation and archived list switching to prevent displaying stale responses.
- **Biometrics Activity Lifecycle Fix**: Prevented activity teardown on system cancellation (`ERROR_CANCELED`) in AndroidX `BiometricPrompt` during Recents task switching, resuming authentication on window focus.

### Android host-trust auto-detection and network security configuration — 2026-10-14

- Updated `client/android/app/build.gradle` to auto-detect the local `host-trust` directory (`${rootDir}/host-trust/xml/modularchat_host_security_config.xml`), embedding local CA anchors without requiring explicit environment variables.
- Added support for optional private identity configuration (`private-build.properties`, git-ignored) for local personal updates while preserving default open-source identifiers.
- Added `<certificates src="user" />` trust-anchor to `network_security_config.xml` to allow user-installed local certificates.
- Added `private-build.properties` and `.autohost-v4/` to `.gitignore`.

### Persistent animation cache and startup memory pre-warming — 2026-10-14

- Added a specialized animation cache module (`client/src/animation-cache.js`) generating lookup tables (LUT) for rubber-banding and precalculated spring trajectories for drawer open/close, top bar toggles, and elastic returns.
- Implemented single-save persistence to disk (`kv` / IndexedDB and `localStorage` under `mc.anim_cache.v1`), guaranteeing zero storage writes during animation frames or gestures.
- Added JIT warmup and compositor layer pre-allocation on application boot (`client/src/main.jsx`), compiling glass blur shaders and allocating GPU textures off-screen to eliminate startup hitching and first-gesture stutter.
- Configured Android WebView `LOAD_DEFAULT` caching and DOM/Database storage flags in `MainActivity.java` to enable persistent caching of V8 bytecode and pipeline shaders across application restarts.

### Backend performance optimizations, SQLite WAL pragmas and MSVC ICF/REF — 2026-10-14

- Configured MSVC linker optimizations (`/OPT:REF` to eliminate unused functions and `/OPT:ICF` for identical COMDAT folding) under `[target.x86_64-pc-windows-msvc]` in `.cargo/config.toml`.
- Configured high-performance SQLite PRAGMAs for WAL mode in `server-rust/src/store/mod.rs` (`synchronous=NORMAL; temp_store=MEMORY; mmap_size=268435456; cache_size=-32000;`), enabling memory-backed temporary operations, 256 MB memory-mapped I/O, and 32 MB page cache while retaining crash-safe WAL checkpoints.
- Optimized token count estimation hot-path in `server-rust/src/rules.rs` by replacing full character re-scanning (`p.chars().all(...)`) with an $O(1)$ initial character classification (`p.chars().next().is_some_and(char::is_alphanumeric)`), preserving exact token counting parity.
- Eliminated redundant URL parsing, query string reconstruction, and `HashMap` heap allocations in `server-rust/src/api.rs` for requests without query strings (`uri.query().is_none()`).

### Server build optimizations (mimalloc and x86-64-v3) — 2026-10-14

- Configured `mimalloc` as the global memory allocator for the Windows server binary (`main.rs`, scoped under `[target.'cfg(windows)'.dependencies]` in `server-rust/Cargo.toml`), improving allocation performance while keeping the Android JNI library safely on the default bionic allocator.
- Added `.cargo/config.toml` targeting `x86_64-pc-windows-msvc` with `-C target-cpu=x86-64-v3` to enable modern vector extensions (AVX, AVX2, BMI1/2, FMA) for cryptography, SQLite, and hashing on the host without affecting cross-compilation for ARM Android targets.
- Preserved `panic = "unwind"` behavior across the FFI boundary to prevent unhandled panics in the JNI layer.

### Status dot connection alignment, persona button styling and search cleanup — 2026-10-14

- Aligned the collapsed top bar status dot inside the chat (`ChatView.jsx`) with the PC/server connection state (`status` prop from `App.jsx`), matching the behavior of the main chat list (`ChatList.jsx`). The handle dot now turns green when connected to the server and pulses when checking connection, while the inner dot in the model menu continues to reflect confirmed AI model responses.
- Added localized tooltips for the top bar handle indicating connection state ("Connected to PC", "No connection to PC", "Checking connection").
- Fixed the "Add persona" button styling in `PersonaManager.jsx` by adopting the circular floating glass pill style (`mc-glass-pill mc-glass-accent`) matching the main screen. Updated `Screen` in `Sheet.jsx` to render actions directly if they already define their own `mc-glass` container, avoiding redundant double-capsule wrapping.
- Removed search elements from the home screen (`ChatList.jsx`), including the header search button, popup input container, debounced query states/timers, and search hits list. Fixed scroll padding and pull-to-refresh vertical offsets to maintain a clean and steady header layout.

### README icons — 2026-10-14

- Replaced the combined icon banner with the existing transparent Pierogi Dark
  and Pierogi Light icons, centered side by side. Each uses 40% of the available
  width so the pair fits on smaller screens without a black rectangular backdrop.

### Side menu performance and on-device measurement — 2026-10-13

- Fixed the side menu animation being expensive to render on the phone. A trace of
  the WebView on a real device showed the cause: on every frame of the pull/release
  animation, the staircase wrote `transform`/`opacity` straight onto the glass
  buttons, so the browser recalculated the style of each button **and** of its
  `::before`/`::after` pseudo-elements (gradients and shadows full of
  `var()`/`calc()`). That was about 69 elements per frame, roughly 4.2 ms of style
  recalculation against an 8.3 ms budget at 120 Hz. Blur, shadows, scrim and ring
  masks were tested one by one and were not the problem.
- Each menu item now sits inside a plain box (`StairList` in `SettingsDrawer.jsx`,
  `.mc-stair` in `drawer.css`) and the staircase moves the box, not the button.
  Appearance and animation are identical. Measured over repeated open/close cycles:
  elements restyled per frame 69 → 13, style recalculation 4.1 s → 0.8 s, main
  thread (`BeginMainFrame`) 5.8 s → 3.3 s, frames that miss their deadline
  51–52% → 2.8%, and about 72 → 123 frames per cycle (a smoother animation).
  Battery temperature did not change in the 3-minute test (29.6 → 30.5 °C), so
  the measured gain is in frames and CPU, not in degrees.
- The "Style and limits" summary in the menu no longer queries the PC every time
  the menu opens (`api.js`): the global settings are cached for 60 s and the cache
  is dropped on any save. This avoids an HTTPS request and a re-render in the
  middle of the animation.
- Added a `perf` Android build type, a measurement copy of the app. It has its own
  package (`<applicationId>.perf`, installed beside the real app with empty
  storage), is debug-signed and debuggable, and has no `FLAG_SECURE` and no
  biometric gate (`R.bool.mc_perf`, read in `MainActivity`; always `false` in
  `release`), so screenshots, `adb` measurements and WebView tracing work. It must
  never be distributed. `AppIconPlugin` now resolves its launcher aliases against
  the code namespace instead of the package name, which differs in this build.
- New tools: `scripts/build-perf-android.ps1` (builds and installs the measurement
  copy with the build output outside the project folder),
  `scripts/measure-device-perf.mjs` (real swipes in a `drawer`, `bar` or `scroll` mode,
  then `gfxinfo` frames, janky-frame percentage, percentiles and battery/AP/skin
  temperatures) and `scripts/trace-device-ui.mjs` (WebView trace over CDP). Set
  `MC_PERF_PACKAGE` if the app is installed under another package.
- Applied the same fix to the chat's top bar (green dot). `top-bar-motion.js`
  wrote `transform`/`opacity` on every frame straight onto the glass bubble, its
  ring and the four glass buttons (back, name, memory, options), restyling their
  gradients, shadows and pseudo-elements. The bubble, the ring and each button now
  sit inside plain boxes (`.mc-bar-bubble`/`.mc-bar-ring` and their `-face`
  elements in `glass.css`; each `[data-bar-item]` is now a `div` around its button
  in `ChatView.jsx`). The animation moves the box while the glass stays still
  inside it, and the layout is unchanged. Measured on the phone when pulling and
  releasing the dot: elements restyled per frame 18 → 8, style recalculation over
  8 cycles 2.8 s → 1.2 s, frames drawn over 40 cycles 2,849 → 5,827 (the animation
  used to lose about half of its frames) and frames missing their deadline
  9.1% → 5.8%.
- Known: a spike of about 10–14 ms remains at the start and end of the top bar
  animation, when the `mc-bar-animating` class on the `<header>` flips
  `pointer-events` (inherited, so the style of about 65 elements is recalculated at
  once). It does not affect the middle of the animation. About 250 raster tasks per
  cycle and about 1 ms/frame of painting also remain in the side menu, which is the
  next target if the phone still heats up.

### Server logs, memory and CPU diet — 2026-10-13

With the encrypted vault, the whole SQLite database lives in memory and every
`Immediate` write serializes, encrypts and rewrites all of it, so every byte of
diagnostic data kept in the database costs RAM permanently and I/O on each write.
The response-plan order is unchanged: `[PLANO DA RESPOSTA]` still goes before the
current message.

- Server-sent events:
  - the context report is now sent only in the `ack`, and the `context` event is
    emitted only when the report changes (before, it was repeated on every text
    delta and twice in the first frame);
  - the replay `ack` no longer carries `content` or `usage`, only IDs, mode,
    status and revision;
  - the delta is sliced by a remembered UTF-16 → byte offset instead of rescanning
    the whole buffer on every wake, which was O(n²) over a full reply;
  - the 2 s checkpoint only writes when the text has grown.
- Vault writes: `ProviderCheck` is now `Derived` and no longer bumps the
  revision, so it does not trigger an extra full vault rewrite and a conversation
  reload on the client after each reply. The redundant first `SetContext` per turn
  was removed.
- Embeddings: the vector BLOB is decoded straight to `f32` (`rows_with_vector`)
  instead of being turned into one JSON `Value` per byte, which made a 4 KB vector
  take about 130 KB while searching.
- `router_log`: filters in SQL (`model`, `instr`, `LIMIT 20`) and parses the logged
  requests with a typed struct and `RawValue`, instead of loading up to 60 rows of
  up to 512 KB as full `Value` trees on each of up to 5 attempts.
- Permanent database size:
  - `versions.usage_json` now stores only a UI summary; the full diagnostic data
    stays in `generations` and is pruned along with `request_json`/`context_json`.
    The idempotent `usage_summary_v1` migration slims existing rows, and the prune
    also summarizes;
  - the context report stores only counts; the lists of included memory/episode
    IDs, the embedding model and the sync data are kept only with
    `MC_DEBUG_CONTEXT=1`;
  - upstream error messages are clipped to 300 characters, as `jobs.error`
    already was. `vault-check` prints only the error category.
- Logging: `tracing` now emits a few events without conversation content (default
  filter `warn,modularchat_server=info`). The main binary writes logs to stderr and
  leaves stdout for the banner and the `snapshot`/`vault-check` JSON. A vault write
  failure still reaches stderr (`eprintln!`) when there is no `tracing` subscriber.
- CPU and allocations:
  - `context::assemble` no longer clones pairs, candidates, episodes, relationships
    and threads on each step of the compression ladder; a test over 6,000 random
    cases produced output byte-identical to the previous version;
  - the message list no longer runs N+1 queries or `SELECT *`;
  - `route-validation.json` is read again only when its modification time changes;
  - the review schema is parsed once (`OnceLock`);
  - `/models` and `/presets` cache the upstream `/models` answer for 60 s.
- Fixed `retrieve` being very slow on long conversations: the `active` CTE built
  from `json_each` was recomputed on every join comparison. It is now
  `MATERIALIZED`, which took the search from 25 s to 57 ms with 720 turns in a debug
  build and keeps it well inside the 6 s limit on context enrichment.
- `listCast` returns the **active** user persona first.
- `Cargo.toml`: `serde_json` with the `raw_value` feature.
- Memory extraction no longer gets slower on every turn (`store/context.rs`,
  `store/memory.rs`, `store/mod.rs`):
  - the timeline cache keeps the snapshots under a chained fingerprint
    (`Timeline`), so a new turn reuses the snapshots already in memory and only
    derives the new one, instead of rereading and reparsing all of them;
  - the context receives only the timeline summary (`summary()`); the full view
    (`view()`) is built only for the memory screen, with the same output as before;
  - eligibility went from 3 queries on the per-extraction path to 1
    (`active_path` + `Eligibility::from_path`);
  - a 720-turn simulation dropped from 87 s to 34 s in a debug build.
- The Rust build directory can live outside the project. The tests,
  `scripts/benchmark-context.mjs` and `start-server.ps1` find the executables
  through `cargo metadata` (new `tests/rust-target.js`), which honors
  `CARGO_TARGET_DIR` and `build.target-dir` in a `.cargo/config.toml`; the
  `MC_CONTRACT_EXE`/`MC_SERVER_EXE` overrides still win and the default remains
  `server-rust/target`. This lets a cloud-sync client be kept away from the files
  the linker writes, which caused intermittent LNK1104/LNK1201 errors. The README
  was updated.
- Tests: new `server-rust/tests/log_diet.rs`; `tests/memory.test.js` expects a
  sorted list to match the sorted result; the `waitFor` in `tests/api.test.js` was
  raised from 5 s to 10 s because the provider check retries for about 6 s.
- Removed the stray `package.json` at the repository root, a loose copy of
  `Modular-Mobile-Chat/package.json` whose scripts pointed to paths that do not
  exist at the root.
- Not done: the duplicated candidate fields (`content`/`text`, `sourceSeq`/`seq`,
  `sourceInteractionId`/`interactionId`) are still read by `context.rs`, the tests
  and the extraction prompt.

### Response limits, local memory model and UI fluidity — 2026-10-13

- Removed the yellow notice about the character ceiling being exceeded
  (`ChatView.jsx`, obsolete string removed from `en.json`). When the server's
  character ceiling is reached, the reply already ends at its last complete
  sentence. The notice now appears only when the **provider** truncates by tokens,
  i.e. when the reply is actually incomplete.
- The size limit is now given to the model **before** the user's message. A new
  `[PLANO DA RESPOSTA]` block (`context.rs`) is placed ahead of the message in the
  final turn, after the story context. It states the size target/ceiling and the
  visible token budget, the talk/narration composition, the monologue limit and
  the turn pace, and tells the model to decide what fits before writing. The
  `[Lembrete …]` after the message is shorter (language, format, where to start,
  agency) and points back to the plan. The system prompt keeps the mandatory limit.
- Stronger default local memory model (`local.rs`):
  - default is now **Qwen3.5-9B-Q4_K_M**, with an automatic fallback to
    `Qwen3.5-4B-Q5_K_M` when the 9B file is missing;
  - GPU/RAM split is automatic through `--fit` (`-ngl auto`): it fills the VRAM
    that fits, keeping a margin of 768 MiB (`LOCAL_FIT_MARGIN_MIB`), and puts the
    rest in RAM; the second attempt is CPU only;
  - context raised from 8192 to 16384 (`LOCAL_CHAT_CTX`);
  - the per-request deadline is configurable with `LOCAL_CHAT_TIMEOUT_S` (default
    600 s, previously a fixed 240 s). The 9B partly runs on the CPU on small GPUs
    and is slower than the 4B; set `LOCAL_CHAT_MODEL` to the 4B file to go back.
  - `scripts/download-memory-models.py` now downloads the 9B and the README
    variables table was updated.
- Fixed two bugs in the memory job queue:
  - a timeout was treated as "model unavailable", so a slow extraction returned
    the job to `pending` forever with no failure limit and blocked the queue on
    every 30 s cycle. It is now a normal error: retry with a smaller context, then
    `failed` after 3 attempts (`local.rs`);
  - waiting for the model to load or become available consumed attempts, so jobs
    ended up processed at reduced/minimal context or marked `failed`. A new
    `DeferJob` operation (`jobs.rs`, `store/jobs.rs`, `store/mod.rs`) returns the
    job to the queue and refunds the attempt.
- UI fluidity:
  - top bar (`top-bar-motion.js`, `glass.css`): the soap bubble no longer uses
    `backdrop-filter`, and the bar's islands drop the blur while animating and get
    it back at rest, since re-blurring every frame dropped the animation to a few
    frames; finger movements are coalesced into one write per frame;
  - `drawer-motion.js`: the first frame of every spring (drawer, sheets, top bar,
    elastic) was a repeated frame because of a negative `dt`; `frameDt` now always
    advances one frame. Drawer and sheet drags are also coalesced to one write per
    frame;
  - side drawer (`Staircase` in `drawer-motion.js`, `SettingsDrawer.jsx`,
    `drawer.css`): the menu bubbles move as a chain of springs (critically damped,
    about 60 ms of lag per link):
    - when pulling open, the **top** row leads and each row below chases the one
      above it; when retracting, the **bottom** row leads and each row above chases
      the one below, so the top leaves last and the menu is only unmounted when the
      last row is out;
    - the tip of the staircase is always the top or the bottom, never the middle,
      even when the direction is reversed mid-gesture; the leader only switches
      once the finger has really turned (about 20 px), not on every jitter;
    - while a finger holds the menu, the staircase is never unmounted mid-gesture,
      even when every bubble has caught up with the panel at one end. It used to be
      unmounted and remounted several times per second during quick back-and-forth
      drags (rows measured again, the widened box toggled, causing relayouts and
      bubbles jumping to the panel); it now unmounts only after release;
    - each bubble's opacity follows its own position (fainter near "closed");
    - no clipping: while moving, the list's clip box is widened beyond the panel
      (`mc-stair-free` class, without changing the rows' layout and without a
      scrollbar), so bubbles outside the panel are not cut by a straight edge;
    - only transform and opacity are animated, only for rows on screen, and
      nothing is left applied at rest.

    Earlier versions (delay tied to the opening progress, then a 32 ms delay line
    and a per-row wait of 55 ms) were imperceptible or stepped, so they were
    replaced;
  - `elastic.js`: when the finger reversed direction while stretched, the stretch
    dropped to 0 in one frame (a jump of up to 48 px); it now returns with a spring
    from where it is. In lists that do not scroll (the drawer menu) the stretch is
    a continuous function of the finger through zero. Grabbing the content while a
    spring is running continues from the current offset, and letting go no longer
    cuts off a spring that is still running.
- Tests: `server-rust/tests/context_contracts.rs` checks the order context → plan →
  message → reminder; `tests/api.test.js` checks that the final turn starts with
  `[PLANO DA RESPOSTA]` and that the message follows `[FIM DO PLANO]`;
  `tests/drawer-motion.test.js` covers the staircase (top-to-bottom cascade,
  reaching the panel, closing together, nothing left at rest) and the first frame
  of the springs.

### Home screen and chat interface — 2026-10-13

- Removed the purple dot over the "Go to end" arrow in the chat
  (`ChatView.jsx`). The arrow behaves as before: it appears when the view is not
  at the end of the conversation or when new text arrives.
- Added a connection indicator to the home screen title bubble, in the same
  style as the chat's `mc-bar-dot`: green when the last request to the PC
  succeeded, gray when offline (the app shows the copy saved on the device) and
  pulsing while checking. It has accessible labels ("Connected to the PC",
  "No connection to the PC", "Checking connection"), translated to English. The
  new `status` state (`checking`/`online`/`offline`) in `App.jsx` is refreshed on
  every list load: on launch, on returning to the app, on server events and on
  pull to refresh.
- Added pull to refresh to the chat list. With the list at the top, pulling down
  shows a glass bubble with a refresh icon that grows and rotates with the pull
  and turns lilac at the trigger point (about 96 px). Releasing past it discards
  the cached address choice (local or DuckDNS), checks the connection again and
  reloads the chat list and the indicator; releasing earlier only cancels. Touch
  listeners are passive, so native scrolling and the elastic overscroll are
  unchanged, and the gesture does not re-render the list on every move. Animations
  are disabled when the system "reduce motion" setting is on.

### Menu smoothness — 2026-10-13

- Fixed the stutter in the side menu when scrolling up and down, caused by the
  elastic physics shared by all lists (`elastic.js`):
  - the compositing layer was created and destroyed several times per gesture
    because `will-change` was toggled whenever the stretch crossed zero;
  - the movement was written on every touch event, out of step with the display,
    at subpixel positions, and the items were measured again with
    `getComputedStyle` each time;
  - touching during the bounce reset the offset at once, making the content jump
    under the finger.
- Touch moves are now coalesced into a single write per frame
  (`requestAnimationFrame`), the offset is aligned to physical pixels, elements
  are measured once per gesture, and the compositing layer is kept for the whole
  gesture and released only when the content is back at rest. Touching during the
  bounce now catches the content where it is.
- `drawer.css`: the menu page and sheet content (`.mc-elastic-wrapper`) has a
  permanent compositing layer, and the menu list no longer passes scrolling on to
  the chat behind it (`overscroll-behavior: contain`).

### Approximate length target — 2026-10-13

- Fixed the **Approximate target** mode cutting replies in the middle of a word
  with no clear notice. The server and the token budget used the target itself as
  a hard ceiling, so a reply with a target of 1,600 or 1,800 was stored with
  exactly that many characters and the "length" status. The **Up to this size**
  mode is unchanged.
- The approximate target now has an acceptable range of 85%–125% of the chosen
  size and a cut-off at 135% of it, for any size. For example, 2,000 gives a range
  of 1,700–2,500 and a cut-off at 2,700; 8,000 gives 6,800–10,000 and a cut-off
  at 10,800.
  - Prompt: "around N, acceptable range X–Y; it is a target, not a ceiling; end on
    a complete sentence; never go past Z". The mandatory limit line also uses Z.
  - API budget (`max_tokens`) is computed from the cut-off, so the provider does
    not stop a reply that is still within the range.
  - The style review accepts the whole range; previously anything above the
    target counted as an overrun.
  - If the text reaches the cut-off, the reply ends on the last complete sentence
    (or paragraph) instead of mid-word, as long as that sentence is in the second
    half of the text; otherwise the text is kept as received. This applies to
    both modes.
  - The warning is now a yellow box with an icon inside the message itself. It
    shows the ceiling that was reached ("went past the ceiling of 2,700
    characters and was ended on the last complete sentence. Tap Continue to
    carry on or increase the size in Style and limits") or that the provider
    stopped on tokens. It used to be a small line under the message.
  - Style and limits: the explanatory text shows the range and cut-off computed
    for the chosen size.
- The storage limit for **model replies** rose from 8,000 to **10,800** characters
  (8,000 + 35%, constant `REPLY_STORE_LIMIT`). It applies when a generation is
  saved, when it is finalized and when a reply is edited manually, and the app
  editor accepts 10,800 for replies. Unchanged: the user message limit (6,000)
  and the maximum selectable size (8,000).
- Files: `rules.rs`, `presets.rs`, `context.rs`, `style_policy.rs`,
  `store/turns.rs`, `generation.rs`, `ChatView.jsx`, `StyleForm.jsx` and
  `locales/en.json`. Tests: `response_controls.rs` covers the target limits, the
  budget over the cut-off, the accepted range and the cut at the last sentence;
  `contracts.rs` stores up to 10,800 and rejects 10,801; `api.test.js` covers the
  new range and an end-to-end case with a target of 500.
- These changes were ported from a validated copy of the project; the tests and
  builds were not rerun in this repository.

### README presentation — 2026-10-13

- Incorporated the supplied visual structure: a greeting and two original
  centered images, followed by the title and the updated documentation. Removed
  the duplicated presentation and the Unicode spaces used for alignment.
- Kept the current features and instructions for languages, controls, host,
  providers, GLM and Rust evaluation. Fixed the Android section that still
  described a direct HTTP connection, aligning it with the HTTPS gateway and
  certificate trust.
- Reconciled the README after an integration conflict: removed markers and diff
  fragments that had ended up in the text; recovered the complete provider/preset
  examples, the project structure and the security notes, keeping the original
  images, the two languages and the HTTPS guidance.

### Languages and visual controls — 2026-10-13

- Added the interface translation to Brazilian Portuguese and English, with
  immediate updates, the local `mc.language` preference, synchronization between
  tabs and Android biometric texts. Conversation content, character sheets,
  presets and reply language rules are not changed by the preference.
- Replaced the native language/memory type selectors and the color dialog with
  sheets that use the app's glass style, palette and buttons. The custom color
  keeps HEX input and hue, saturation and lightness controls.
- Delete/clear confirmations now use app sheets, cancel with Back/Escape and run
  only after confirmation. Sheet editing errors appear on the page itself. Added
  keyboard focus and dialog semantics to the sheets; the top layer receives
  Escape/Tab.
- Fixed the overlap of sheets opened inside cards: they are now rendered above
  the whole screen, so the controls that follow can no longer cover the selector.
  The new panels use more opaque glass for clear reading.
- Adjusted the native Android theme to the app's dark and lavender colors,
  including biometric prompts, preserving the system's strong authentication.
- Updated the README for both languages and centered the icon greeting/images with
  GitHub-compatible HTML.

### Private host and menu — 2026-10-13

- Incorporated generic HTTPS hosting support with a Caddy template, the browser's
  own login, Bearer token verification in the backend and blocking of pairing
  code creation through the proxy.
- Fixed relative login redirects in the Caddy template with an explicit matcher
  and preserved the Android client's CORS preflight checks.
- Added Windows helpers to prepare/control Caddy, update DuckDNS and manage only
  the IPv4 TCP 80/443 forwardings that belong to the configuration. Personal
  domain, IP, subnet, directory and credentials were not imported.
- Added the `-Loopback` option to run Rust behind the proxy without exposing it to
  the LAN.
- The Android connection now accepts local and remote HTTPS addresses of the same
  PC, with bounded probes, a choice shared for up to 30 seconds and re-evaluation
  on resume, on network changes and on failures. POSTs and open streams keep their
  destination and are not retried by endpoint selection.
- Android blocks external HTTP and mixed content. Private CA trust is optional and
  restricted to the configured host, generated outside the versioned files; no CA
  from the source host or private key ships in the default package. The app's
  policy takes precedence over the plugins' HTTP configuration in the merged
  manifest.
- Ported the final side menu fix: softer spring, a 12-pixel opening threshold,
  controls excluded from the edge gesture, cleanup of old events and protection
  against animation after destruction. Preserved opening by button, Back, drag,
  bottom sheets and existing styles.
- Updated the README with portable instructions, certificate
  requirements, local pairing and CGNAT/IPv6 limits. Deliveries and private
  settings of the source installation do not represent an installation of this
  project.
- Added isolated checks for selection, cancellation, POST preservation, the menu,
  host parameters, Android resources and the optional Caddy gateway.
- Verified the web build, translations/interpolation, color conversion, menu flows
  in a headless browser, the isolated Caddy gateway and Java/Android resource
  compilation in the default and optional CA modes. Installation on a device,
  issuance of public certificates, DNS and real port forwarding were not run in
  this update.

### Added — 2026-10-13

- Project changelog and an access link in the README.
- Rust migration policy in the README, with priorities, risks and criteria for
  accepting future changes.

### Assessed — 2026-10-13

- Confirmed in the code that the HTTP API, generation/SSE, context, memory, jobs,
  SQLite persistence and the encrypted vault are already implemented in Rust.
- Identified as candidates for future assessment: model installation/verification,
  parts of the Windows launcher and intensive tests/benchmarks that currently use
  Node-to-Rust communication.
- The scene parser was considered a conditional candidate for Rust/WebAssembly,
  only if client-side measurements show a bottleneck and a gain over the full
  path.
- Recommended keeping React, gestures/DOM, client transport, browser cache and the
  Android Keystore/biometric integrations in the current technologies.
- No runtime code migration was applied in this review. Performance, RAM or VRAM
  gains from a future migration have not been demonstrated.

### Changed — 2026-10-13

- Documented the assessment priorities: recover the missing test fixture, measure
  the current bottlenecks, assess the model installer, reduce IPC in intensive
  tests and only then consider the launcher and the Wasm parser.

### Known issues — 2026-10-13

- `tests/fixtures/world-card.txt` is empty in this copy of the project. The Rust
  test `structured_card_matches_world_contract` fails because it cannot find the
  expected characters. The original fictional character sheet must be recovered
  before claiming that the test base is fully green.
