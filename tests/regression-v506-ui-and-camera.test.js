import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import { pickAdjacentVersion } from '../client/src/ui-helpers.js';

test('QR scanner suppresses Android WebView gray play-button placeholder before camera frames arrive', async () => {
  const [qrSrc, indexCss] = await Promise.all([
    fs.readFile(new URL('../client/src/components/QrScannerModal.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/index.css', import.meta.url), 'utf8'),
  ]);
  assert.match(qrSrc, /EMPTY_VIDEO_POSTER\s*=\s*'data:image\/gif;base64,R0lGODlhAQAB/);
  assert.match(qrSrc, /poster=\{EMPTY_VIDEO_POSTER\}/);
  assert.match(qrSrc, /controls=\{false\}/);
  assert.match(qrSrc, /disablePictureInPicture/);
  assert.match(qrSrc, /opacity:\s*videoReady\s*\?\s*1\s*:\s*0/);
  assert.match(qrSrc, /onLoadedData=/);
  assert.match(qrSrc, /onPlaying=/);
  assert.match(indexCss, /video::-webkit-media-controls-start-playback-button[\s\S]*display:\s*none\s*!important/);
});

test('QrPairingConfirmModal portals to document.body so side drawer never turns black behind it', async () => {
  const src = await fs.readFile(new URL('../client/src/components/QrPairingConfirmModal.jsx', import.meta.url), 'utf8');
  assert.match(src, /import\s*\{\s*createPortal\s*\}\s*from\s*'react-dom'/);
  assert.match(src, /createPortal\(modal,\s*document\.body\)/);
  assert.match(src, /z-\[95\]/);
  assert.doesNotMatch(src, /bg-black\/75/);
});

test('Persona editor provides generous writing area while keeping anti-flicker and auto sheet height', async () => {
  const [personaSrc, drawerCss] = await Promise.all([
    fs.readFile(new URL('../client/src/components/PersonaManager.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/drawer.css', import.meta.url), 'utf8'),
  ]);
  assert.match(personaSrc, /rows=\{10\}/);
  assert.match(personaSrc, /h-\[44dvh\]\s+min-h-\[220px\]\s+max-h-\[56dvh\]/);
  assert.doesNotMatch(personaSrc, /<Sheet[^>]*\bfull\b/);
  assert.match(drawerCss, /\.mc-sheet\.mc-persona-sheet\s*\{[\s\S]*height:\s*auto/);
});

test('pickAdjacentVersion cycles across 12+ regenerated versions cleanly and ignores generating rows', () => {
  const versions = Array.from({ length: 12 }, (_, idx) => ({
    id: `v${idx + 1}`,
    status: 'complete',
    selected: idx === 11,
  }));
  versions.push({ id: 'v13-inflight', status: 'generating', selected: false });

  assert.equal(pickAdjacentVersion(versions, 'v12', -1)?.id, 'v11');
  assert.equal(pickAdjacentVersion(versions, 'v12', 1)?.id, 'v1');
  assert.equal(pickAdjacentVersion(versions, 'v1', -1)?.id, 'v12');
  assert.equal(pickAdjacentVersion(versions, 'v1', 1)?.id, 'v2');
  assert.equal(pickAdjacentVersion(versions, null, -1)?.id, 'v11');
  assert.equal(pickAdjacentVersion([{ id: 'only', status: 'complete', selected: true }], 'only', 1), null);
});

test('ChatView exposes inline versionIndex/versionCount switcher and guards version/branch buttons', async () => {
  const [chatSrc, enJson] = await Promise.all([
    fs.readFile(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/locales/en.json', import.meta.url), 'utf8'),
  ]);
  assert.match(chatSrc, /pickAdjacentVersion/);
  assert.match(chatSrc, /async function switchVersion\(m,\s*delta\)/);
  assert.match(chatSrc, /currentVersion = m\.versionIndex \|\| m\.versionCount/);
  assert.match(chatSrc, /\{currentVersion\}\/\{m\.versionCount\}/);
  assert.match(chatSrc, /aria-label=\{tr\("Versão anterior"\)\}/);
  assert.match(chatSrc, /aria-label=\{tr\("Próxima versão"\)\}/);
  assert.match(chatSrc, /Alternativas desta resposta \(\{0\}\)/);
  assert.match(chatSrc, /disabled=\{busy \|\| offline\}\s+onClick=\{\(\) => onBranch\(m,\s*-1\)\}/);
  assert.match(enJson, /"Versão anterior":\s*"Previous version"/);
  assert.match(enJson, /"Próxima versão":\s*"Next version"/);
});

test('AutoHostStatus stays on the main screens and is never duplicated inside side drawers', async () => {
  const [homeDrawer, settingsDrawer, chatList, chatView] = await Promise.all([
    fs.readFile(new URL('../client/src/components/HomeDrawer.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/components/SettingsDrawer.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/components/ChatList.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8'),
  ]);
  assert.doesNotMatch(homeDrawer, /\bhostStatus\b/);
  assert.doesNotMatch(settingsDrawer, /\bhostStatus\b/);
  assert.match(chatList, /\{hostStatus && <div className="shrink-0 mb-3">\{hostStatus\}<\/div>\}/);
  assert.doesNotMatch(chatList, /<HomeDrawer[\s\S]*hostStatus=/);
  assert.doesNotMatch(chatView, /<SettingsDrawer[\s\S]*hostStatus=/);
});
