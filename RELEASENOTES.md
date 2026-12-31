# ModularChat 5.0.7 — Pierogi Edition

ModularChat 5.0.7 (Pierogi Edition) fixes early factual-vs-spoken coherence regressions in long-context roleplay memory, eliminates selective amnesia for characters physically present in a scene, prevents debunked threads from lingering across turns or persistent Antigravity ACP sessions, fixes `[M#]` index collisions under chronological memory sorting, and adds desktop web quality-of-life upgrades (green PC status dot, drag-resizable sidebar, and chat-only zoom).

#### Fixes & Improvements

- **Occurred Facts vs. Spoken Hypotheses/Bluffs (`server-rust/src/{extraction-prompt.txt,extraction-schema.json,jobs.rs,context.rs}`)**
  - Separated physical scene facts (narration and actions) from spoken hypotheses, conditionals (e.g., *"could have opened the window"*), bluffs, and opinions across extraction prompts, episodic summarization/reduction prompts, and per-turn context reminders.
  - Reordered `extraction-schema.json` enums to lead with `EVENT` and `private` and bounded `facts` (`maxItems: 6`), `open_threads` (`maxItems: 3`), and `resolved_threads` (`maxItems: 6`) to prevent 4B local extractors from collapsing every turn into `CHARACTER_FACT`/`public` noise; raised desktop `level 0` `chunk_size` from `4000` to `6000` chars so multi-part turns stay intact.

- **Scene Witness Completeness & Debunked Thread Cleanup (`server-rust/src/{jobs.rs,store/memory.rs}`)**
  - Fixed witness attribution so all physically present characters (not explicitly marked `unaware`) receive `knows (witnessed)` on non-`SECRET` scene facts, canonicalizing short first names against `present` while keeping absent characters and `SECRET` facts strictly isolated against metagaming.
  - Reordered `apply_extraction` to resolve `resolvedThreads` (with `overlap >= 0.65` and normalized substring matching) before inserting `openThreads` and blocked same-turn reopening of just-resolved/debunked threads.

- **History Ladder & Persistent Antigravity ACP Delta Hardening (`server-rust/src/{context.rs,antigravity.rs}`)**
  - Fixed `context::assemble` stalling at `level = 0` when `available.len() < ladder[1]`, stepping cleanly to the next strictly smaller rung under `softLimit` pressure.
  - Assigned session-stable `[M#]` indices across persistent Antigravity ACP sessions so chronological memory sorting never reassigns `[M1]`/`[M2]` mid-session, scoped incremental closed-world rules to newly delivered `[Mi]`, and emitted explicit thread-closure notifications whenever previously open threads are resolved or debunked.

- **Desktop Web UX Upgrades (`client/src/`)**
  - Fixed the desktop browser status dot staying amber by treating `'browser'` PC sessions as connected green (`mc-on`).
  - Added a drag-resizable desktop sidebar divider (`220–560 px`, persisted in `mc.desktopSidebarWidth`) and chat-pane-only zoom (`Ctrl/Cmd + / - / 0` and `Ctrl + wheel`, `70%–200%`, persisted in `mc.desktopChatZoom`).

- **Fresh Windows PC & Android ARM64 Builds**
  - Recompiled `modularchat-server.exe`, `ModularChat.exe`, `ModularChat-5.0.7-Setup.exe`, and embedded Android ARM64 `libmodularchat_server.so` (NDK `28.2.13676358`, 16 KiB ELF LOAD alignment) + signed `ModularChat-5.0.7-android.apk` (`versionCode=130`).

#### Verification Summary

- Local 4B extraction validation (`DeepSeek-V4-Pro-Qwen3.5-4B`) on live benchmark turns (counterfactual window speech, shootout numbers, bluff confession & pronoun disambiguation, thread resolution): verified counterfactual preservation, correct subject/addressee attribution, clean `EVENT`/`private` classification, and debunked thread closure.
- Rust test suites: `server-rust` **199/199 passed** (`120` lib including stable ACP `[M#]` and resolved-thread unit tests + `79` memory/context/ACP/presence/cohesion/disambiguation regression tests including `regression_factual_memory_and_acp_coherence`), `launcher-rust` **passed**, `installer-rust` **5/5 passed**.
- Android JVM unit tests (`:app:testReleaseUnitTest`) & signing (`apksigner` v2): **100% passed**.
- Silent `%TEMP%` sandbox install & `ModularChat.exe --smoke-test`: passed (`26` files including `index-B30GKZED.js`, `0` personal files bundled, `exit=0`).
- Android APK (`arm64-v8a`, `versionCode=130`, signed): installed in-place via `adb install -r` on `RXCY503028R` (`SM_A566E`), cold launch `424 ms`, `0` crashes in `logcat`.
- Local PC upgrade (`C:\Users\Administrator\AppData\Local\ModularChat`): `install-manifest.json` `"version": "5.0.7"`, `D:\ModularChat\data` preserved untouched.

#### Artifacts

- Windows Installer: `ModularChat-5.0.7-Setup.exe` (`SHA256: 7061D9EA93DC7BBC46BAD67A08F26D092181483B0F24A199B1ED4ADBA1F17BCB`, 11.49 MB, `12045312` bytes)
- Windows Standalone PC Server Manager: `ModularChat.exe` (`SHA256: DE5D33990975950B3DEEAFE75737DD09CE0A076C2842309E68BCADC271F15B44`, 5.00 MB, `5239296` bytes)
- Android APK (`arm64-v8a`, `versionCode=130`, signed): `ModularChat-5.0.7-android.apk` (`SHA256: 59A1B8E5B03839658D1AA1FA3805681AD8781B35DF068116B0D3BA45EB24F082`, 14.51 MB, `15215147` bytes)
