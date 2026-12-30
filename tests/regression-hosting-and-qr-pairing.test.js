import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {
  buildHostingViewModel,
  canDeleteHostEntry,
  clearPcHostMeta,
  extractLanIpFromUrl,
  extractPairingFromLocation,
  filterRemovablePairedDevices,
  isBuiltInLocalHostDevice,
  loadPcHostMeta,
  mergePcHealthMeta,
  normalizeMacAddress,
  parsePairingPayload,
  savePcHostMeta,
  stripPairingParamsFromUrl,
} from '../client/src/hosting-pairing.js';
import { api } from '../client/src/api.js';

function memStorage() {
  const map = new Map();
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, String(v)),
    removeItem: (k) => map.delete(k),
  };
}

test('QR pairing parser: canonical PC Manager URL with LAN IP, code, name, and optional MAC', () => {
  const basic = parsePairingPayload('http://192.168.1.10:3000/?pair=123456&name=MyPC');
  assert.equal(basic.ok, true);
  assert.equal(basic.url, 'http://192.168.1.10:3000');
  assert.equal(basic.code, '123456');
  assert.equal(basic.name, 'MyPC');
  assert.equal(basic.lanIp, '192.168.1.10');
  assert.equal(basic.mac, '');

  const withMac = parsePairingPayload('http://192.168.1.10:3000/?pair=042918&name=Studio%20PC&mac=aa%3Abb%3Acc%3Add%3Aee%3Aff');
  assert.equal(withMac.ok, true);
  assert.equal(withMac.code, '042918');
  assert.equal(withMac.name, 'Studio PC');
  assert.equal(withMac.lanIp, '192.168.1.10');
  assert.equal(withMac.mac, 'AA:BB:CC:DD:EE:FF');

  const httpsRemote = parsePairingPayload('https://chat.example.com/?pair=987654&name=HomeServer');
  assert.equal(httpsRemote.ok, true);
  assert.equal(httpsRemote.url, 'https://chat.example.com');
  assert.equal(httpsRemote.code, '987654');
  assert.equal(httpsRemote.name, 'HomeServer');
});

test('QR pairing parser: modularchat:// deep-link scheme variants', () => {
  const deepLink = parsePairingPayload(
    'modularchat://pair?url=http%3A%2F%2F192.168.1.10%3A3000&code=123456&name=Workstation&mac=11-22-33-44-55-66'
  );
  assert.equal(deepLink.ok, true);
  assert.equal(deepLink.url, 'http://192.168.1.10:3000');
  assert.equal(deepLink.code, '123456');
  assert.equal(deepLink.name, 'Workstation');
  assert.equal(deepLink.lanIp, '192.168.1.10');
  assert.equal(deepLink.mac, '11:22:33:44:55:66');

  const hostDeepLink = parsePairingPayload('modularchat://10.0.0.42:3000/?pair=654321&name=LabPC');
  assert.equal(hostDeepLink.ok, true);
  assert.equal(hostDeepLink.url, 'http://10.0.0.42:3000');
  assert.equal(hostDeepLink.code, '654321');
  assert.equal(hostDeepLink.name, 'LabPC');
  assert.equal(hostDeepLink.lanIp, '10.0.0.42');
});

test('QR pairing parser: JSON payload and alias fields', () => {
  const jsonText = parsePairingPayload(JSON.stringify({
    url: 'http://192.168.0.55:3000',
    code: '246810',
    name: 'Pierogi-PC',
    mac: 'de:ad:be:ef:01:02',
  }));
  assert.equal(jsonText.ok, true);
  assert.equal(jsonText.url, 'http://192.168.0.55:3000');
  assert.equal(jsonText.code, '246810');
  assert.equal(jsonText.name, 'Pierogi-PC');
  assert.equal(jsonText.lanIp, '192.168.0.55');
  assert.equal(jsonText.mac, 'DE:AD:BE:EF:01:02');

  const aliases = parsePairingPayload(JSON.stringify({
    server: '192.168.0.55:3000',
    pair: 7788,
    hostName: 'GamingRig',
    macAddress: 'AA-BB-CC-11-22-33',
  }));
  assert.equal(aliases.ok, true);
  assert.equal(aliases.url, 'http://192.168.0.55:3000');
  assert.equal(aliases.code, '007788');
  assert.equal(aliases.name, 'GamingRig');
  assert.equal(aliases.mac, 'AA:BB:CC:11:22:33');
});

test('QR pairing parser: rejects invalid, loopback, unencrypted public HTTP, credentialed, and malformed payloads', () => {
  const invalidCases = [
    '',
    '   ',
    null,
    undefined,
    'not a url',
    'http://192.168.1.10:3000/',
    'http://192.168.1.10:3000/?pair=12345',
    'http://192.168.1.10:3000/?pair=abcdef',
    'http://127.0.0.1:3000/?pair=123456&name=Local',
    'http://localhost:3000/?pair=123456&name=Local',
    'http://8.8.8.8:3000/?pair=123456&name=PublicHttp',
    'http://evil.example.com/?pair=123456&name=PublicHttp',
    'http://user:pass@192.168.1.10:3000/?pair=123456',
    '{bad json',
    '{"url":"http://192.168.1.10:3000","code":"abc"}',
    '{"url":"http://127.0.0.1:3000","code":"123456"}',
    'modularchat://pair?code=123456',
    'modularchat://pair?url=http://192.168.1.10:3000',
  ];
  for (const raw of invalidCases) {
    const res = parsePairingPayload(raw);
    assert.equal(res.ok, false, `expected rejection for: ${String(raw)}`);
    assert.ok(res.error && res.error.length > 0);
  }
});

test('URL pairing bootstrap extracts pairing query and strips one-time params cleanly', () => {
  const href = 'http://192.168.1.10:3000/?pair=123456&name=MyPC&mac=AA%3ABB%3ACC%3ADD%3AEE%3AFF&keep=1#section';
  const parsed = extractPairingFromLocation(href, { native: false });
  assert.equal(parsed.url, 'http://192.168.1.10:3000');
  assert.equal(parsed.code, '123456');
  assert.equal(parsed.name, 'MyPC');
  assert.equal(parsed.mac, 'AA:BB:CC:DD:EE:FF');

  assert.equal(stripPairingParamsFromUrl(href), '/?keep=1#section');
  assert.equal(stripPairingParamsFromUrl('http://192.168.1.10:3000/?pair=123456&name=MyPC'), '/');
  assert.equal(extractPairingFromLocation('http://192.168.1.10:3000/'), null);
});

test('Hosting protection: built-in local / Android local host is NEVER listed as removable and deletion is blocked', async () => {
  const localCandidates = [
    { id: 'dev-1', name: 'Android local' },
    { id: 'dev-2', name: '  android   LOCAL  ' },
    { id: 'local', name: 'Qualquer nome' },
    { id: 'dev-3', kind: 'local', name: 'Device' },
    { id: 'dev-4', builtIn: true, name: 'Embedded' },
    { id: 'dev-5', name: 'Host Android' },
    { id: 'dev-6', name: 'Aparelho Android' },
  ];

  for (const entry of localCandidates) {
    assert.equal(isBuiltInLocalHostDevice(entry), true, `must detect built-in local host: ${JSON.stringify(entry)}`);
    assert.equal(canDeleteHostEntry(entry), false, `must block deleting built-in local host: ${JSON.stringify(entry)}`);
  }

  const externalPhone = { id: 'dev-phone-1', name: 'Celular Android', last_seen_at: '2026-12-29T10:00:00Z' };
  const externalBrowser = { id: 'dev-web-2', name: 'Navegador', last_seen_at: '2026-12-29T11:00:00Z' };
  const revokedPhone = { id: 'dev-old-3', name: 'Old Phone', revoked_at: '2026-12-28T10:00:00Z' };

  assert.equal(isBuiltInLocalHostDevice(externalPhone), false);
  assert.equal(canDeleteHostEntry(externalPhone), true);

  // Filtering on PC origin removes Android local and revoked rows, keeping real paired clients
  const filteredPc = filterRemovablePairedDevices(
    [...localCandidates, externalPhone, externalBrowser, revokedPhone],
    { originKind: 'pc' }
  );
  assert.deepEqual(filteredPc.map((d) => d.id), ['dev-phone-1', 'dev-web-2']);

  // Filtering on embedded Android local origin returns [] so local host NEVER shows up with delete button
  const filteredLocal = filterRemovablePairedDevices(
    [{ id: 'dev-1', name: 'Android local' }],
    { originKind: 'local' }
  );
  assert.deepEqual(filteredLocal, []);

  // Client API guard blocks deleting built-in local host before touching network
  await assert.rejects(
    api.revokeDevice('local'),
    (err) => err.status === 403 && err.code === 'PROTECTED_LOCAL_HOST'
  );
  await assert.rejects(
    api.revokeDevice('dev-1', { device: { id: 'dev-1', name: 'Android local' } }),
    (err) => err.status === 403 && err.code === 'PROTECTED_LOCAL_HOST'
  );
});

test('Hosting view model: displays connected PC host with name, LAN IP, and MAC while hiding Android local', () => {
  const storage = memStorage();
  savePcHostMeta({
    server: 'http://192.168.1.10:3000',
    name: 'DESKTOP-PIEROGI',
    lanIp: '192.168.1.10',
    mac: 'aa-bb-cc-dd-ee-ff',
  }, storage);

  const pcMeta = loadPcHostMeta(storage);
  assert.equal(pcMeta.name, 'DESKTOP-PIEROGI');
  assert.equal(pcMeta.lanIp, '192.168.1.10');
  assert.equal(pcMeta.mac, 'AA:BB:CC:DD:EE:FF');

  // Connected to PC on Android
  const connectedModel = buildHostingViewModel({
    isNative: true,
    kind: 'pc',
    activeServer: 'http://192.168.1.10:3000',
    connection: { local: 'http://192.168.1.10:3000', remote: 'https://chat.example.com' },
    pcMeta,
    pairedDevices: [
      { id: 'dev-local', name: 'Android local' },
      { id: 'dev-phone', name: 'Celular Android' },
    ],
    originKind: 'pc',
  });

  assert.equal(connectedModel.hosts.length, 1);
  assert.equal(connectedModel.hosts[0].kind, 'pc');
  assert.equal(connectedModel.hosts[0].name, 'DESKTOP-PIEROGI');
  assert.equal(connectedModel.hosts[0].lanIp, '192.168.1.10');
  assert.equal(connectedModel.hosts[0].mac, 'AA:BB:CC:DD:EE:FF');
  assert.equal(connectedModel.hosts[0].connected, true);
  assert.equal(connectedModel.hosts.some(isBuiltInLocalHostDevice), false);
  assert.deepEqual(connectedModel.pairedDevices.map((d) => d.id), ['dev-phone']);
  assert.equal(connectedModel.localFallback.active, false);
  assert.equal(connectedModel.localFallback.removable, false);

  // Offline fallback on Android with saved PC metadata: PC still visible (offline), Android local NOT listed as host
  const offlineModel = buildHostingViewModel({
    isNative: true,
    kind: 'local',
    activeServer: 'http://127.0.0.1:3011',
    connection: { local: 'http://192.168.1.10:3000', remote: '' },
    pcMeta,
    pairedDevices: [{ id: 'dev-local', name: 'Android local' }],
    originKind: 'local',
  });

  assert.equal(offlineModel.hosts.length, 1);
  assert.equal(offlineModel.hosts[0].name, 'DESKTOP-PIEROGI');
  assert.equal(offlineModel.hosts[0].lanIp, '192.168.1.10');
  assert.equal(offlineModel.hosts[0].mac, 'AA:BB:CC:DD:EE:FF');
  assert.equal(offlineModel.hosts[0].connected, false);
  assert.equal(offlineModel.hosts.some(isBuiltInLocalHostDevice), false);
  assert.deepEqual(offlineModel.pairedDevices, []);
  assert.equal(offlineModel.localFallback.active, true);
  assert.equal(offlineModel.localFallback.removable, false);

  // Fresh Android install with no PC configured: zero hosts and zero deletable devices
  clearPcHostMeta(storage);
  assert.equal(loadPcHostMeta(storage), null);
  const freshModel = buildHostingViewModel({
    isNative: true,
    kind: 'local',
    activeServer: 'http://127.0.0.1:3011',
    connection: { local: '', remote: '' },
    pcMeta: null,
    pairedDevices: [{ id: 'dev-local', name: 'Android local' }],
    originKind: 'local',
  });
  assert.deepEqual(freshModel.hosts, []);
  assert.deepEqual(freshModel.pairedDevices, []);
  assert.equal(freshModel.localFallback.active, true);
  assert.equal(freshModel.localFallback.removable, false);
});

test('PC health metadata merge updates MAC/IP/hostname and resets cleanly on PC switch', () => {
  const storage = memStorage();
  const first = mergePcHealthMeta('http://192.168.1.10:3000', {
    hostName: 'PC-ALPHA',
    lanIp: '192.168.1.10',
    macAddress: '00:11:22:33:44:55',
  }, storage);
  assert.equal(first.name, 'PC-ALPHA');
  assert.equal(first.lanIp, '192.168.1.10');
  assert.equal(first.mac, '00:11:22:33:44:55');

  // Switching to a different PC clears old MAC instead of leaking PC-ALPHA's MAC
  const second = mergePcHealthMeta('http://192.168.1.99:3000', {
    hostName: 'PC-BETA',
    lanIp: '192.168.1.99',
  }, storage);
  assert.equal(second.name, 'PC-BETA');
  assert.equal(second.lanIp, '192.168.1.99');
  assert.equal(second.mac, '');

  assert.equal(normalizeMacAddress('00:00:00:00:00:00'), '');
  assert.equal(normalizeMacAddress('not-a-mac'), '');
  assert.equal(extractLanIpFromUrl('http://127.0.0.1:3011'), '');
  assert.equal(extractLanIpFromUrl('http://192.168.1.99:3000'), '192.168.1.99');
});

test('UI & Android wiring regression checks for Hosting, QR Scanner, and One-Tap Accept Pairing', async () => {
  const read = (p) => fs.readFile(new URL(`../${p}`, import.meta.url), 'utf8');
  const [pairedDevices, hostingPanel, homeDrawer, globalSettings, serverSetup, appSrc, manifest] = await Promise.all([
    read('client/src/components/PairedDevices.jsx'),
    read('client/src/components/HostingPanel.jsx'),
    read('client/src/components/HomeDrawer.jsx'),
    read('client/src/components/GlobalSettings.jsx'),
    read('client/src/components/ServerSetup.jsx'),
    read('client/src/App.jsx'),
    read('client/android/app/src/main/AndroidManifest.xml'),
  ]);

  // PairedDevices enforces filtering & non-deletion of built-in local host
  assert.match(pairedDevices, /filterRemovablePairedDevices/);
  assert.match(pairedDevices, /canDeleteHostEntry/);

  // HostingPanel renders PC host IP/MAC, QR scanner button, and one-tap confirmation modal
  assert.match(hostingPanel, /buildHostingViewModel/);
  assert.match(hostingPanel, /Escanear QR Code/);
  assert.match(hostingPanel, /QrScannerModal/);
  assert.match(hostingPanel, /QrPairingConfirmModal/);
  assert.match(hostingPanel, /IP LAN:/);
  assert.match(hostingPanel, /MAC:/);

  // HomeDrawer & GlobalSettings use HostingPanel
  assert.match(homeDrawer, /<HostingPanel/);
  assert.match(globalSettings, /<HostingPanel/);

  // ServerSetup includes QR scanner & one-tap confirmation
  assert.match(serverSetup, /Escanear QR Code/);
  assert.match(serverSetup, /QrPairingConfirmModal/);

  // App.jsx bootstraps ?pair=... URL params and Capacitor appUrlOpen into QrPairingConfirmModal
  assert.match(appSrc, /extractPairingFromLocation/);
  assert.match(appSrc, /stripPairingParamsFromUrl/);
  assert.match(appSrc, /QrPairingConfirmModal/);
  assert.match(appSrc, /appUrlOpen/);

  // AndroidManifest includes optional CAMERA permission & modularchat://pair deep-link filter
  assert.match(manifest, /android\.permission\.CAMERA/);
  assert.match(manifest, /android\.hardware\.camera" android:required="false"/);
  assert.match(manifest, /android:scheme="modularchat" android:host="pair"/);
});
