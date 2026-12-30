import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import React from '../client/node_modules/react/index.js';
import { createServerConnection } from '../client/src/server-connection.js';
import { createApiTransport, ApiError } from '../client/src/api.js';
import { useResume } from '../client/src/lifecycle.js';

const localPc = 'http://192.168.1.50:3000';
const embeddedTarget = { server: 'http://127.0.0.1:3011', token: 'local-secret', kind: 'local' };

function createPcFixture(overrides = {}) {
  const data = new Map();
  const statuses = [];
  const changes = [];
  const lifecycle = [];
  data.set('mc.connection', JSON.stringify({ local: localPc, remote: '' }));
  const storage = {
    getItem: (k) => data.get(k) || null,
    setItem: (k, v) => data.set(k, v),
    removeItem: (k) => data.delete(k),
  };
  const embedded = {
    target: () => embeddedTarget,
    activate: async () => lifecycle.push('activate'),
    standby: async () => lifecycle.push('standby'),
  };
  const connection = createServerConnection({
    storage,
    native: () => true,
    mode: 'auto',
    token: () => 'pc-token',
    embedded,
    sync: async () => ({ converged: true }),
    onStatus: (s) => statuses.push(s),
    onChange: (server, detail) => changes.push({ server, ...detail }),
    ...overrides,
  });
  return { connection, data, statuses, changes, lifecycle };
}

test('v5.0.3 Fix 1 (App.jsx): refresh() nunca abre ConnectionLossModal diretamente e confirma PC vivo no SSE', async () => {
  const app = await fs.readFile(new URL('../client/src/App.jsx', import.meta.url), 'utf8');
  const refreshMatch = app.match(/const refresh = useCallback\([\s\S]*?\n  \}\), \[archivedView, query\]\);/);
  assert.ok(refreshMatch, 'refresh() deve existir em App.jsx');
  const refreshBody = refreshMatch[0];
  const catchMatch = refreshBody.match(/\} catch \(e\) \{[\s\S]*?\} finally \{/);
  assert.ok(catchMatch, 'bloco catch de refresh() deve existir');
  assert.doesNotMatch(catchMatch[0], /setConnectionLossOpen\(true\)/, 'ConnectionLossModal só pode abrir via mc:pc-connection-lost');
  assert.match(catchMatch[0], /config\.kind === 'pc' && hasListed\.current && !e\.status/, 'falha transitória no PC deve manter lista e tentar retry suave');
  assert.match(catchMatch[0], /setTimeout\(refresh,\s*2500\)/, 'falha transitória deve agendar retry suave de 2500ms');

  // ConnectionLossModal permanece ligado exclusivamente ao evento mc:pc-connection-lost
  assert.match(app, /window\.addEventListener\('mc:pc-connection-lost',\s*onLoss\)/);

  // subscribeEvents deve confirmar PC vivo e limpar offline antes de ignorar 'hello'
  const subMatch = app.match(/api\.subscribeEvents\(\(ev\) => \{[\s\S]*?\}, ac\.signal\);/);
  assert.ok(subMatch, 'subscribeEvents callback deve existir');
  const confirmIdx = subMatch[0].indexOf('confirmPcAlive()');
  const helloIdx = subMatch[0].indexOf("if (ev.type === 'hello') return;");
  assert.ok(confirmIdx >= 0 && confirmIdx < helloIdx, 'confirmPcAlive() deve rodar mesmo para evento hello');
  assert.match(subMatch[0], /setOffline\(false\)/, 'tráfego SSE vivo deve limpar banner offline obsoleto');
});

test('v5.0.3 Fix 2 (server-connection.js): rajadas < 2500ms não queimam PC_MAX_MISSES; 3 falhas espaçadas emitem PC_CONNECTION_LOST', async () => {
  let now = 1000;
  let probeOk = true;
  let seq = 0;
  const scheduled = new Map();
  const timers = {
    setTimeout: (fn, ms) => { scheduled.set(++seq, { fn, ms }); return seq; },
    clearTimeout: (id) => scheduled.delete(id),
  };
  let hang = false;
  const f = createPcFixture({
    now: () => now,
    timers,
    fetch: async (_url, options) => {
      if (hang) {
        return new Promise((_, reject) => options.signal.addEventListener('abort', () => reject(options.signal.reason), { once: true }));
      }
      if (!probeOk) throw new TypeError('Wi-Fi blip');
      return Response.json({ ok: true, name: 'modularchat', encrypted: true });
    },
  });

  // Conecta ao PC
  assert.equal((await f.connection.resolveTarget()).kind, 'pc');

  // Confirma timeout de sondagem de 5000ms para PC ativo
  now = 30000;
  hang = true;
  const p = f.connection.resolveTarget(undefined, { fresh: true });
  const probeTimer = [...scheduled.values()][0];
  assert.equal(probeTimer.ms, 5000, 'PC_ACTIVE_TIMEOUT_MS deve ser 5000ms');
  probeTimer.fn();
  assert.equal((await p).kind, 'pc');
  hang = false;

  // Rajada de 5 falhas em < 50ms após o primeiro miss (t = 30000..30050):
  // NÃO pode queimar as 3 falhas nem emitir PC_CONNECTION_LOST
  probeOk = false;
  for (const t of [30010, 30020, 30030, 30040, 30050, 32499]) {
    now = t;
    assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'pc', `rajada em t=${t} não pode derrubar PC`);
  }
  assert.equal(f.statuses.some((s) => s.code === 'PC_CONNECTION_LOST'), false);

  // 2ª falha espaçada (>= 2500ms após o 1º miss em 30000) -> ainda mantém PC
  now = 32500;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'pc');
  assert.equal(f.statuses.some((s) => s.code === 'PC_CONNECTION_LOST'), false);

  // Rajada logo após o 2º miss -> ainda não cai
  now = 33000;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'pc');
  assert.equal(f.statuses.some((s) => s.code === 'PC_CONNECTION_LOST'), false);

  // 3ª falha real espaçada (>= 2500ms após o 2º miss em 32500) -> emite PC_CONNECTION_LOST e cai para local
  now = 35000;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'local');
  assert.equal(f.statuses.some((s) => s.code === 'PC_CONNECTION_LOST'), true);
});

test('v5.0.3 Fix 2 (server-connection.js): confirmPcAlive() zera pcMisses e estende validUntil; softInvalidate() segura estampida por 1500ms', async () => {
  let now = 1000;
  let probeOk = true;
  let probeCalls = 0;
  const f = createPcFixture({
    now: () => now,
    fetch: async () => {
      probeCalls++;
      if (!probeOk) throw new TypeError('blip');
      return Response.json({ ok: true, name: 'modularchat', encrypted: true });
    },
  });

  // Conecta ao PC em t = 1000 (lastProbeAt = 1000, validUntil = 26000)
  assert.equal((await f.connection.resolveTarget()).kind, 'pc');
  assert.equal(probeCalls, 1);

  // softInvalidate() 100ms depois da última sondagem deve limitar validUntil a lastProbeAt + 1500 (2500), não 0
  now = 1100;
  f.connection.softInvalidate();
  assert.equal((await f.connection.resolveTarget()).kind, 'pc');
  assert.equal(probeCalls, 1, 'não deve disparar nova sondagem dentro da janela de 1500ms');

  // Após 1500ms (t = 2500), sondagem volta a ser permitida
  now = 2500;
  probeOk = false;
  assert.equal((await f.connection.resolveTarget()).kind, 'pc'); // miss 1 em t = 2500
  assert.equal(probeCalls, 2);

  // 2º miss em t = 5000
  now = 5000;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'pc');
  assert.equal(probeCalls, 3);

  // Tráfego SSE vivo confirma PC vivo -> zera pcMisses e estende validUntil até 5000 + 25000 = 30000
  f.connection.confirmPcAlive();
  const callsAfterConfirm = probeCalls;
  now = 29000;
  assert.equal((await f.connection.resolveTarget()).kind, 'pc');
  assert.equal(probeCalls, callsAfterConfirm, 'confirmPcAlive() deve estender validUntil por PC_HEARTBEAT_MS');

  // Como pcMisses foi zerado, 2 novas falhas espaçadas ainda NÃO derrubam o PC
  now = 31000;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'pc');
  now = 34000;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'pc');
  assert.equal(f.statuses.some((s) => s.code === 'PC_CONNECTION_LOST'), false, 'confirmPcAlive() deve ter zerado pcMisses');
});

test('v5.0.3 Fix 3 (api.js): GET retenta 2x com backoff [350, 1000], atrasa failed(), tolera TimeoutError e nunca retenta escritas', async () => {
  // 1. GET com 2 falhas transitórias e sucesso na 3ª tentativa
  const delays = [];
  let sends = 0;
  let failedCalls = 0;
  const failedAtSend = [];
  const transport = createApiTransport({
    acquire: async () => ({ server: localPc, token: 'pc-token', kind: 'pc', release() {} }),
    failed: () => { failedCalls++; failedAtSend.push(sends); },
    auth() {},
    retryDelay: async (ms) => { delays.push(ms); },
    fetch: async () => {
      sends++;
      if (sends === 1) throw new TypeError('stale keep-alive socket reset');
      if (sends === 2) throw new DOMException('timed out', 'TimeoutError'); // code === 23 numérico!
      return Response.json({ ok: true, attempt: sends });
    },
  });

  const data = await transport.request('GET', '/api/chats');
  assert.deepEqual(data, { ok: true, attempt: 3 });
  assert.equal(sends, 3);
  assert.deepEqual(delays, [350, 1000]);
  assert.deepEqual(failedAtSend, [2], 'não deve chamar failed() no primeiro reset transitório');

  // 2. GET esgota as 2 retries e falha após 3 envios
  delays.length = 0; sends = 0; failedCalls = 0;
  const failingTransport = createApiTransport({
    acquire: async () => ({ server: localPc, token: 'pc-token', kind: 'pc', release() {} }),
    failed: () => { failedCalls++; },
    auth() {},
    retryDelay: async (ms) => { delays.push(ms); },
    fetch: async () => { sends++; throw new TypeError('offline'); },
  });
  await assert.rejects(failingTransport.request('GET', '/api/chats'), /Sem conexão/);
  assert.equal(sends, 3);
  assert.deepEqual(delays, [350, 1000]);
  assert.equal(failedCalls, 2, 'chama failed() apenas a partir da falha de retry');

  // 3. HTTP >= 400 (ApiError) e erros de controle não são retentados
  sends = 0;
  const httpErrTransport = createApiTransport({
    acquire: async () => ({ server: localPc, token: 'pc-token', kind: 'pc', release() {} }),
    failed: () => {},
    auth() {},
    retryDelay: async () => { assert.fail('não deve fazer backoff em HTTP 500'); },
    fetch: async () => { sends++; return Response.json({ error: 'erro interno' }, { status: 500 }); },
  });
  await assert.rejects(httpErrTransport.request('GET', '/api/chats'), (err) => err instanceof ApiError && err.status === 500);
  assert.equal(sends, 1);

  for (const code of ['STALE_CONNECTION', 'ORIGIN_CHANGED', 'PC_UNPAIRED', 'UNPAIRED']) {
    let tries = 0;
    const codeTransport = createApiTransport({
      acquire: async () => { tries++; throw Object.assign(new Error(code), { code }); },
      failed: () => { assert.fail(`não deve chamar failed() em ${code}`); },
      retryDelay: async () => { assert.fail(`não deve retentar ${code}`); },
    });
    await assert.rejects(codeTransport.request('GET', '/api/chats'), { code });
    assert.equal(tries, 1);
  }

  // 4. POST / PUT / DELETE nunca retentam
  for (const method of ['POST', 'PUT', 'DELETE']) {
    let writeSends = 0;
    let writeFailed = 0;
    const writeTransport = createApiTransport({
      acquire: async () => ({ server: localPc, token: 'pc-token', kind: 'pc', release() {} }),
      failed: () => { writeFailed++; },
      auth() {},
      retryDelay: async () => { assert.fail(`${method} nunca deve retentar`); },
      fetch: async () => { writeSends++; throw new TypeError('connection dropped'); },
    });
    await assert.rejects(writeTransport.request(method, '/api/chats', { x: 1 }), /Sem conexão/);
    assert.equal(writeSends, 1);
    assert.equal(writeFailed, 1);
  }

  // 5. Abort do chamador (options.signal) interrompe imediatamente sem retry nem failed()
  const ac = new AbortController();
  let abortSends = 0;
  let abortFailed = 0;
  const abortTransport = createApiTransport({
    acquire: async () => ({ server: localPc, token: 'pc-token', kind: 'pc', release() {} }),
    failed: () => { abortFailed++; },
    auth() {},
    retryDelay: async () => { assert.fail('não deve retentar após abort do chamador'); },
    fetch: async () => {
      abortSends++;
      ac.abort(new DOMException('user cancelled', 'AbortError'));
      throw new TypeError('aborted fetch');
    },
  });
  await assert.rejects(abortTransport.request('GET', '/api/chats', undefined, { signal: ac.signal }), { name: 'AbortError' });
  assert.equal(abortSends, 1);
  assert.equal(abortFailed, 0);

  // 6. Timeouts internos de 25000ms em request() e stream()
  const apiSrc = await fs.readFile(new URL('../client/src/api.js', import.meta.url), 'utf8');
  assert.match(apiSrc, /AbortSignal\.timeout\(25000\)/);
  assert.match(apiSrc, /setTimeout\(\(\) => handshake\.abort\(\),\s*25000\)/);
});

test('v5.0.3 Fix 4 (mobile-sync.js): timeout de sincronização aumentado para 45000ms', async () => {
  const syncSrc = await fs.readFile(new URL('../client/src/mobile-sync.js', import.meta.url), 'utf8');
  assert.match(syncSrc, /const timeout = AbortSignal\.timeout\(45000\);/);
  assert.doesNotMatch(syncSrc, /AbortSignal\.timeout\(15000\)/);
});

test('v5.0.3 Fix 5 (lifecycle.js): useResume coalesca visibilitychange + mc:resume + online dentro de 400ms', () => {
  const docListeners = new Map();
  const winListeners = new Map();
  const mockDoc = {
    visibilityState: 'hidden',
    addEventListener: (t, fn) => { (docListeners.get(t) || docListeners.set(t, new Set()).get(t)).add(fn); },
    removeEventListener: (t, fn) => { docListeners.get(t)?.delete(fn); },
    emit: (t) => { for (const fn of docListeners.get(t) || []) fn(); },
  };
  const mockWin = {
    addEventListener: (t, fn) => { (winListeners.get(t) || winListeners.set(t, new Set()).get(t)).add(fn); },
    removeEventListener: (t, fn) => { winListeners.get(t)?.delete(fn); },
    emit: (t) => { for (const fn of winListeners.get(t) || []) fn(); },
  };

  const origDoc = globalThis.document;
  const origWin = globalThis.window;
  const origNow = Date.now;
  let now = 10000;
  Date.now = () => now;
  globalThis.document = mockDoc;
  globalThis.window = mockWin;

  let cleanup = null;
  React.__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE.H = {
    useEffect: (fn) => { cleanup = fn(); },
  };

  try {
    let calls = 0;
    useResume(() => { calls++; });

    // Oculto não dispara nem consome janela
    mockDoc.visibilityState = 'hidden';
    mockDoc.emit('visibilitychange');
    assert.equal(calls, 0);

    // Retorno com rajada visibilitychange + mc:resume + online em < 400ms dispara apenas 1x
    mockDoc.visibilityState = 'visible';
    mockDoc.emit('visibilitychange');
    now = 10050;
    mockWin.emit('mc:resume');
    now = 10399;
    mockWin.emit('online');
    assert.equal(calls, 1, 'eventos dentro de 400ms devem coalescer em 1 único callback');

    // Após 400ms, novo evento volta a disparar
    now = 10400;
    mockWin.emit('mc:resume');
    assert.equal(calls, 2);

    cleanup();
    now = 12000;
    mockDoc.emit('visibilitychange');
    mockWin.emit('mc:resume');
    mockWin.emit('online');
    assert.equal(calls, 2);
  } finally {
    Date.now = origNow;
    if (origDoc) globalThis.document = origDoc; else delete globalThis.document;
    if (origWin) globalThis.window = origWin; else delete globalThis.window;
  }
});

test('v5.0.3 Fix 5 & 6 (ChatView.jsx + version bump 5.0.3)', async () => {
  const [chatView, rootPkg, clientPkg] = await Promise.all([
    fs.readFile(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../package.json', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/package.json', import.meta.url), 'utf8'),
  ]);

  assert.match(chatView, /!e\.status && chatRef\.current && config\.kind === 'pc' && !manual && !transientRetryRef\.current/);
  assert.match(chatView, /setTimeout\(\(\) => \{ load\(pending, \{ manual: true \}\); \},\s*1500\)/);
  assert.match(chatView, /if \(status === 'online'\)[\s\S]*?setOffline\(false\);/);
  assert.match(chatView, /if \(ev\.type !== 'disconnect' && ev\.type !== 'connection_lost'\)[\s\S]*?setOffline\(false\);/);
  assert.match(chatView, /onClick=\{\(\) => resume\(\{ manual: true \}\)\}/);
  const rootVer = JSON.parse(rootPkg).version;
  const clientVer = JSON.parse(clientPkg).version;
  assert.match(rootVer, /^5\.0\.\d+$/);
  assert.equal(clientVer, rootVer);
});
