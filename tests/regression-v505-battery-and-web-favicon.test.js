import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import { createServerConnection } from '../client/src/server-connection.js';
import { createApiTransport } from '../client/src/api.js';
import { savePcHostMeta, mergePcHealthMeta, PC_HOST_META_KEY } from '../client/src/hosting-pairing.js';
import { APP_ICONS, ICON_VERSION, faviconHref } from '../client/src/app-icon.js';

const localPc = 'http://192.168.1.50:3000';
const embeddedTarget = { server: 'http://127.0.0.1:3011', token: 'local-secret', kind: 'local' };

test('v5.0.5 Battery Fix 1 (CSS/GPU 120Hz): no 3x gradient overdraw, opaque message cards, lighter blur, hidden top-bar pill off GPU', async () => {
  const [glassCss, drawerCss, indexCss, indexHtml] = await Promise.all([
    fs.readFile(new URL('../client/src/glass.css', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/drawer.css', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/index.css', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/index.html', import.meta.url), 'utf8'),
  ]);

  // html/body paint solid base color only; active screen wrappers paint --mc-bg-grad once (no 3x stacked full-screen overdraw)
  assert.doesNotMatch(indexHtml, /<body[^>]*bg-bgDark/, '<body> must not stack bg-bgDark gradient behind full-screen views');
  assert.match(glassCss, /html,\s*[\r\n]+body\s*\{\s*background-color:/);
  assert.doesNotMatch(glassCss, /html,\s*[\r\n]+body,\s*[\r\n]+\.bg-bgDark/);

  // Backdrop blur tuned down from 20px/22px/18px -> 12px (~64% fewer GPU blur samples at 120 Hz)
  assert.match(glassCss, /\.mc-glass-pill,\s*[\r\n]+\.mc-glass\s*\{[\s\S]*?backdrop-filter:\s*blur\(12px\)/);
  assert.doesNotMatch(glassCss, /blur\(20px\)/);
  assert.doesNotMatch(drawerCss, /\.mc-drawer-group\s*\{[^}]*backdrop-filter/, '5 stacked drawer groups over dark scrim must not run GPU blur');
  assert.match(indexCss, /\.bg-sheet\s*\{[\s\S]*?backdrop-filter:\s*blur\(12px\)/);
  assert.match(indexCss, /\.mc-desktop-header\s*\{[\s\S]*?backdrop-filter:\s*blur\(12px\)/);

  // Hidden stealth top-bar pill disables visibility & backdrop-filter at rest (zero idle GPU RenderSurface)
  assert.match(glassCss, /\.mc-bar-peek-shell\s*\{[^}]*visibility:\s*hidden;/);
  assert.match(glassCss, /\.mc-bar-peek-shell:not\(\.mc-bar-peek-visible\)\s+\.mc-bar-handle\s*\{[^}]*backdrop-filter:\s*none;/);
  const bubbleRule = glassCss.match(/\.mc-bar-bubble,\s*[\r\n]+\.mc-bar-ring\s*\{[^}]*\}/);
  assert.ok(bubbleRule, 'soap bubble/ring CSS rule must exist');
  assert.doesNotMatch(bubbleRule[0], /will-change:/, 'idle bubble/ring must not pin permanent GPU will-change layers');

  // Message cards use opaque composite plum RGB so Chromium/Skia enables opaque occlusion culling during scroll
  const asstRule = indexCss.match(/\.mc-assistant-card\s*\{[^}]*\}/);
  const userRule = indexCss.match(/\.mc-user-bubble\s*\{[^}]*\}/);
  assert.ok(asstRule && userRule);
  assert.doesNotMatch(asstRule[0], /background:\s*rgb\([^)]*\/\s*\.68\)/, '.mc-assistant-card must be opaque for occlusion culling');
  assert.doesNotMatch(userRule[0], /background:\s*rgb\([^)]*\/\s*\.34\)/, '.mc-user-bubble must be opaque for occlusion culling');
});

test('v5.0.5 Battery Fix 2 (Storage I/O): mergePcHealthMeta/savePcHostMeta skips redundant localStorage writes when metadata is unchanged', () => {
  const data = new Map();
  let writes = 0;
  const storage = {
    getItem: (k) => data.get(k) || null,
    setItem: (k, v) => { writes++; data.set(k, v); },
    removeItem: (k) => data.delete(k),
  };

  // First health probe writes metadata once
  mergePcHealthMeta(localPc, { hostName: 'CHA-PC', lanIp: '192.168.1.50', macAddress: 'AA:BB:CC:DD:EE:FF' }, storage);
  assert.equal(writes, 1);
  const firstRaw = data.get(PC_HOST_META_KEY);

  // Repeated periodic /api/health polls with identical metadata must perform ZERO localStorage writes
  for (let i = 0; i < 10; i++) {
    mergePcHealthMeta(localPc, { hostName: 'CHA-PC', lanIp: '192.168.1.50', macAddress: 'aa-bb-cc-dd-ee-ff' }, storage);
  }
  assert.equal(writes, 1, 'identical periodic health metadata must not trigger synchronous localStorage commits');
  assert.equal(data.get(PC_HOST_META_KEY), firstRaw);

  // Real change (e.g. new LAN IP) persists immediately
  savePcHostMeta({ server: 'http://192.168.1.51:3000', lanIp: '192.168.1.51', name: 'CHA-PC', mac: 'AA:BB:CC:DD:EE:FF' }, storage);
  assert.equal(writes, 2);
});

test('v5.0.5 Battery Fix 3 (Wi-Fi Radio): recent PC traffic skips redundant 25s /api/health probe, and App.jsx closes background SSE after 90s grace', async () => {
  const data = new Map([['mc.connection', JSON.stringify({ local: localPc, remote: '' })]]);
  const storage = {
    getItem: (k) => data.get(k) || null,
    setItem: (k, v) => data.set(k, v),
    removeItem: (k) => data.delete(k),
  };
  let now = 1000;
  let probes = 0;
  let seq = 0;
  const jobs = new Map();
  const timers = {
    setTimeout: (fn, ms) => { jobs.set(++seq, { fn, ms }); return seq; },
    clearTimeout: (id) => jobs.delete(id),
  };
  const connection = createServerConnection({
    storage,
    native: () => true,
    mode: 'auto',
    token: () => 'pc-token',
    embedded: { target: () => embeddedTarget, activate: async () => {}, standby: async () => {}, invalidateLifecycle: () => {} },
    now: () => now,
    timers,
    fetch: async () => { probes++; return Response.json({ ok: true, name: 'modularchat', encrypted: true }); },
    sync: async () => ({ converged: true }),
  });

  const win = new EventTarget();
  const doc = new EventTarget();
  doc.visibilityState = 'visible';
  const nav = { onLine: true, connection: new EventTarget() };
  const stop = connection.start({ window: win, document: doc, navigator: nav });

  const runTimer = async (ms) => {
    const entry = [...jobs].find(([, j]) => j.ms === ms);
    assert.ok(entry, `expected timer ${ms}ms`);
    jobs.delete(entry[0]);
    await entry[1].fn();
  };

  await runTimer(0);
  assert.equal(probes, 1);

  // Active PC request confirms PC alive at t=20000 -> next 25s periodic tick at t=26000 skips redundant /api/health
  now = 20000;
  connection.confirmPcAlive();
  now = 26000;
  await runTimer(25000);
  assert.equal(probes, 1, 'recent confirmed PC traffic must skip redundant periodic /api/health probe');

  // Once idle past PC_HEARTBEAT_MS (t=51000), periodic /api/health probe resumes normally
  now = 51000;
  await runTimer(25000);
  assert.equal(probes, 2, 'idle PC past 25s window must still probe /api/health');

  // createApiTransport invokes alive() after a successful PC request
  let aliveCalls = 0;
  const transport = createApiTransport({
    acquire: async () => ({ server: localPc, token: 'pc-token', kind: 'pc', release() {} }),
    fetch: async () => Response.json({ ok: true }),
    failed: () => {},
    auth: () => {},
    alive: () => { aliveCalls++; },
  });
  await transport.request('GET', '/api/chats');
  assert.equal(aliveCalls, 1, 'successful PC API response must refresh alive proof');

  // App.jsx closes background SSE on Android after bounded 90s grace window instead of keeping it open forever
  const appSrc = await fs.readFile(new URL('../client/src/App.jsx', import.meta.url), 'utf8');
  assert.match(appSrc, /BG_SSE_GRACE_MS\s*=\s*90000/);
  assert.match(appSrc, /if \(document\.visibilityState === 'hidden'\) \{ ac\?\.abort\(\); ac = null; \}/);

  // Full-vault mirror sync interval stretched 10x (60s -> 600s active, 5m -> 30m idle) to stop 409 MB vault re-encryption every minute
  const connSrc = await fs.readFile(new URL('../client/src/server-connection.js', import.meta.url), 'utf8');
  assert.match(connSrc, /PC_SYNC_INTERVAL_MS\s*=\s*600000/);
  assert.match(connSrc, /PC_IDLE_SYNC_INTERVAL_MS\s*=\s*1800000/);

  // LocalHostService parks embedded loopback host (POST /api/local/standby) when idle background window expires
  const svcSrc = await fs.readFile(new URL('../client/android/app/src/main/java/io/github/modularchat/pierogiedition/LocalHostService.java', import.meta.url), 'utf8');
  assert.match(svcSrc, /requestLocalStandby\(\)/);
  assert.match(svcSrc, /\/api\/local\/standby/);

  stop();
});

test('v5.0.5 Web Favicon Fix: Plum Pierogi favicon.ico exists, index.html & manifest.json & app-icon.js use versioned cache-busted icons', async () => {
  const [indexHtml, manifestRaw, appSrc, icoStat, srcIcoStat] = await Promise.all([
    fs.readFile(new URL('../client/index.html', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/public/manifest.json', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/App.jsx', import.meta.url), 'utf8'),
    fs.stat(new URL('../client/public/favicon.ico', import.meta.url)),
    fs.stat(new URL('../assets/pierogi.ico', import.meta.url)),
  ]);

  assert.equal(icoStat.size, srcIcoStat.size, 'client/public/favicon.ico must match updated Plum Pierogi assets/pierogi.ico');
  assert.ok(icoStat.size > 10000, 'favicon.ico must be a valid multi-resolution icon');

  assert.match(indexHtml, new RegExp(`href="/icons/pierogi-dark-tile-192\\.png\\?v=${ICON_VERSION.replaceAll('.', '\\.')}"`));
  assert.match(indexHtml, new RegExp(`href="/favicon\\.ico\\?v=${ICON_VERSION.replaceAll('.', '\\.')}"`));
  assert.match(indexHtml, new RegExp(`href="/manifest\\.json\\?v=${ICON_VERSION.replaceAll('.', '\\.')}"`));

  const manifest = JSON.parse(manifestRaw);
  assert.equal(manifest.background_color, '#100b10');
  assert.equal(manifest.theme_color, '#100b10');
  assert.doesNotMatch(manifest.description, /Ã/, 'manifest.json must not contain mojibake');
  assert.ok(manifest.icons.some((i) => i.src.includes(`?v=${ICON_VERSION}`)));

  assert.equal(faviconHref(APP_ICONS[0]), `/icons/pierogi-dark-tile-192.png?v=${ICON_VERSION}`);
  assert.match(appSrc, new RegExp(`/icons/pierogi-dark-tile-192\\.png\\?v=${ICON_VERSION.replaceAll('.', '\\.')}`));
});
