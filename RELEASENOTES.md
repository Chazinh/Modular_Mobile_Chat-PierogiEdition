# ModularChat 5.0.2 — Pierogi Edition

ModularChat 5.0.2 (Pierogi Edition) is a targeted maintenance release delivering smoother Eye Care sliders, reliable chat-open navigation and restored open scaling, a more compact in-chat Regenerate / Continue bar, a true fullscreen mobile QR code scanner, flicker-free Persona editing, Plum Wine palette harmony across reconnection modals and focus outlines, and a cleaner PC Server Manager with an enlarged sidebar QR code.

#### Fixes & Improvements

- **Smooth Eye Care Sliders**
  - Cached applied `:root` CSS custom properties and coalesced slider updates on a single `requestAnimationFrame` pass so dragging brightness, warmth, or paper tone no longer stutters.
  - Isolated `EyeCareControls` inside both `HomeDrawer` and `GlobalSettings` with direct DOM label/preview updates during drags (zero parent React re-renders) and debounced persistence (`180 ms` plus release/unmount flush).

- **Chat-Open Reliability & Restored Open Animation**
  - Fixed a stale `popstate` race in `nav.js` where delayed `history.go(-n)` events from closing a previous view could dismiss a newly opened chat.
  - Removed `background-attachment: fixed` on transformed and mobile surfaces in `glass.css` and hardened `press-feedback.js` with zero-rect guards, pre-resolved RGB rim colors, and a fallback cleanup timer to restore smooth chat-open scaling.

- **Compact Message Action Bar**
  - Reduced the Regenerate / Continue action bar, version pill, and icon footprint inside assistant cards by roughly 30% (`25×25 px` buttons with generous invisible touch targets and tighter footer spacing).

- **Fullscreen Mobile QR Code Camera Scanner**
  - Rendered `QrScannerModal` via `createPortal` to `document.body` so it always covers the full viewport (`fixed inset-0`), even when opened from the side drawer.
  - Requested ideal `1920×1080` rear-camera video with continuous autofocus, auto-selected hardware zoom with a `1× / 1.8× / 2.5×` toggle pill, added a centered Plum Wine reticle with offscreen cropped-canvas fallback, compact bottom photo/paste actions, and full camera track cleanup on close or backgrounding.

- **Persona Editor Layout & Android Keyboard Stability**
  - Removed the forced full-height sheet layout so the editor wraps its content cleanly with no oversized empty area at the bottom, bounded the textarea height (`min-h-[112px] max-h-[34dvh]`), and disabled `backdrop-filter` on control/persona sheets and while focused to stop Android keyboard resize flickering.

- **Plum Wine Palette Harmony**
  - Updated the automatic Wi-Fi reconnection modal (`ConnectionLossModal.jsx`), `ModelManager.jsx` accents and shadows, and keyboard `button:focus-visible` outlines from leftover purple/violet tones to Plum Wine.

- **PC Server Manager Enlarged Sidebar QR & Duplicate Removal**
  - Removed the duplicate large QR pairing card from the **Accounts & Pairing** tab along with unused styles, DOM refs, and locale keys.
  - Widened the left sidebar (`286 px -> 316 px`) and stacked a 3.67× larger QR code vertically (`192×192 px` quiet-zone container / `184×184 px` SVG) with click-to-zoom (`288×288 px` modal), single-line PC Name/MAC metadata, and untruncated headers across `en`, `pt-BR`, and `zh-TW` at `1180×720` (125% DPI).

#### Verification Summary

- Client Node.js suite (`node --test tests/*.test.js`): **358 passed, 3 skipped** (59 failures solely from unbuilt `server-rust/target/debug/` contract binaries; zero JS logic failures); **14/14** passed on post-portal-fix targeted re-check.
- PC Server Manager (`launcher-rust`): **22/22 passed**.
- Windows Installer (`installer-rust`): **5/5 passed** (`%TEMP%` cleanup verified, seeded vault preserved byte-for-byte, zero personal files bundled).
- Headless Edge QA against rebuilt `client/dist/` (`index-BGeT1p63.js`) and `1180×720` @ 125% DPI PC Manager (`en`, `pt-BR`, `zh-TW`): passed with **0** uncaught/console errors.
- Android APK (`arm64-v8a`, `versionCode=125`, signed): ZIP bundle SHA-256 verified against `client/dist/`; in-place `adb install -r` upgrade and cold boot completed in `589 ms` with **0** crashes/ANRs.

#### Artifacts

- Windows Installer: `ModularChat-5.0.2-Setup.exe` (`SHA256: 1B729CE966116660FAA7F25304046AADB851786D5FB9160DD4C65B8E7F94249F`, 11.28 MB)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: B7CCC96C85B480E29E6FA20B060AC319417954AAE9C89D9222293CFC0ADBE816`, 4.94 MB)
- Android APK (`arm64-v8a`, `versionCode=125`, signed): `ModularChat-5.0.2-android.apk` (`SHA256: 0EE2CF4D2056313F85FB8A712C6A2DC400C74E375BC439C042FCBE9B3B82353A`, 14.34 MB)
