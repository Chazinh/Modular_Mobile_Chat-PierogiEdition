# ModularChat 5.1.2 — Pierogi Edition

ModularChat 5.1.2 (Pierogi Edition) eliminates mobile chat-open frame drops with a pure 120 Hz GPU-compositor transition, upgrades scene-image feedback and controls with a `+1` completion pulse, micro attachment counter, anti-misclick spacing, and modern icon-only viewer actions including image deletion, and moves custom `core-prompt.txt` overrides strictly to runtime (`DATA_DIR/core-prompt.txt`) while optimizing the default core prompt by ~41%.

#### Fixes & Improvements

- **120 Hz GPU-Composited Chat-Open Transition (`client/src/{press-feedback.js,App.jsx,components/ChatView.jsx}`)**
  - Replaced main-thread `borderRadius` and `boxShadow` per-frame repaints in `expandChatBox()` / `computeExpandFrames()` with pure GPU-compositor `transform` + `opacity` keyframes (`CHAT_OPEN_SPRING = { k: 460, c: 40 }`, ~`280 ms`) plus a single-raster GPU rim overlay (`computeRimFrames()`).
  - Kept `ChatList` visibly painted underneath `.mc-chat` (`z-[35]`) during `chatTransitioning` instead of tearing down its layout tree on frame 0, hiding it cleanly once the animation settles.
  - Kept `cachedChat()` and `getChat()` running concurrently during the expansion while gating heavy React commits (`setChat`, `loadCast`, `watchProviderCatalog`) via `whenTransitionIdle()`, starting with a compact `16`-message initial slice (widening to `40` after idle) and preventing the empty-chat prompt from flashing before messages load.

- **Scene Image Feedback, Anti-Misclick Spacing & Modern Viewer with Delete (`server-rust/src/{image_gen.rs,api.rs}`, `client/src/{components/ChatView.jsx,components/SceneImageModal.jsx,index.css,locales/en.json}`)**
  - Added a GPU-animated `+1` pulse (`mc-img-plus-one`) above the message scene-image icon whenever a new image finishes generating (button click or `{IMG}` trigger), plus a persistent micro count badge (`mc-img-count-badge`: `1`, `2`, `3`…) showing attached images ready to open.
  - Added `14 px` separation (`mc-chat-action-image:not(:last-child)`) between the scene-image icon and Continue / Regenerate to prevent accidental thumb misclicks.
  - Redesigned `SceneImageModal` actions into circular smoked-plum acrylic icon buttons: **Delete (`Trash2`, with confirmation, ObjectURL cache eviction, and live SSE `message_image` removal sync)** on the left, and **Regenerate (`RefreshCw`, auto-advancing to the newly generated image)** + **Save to Gallery (`Download` / `Check`)** on the right.

- **Runtime `DATA_DIR/core-prompt.txt` Loading & Core Prompt Optimization (`server-rust/src/{context.rs,api.rs,core-prompt.example.txt}`)**
  - Replaced compile-time `include_str!("core-prompt.txt")` with the generic `core-prompt.example.txt` template plus live runtime loading of `DATA_DIR/core-prompt.txt` (or `MC_CORE_PROMPT_FILE`), ensuring personal prompt overrides are never embedded into public `.exe` or `.apk` release binaries.
  - Deduplicated 7 redundant rule repetitions inside `core-prompt.example.txt`, cutting system-prompt overhead by **~41%** (`7.28 KB -> 4.30 KB`, saving ~750 tokens per turn) while preserving every narrative, continuity, and factual-vs-spoken discipline rule.

#### Verification Summary

- JavaScript unit & anti-regression suites (including `regression-chat-open-smoothness.test.js`, `press-feedback.test.js`, `regression-v502-client-ux.test.js`, `regression-v510-ui-crop-composer-images.test.js`, `regression-v511-storage-and-devices.test.js`, `mobile-sync.test.js`, `identity-hygiene.test.js`, `autohost-ui.test.js`, `i18n.test.js`): **100% passed**.
- Rust test suites: `server-rust` **132/132 lib tests passed** + `adversarial_m4_probes` passed, `launcher-rust` **27/27 passed**, `installer-rust` **5/5 passed**.
- Android JVM unit tests (`:app:testReleaseUnitTest`), ARM64 `libmodularchat_server.so` (NDK `28.2.13676358`), and APK v2 signature verification (`apksigner`): **100% passed**.
- Local PC upgrade (`%LOCALAPPDATA%\ModularChat`): silent installer verified (`version: 5.1.2`), `--smoke-test` `exit=0`, Desktop shortcut `ModularChat 5.1.2.lnk` verified, personal vault untouched.
- Android APK (`arm64-v8a`, `versionCode=133`, signed): installed via `adb install -r` on `RXCY503028R` (`SM_A566E`), cold launch verified, `0` crashes in `logcat`.

#### Artifacts

- Windows Installer: `ModularChat-5.1.2-Setup.exe` (`SHA256: 3C174A92D8C98B16CF4BC865CAC6F8B3EE68FA45877F5111E3731C436ED03D9F`, 11.66 MB)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: 05E9EB007A2B557D74D92AB0F59AEA7521C75AE58E3332C3310B388203901B76`, 5.20 MB)
- Android APK (`arm64-v8a`, `versionCode=133`, signed): `ModularChat-5.1.2-android.apk` (`SHA256: 3C1E0BF2C214B2254F988D9AF25B76ADD87A6063B34E4AE12E64A880E207E077`, 14.58 MB, `15286347` bytes)
