import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import { createServerConnection } from '../client/src/server-connection.js';
import { createApiTransport } from '../client/src/api.js';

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

test('Regressão: PC ativo usa timeout de 5000ms e resiste a oscilações transitórias de Wi-Fi sem cair para local', async () => {
  let now = 0;
  let seq = 0;
  const scheduled = new Map();
  const timers = {
    setTimeout: (fn, ms) => { scheduled.set(++seq, { fn, ms }); return seq; },
    clearTimeout: (id) => scheduled.delete(id),
  };
  let probeOutcome = 'ok';
  const f = createPcFixture({
    now: () => now,
    timers,
    fetch: async (_url, options) => {
      if (probeOutcome === 'hang') {
        return new Promise((_, reject) => options.signal.addEventListener('abort', () => reject(options.signal.reason), { once: true }));
      }
      if (probeOutcome === 'fail') throw new Error('Wi-Fi blip');
      return Response.json({ ok: true, name: 'modularchat', encrypted: true });
    },
  });

  // Conexão inicial ao PC
  assert.equal((await f.connection.resolveTarget()).kind, 'pc');
  assert.equal(f.changes.length, 1);

  // PC já conectado: timeout de sondagem deve ser 5000ms
  now = 30000;
  probeOutcome = 'hang';
  const hangingProbe = f.connection.resolveTarget(undefined, { fresh: true });
  assert.equal(scheduled.size, 1);
  const probeTimer = [...scheduled.values()][0];
  assert.equal(probeTimer.ms, 5000, 'PC ativo deve tolerar latência Wi-Fi de até 5000ms');
  probeTimer.fn();

  // 1ª oscilação: deve manter PC ativo, sem ativar host local, sem disparar onChange nem PC_CONNECTION_LOST
  const afterBlip1 = await hangingProbe;
  assert.equal(afterBlip1.kind, 'pc', 'uma única oscilação não deve derrubar o PC ativo');
  assert.equal(f.connection.kind(), 'pc');
  assert.equal(f.changes.length, 1);
  assert.equal(f.lifecycle.includes('activate'), false);
  assert.equal(f.statuses.some((s) => s.code === 'PC_CONNECTION_LOST'), false);

  // PC responde de volta: zera contador de falhas
  probeOutcome = 'ok';
  now = 34000;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'pc');

  // 1ª e 2ª falhas consecutivas ainda não derrubam o PC ativo
  probeOutcome = 'fail';
  now = 65000;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'pc');
  now = 69000;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'pc');
  assert.equal(f.statuses.some((s) => s.code === 'PC_CONNECTION_LOST'), false);

  // 3ª falha consecutiva confirma perda real e alterna para host local
  now = 73000;
  assert.equal((await f.connection.resolveTarget(undefined, { fresh: true })).kind, 'local');
  assert.equal(f.statuses.some((s) => s.code === 'PC_CONNECTION_LOST'), true);
  assert.equal(f.lifecycle.includes('activate'), true);
});

test('Regressão: navigator.connection change com PC ativo não invalida nem aborta requisições; aguarda 500ms para reavaliar', async () => {
  let seq = 0;
  const jobs = new Map();
  const timers = {
    setTimeout: (fn, ms) => { jobs.set(++seq, { fn, ms }); return seq; },
    clearTimeout: (id) => jobs.delete(id),
  };
  const f = createPcFixture({
    timers,
    fetch: async () => Response.json({ ok: true, name: 'modularchat', encrypted: true }),
  });

  const win = new EventTarget();
  const doc = new EventTarget();
  doc.visibilityState = 'visible';
  const net = new EventTarget();
  const nav = { onLine: true, connection: net };

  const stop = f.connection.start({ window: win, document: doc, navigator: nav });
  const initial = [...jobs].find(([, j]) => j.ms === 0);
  jobs.delete(initial[0]);
  await initial[1].fn();
  assert.equal(f.connection.kind(), 'pc');
  const snapshotBefore = f.connection.snapshot();

  // Oscilação de RSSI/velocidade do Wi-Fi dispara navigator.connection 'change'
  net.dispatchEvent(new Event('change'));
  assert.equal(f.connection.snapshot(), snapshotBefore, 'oscilação menor de Wi-Fi não deve invalidar época nem abortar leituras');
  assert.ok([...jobs.values()].some((j) => j.ms === 500), 'deve agendar rechecagem suave de 500ms');

  stop();
});

test('Regressão: queda de stream passivo (/api/events) não aciona failed() nem modal de perda de conexão', async () => {
  let failedCalls = 0;
  const transport = createApiTransport({
    acquire: async () => ({ server: localPc, token: 'pc-token', kind: 'pc', release() {} }),
    failed: () => { failedCalls += 1; },
    fetch: async () => { throw new TypeError('network reset on idle SSE'); },
  });

  await assert.rejects(
    transport.stream('GET', '/api/events', undefined, () => {}, undefined, { passive: true }),
    /Sem conexão/
  );
  assert.equal(failedCalls, 0, 'stream passivo de eventos não deve disparar perda de conexão');

  // Stream ativo (geração) continua reportando falha normalmente
  await assert.rejects(
    transport.stream('POST', '/api/chats/c1/message', { content: 'oi' }, () => {}, undefined, { generation: true }),
    /Sem conexão/
  );
  assert.equal(failedCalls, 1);
});

test('Regressão: oscilação de conexão em App.jsx não fecha a conversa aberta (não chama setOpenId(null))', async () => {
  const appSource = await fs.readFile(new URL('../client/src/App.jsx', import.meta.url), 'utf8');
  const handlerMatch = appSource.match(/const connectionChanged = \(\) => \{[\s\S]*?\n    \};/);
  assert.ok(handlerMatch, 'connectionChanged listener deve existir em App.jsx');
  const handler = handlerMatch[0];

  assert.ok(
    !handler.includes('setOpenId(null)'),
    'connectionChanged nunca deve fechar o chat aberto e jogar o usuário de volta ao menu'
  );
  assert.ok(
    !handler.includes('setChats([])'),
    'connectionChanged não deve limpar a lista visível durante oscilação'
  );
  assert.ok(
    handler.includes("type: 'connection'"),
    'connectionChanged deve notificar ChatView para recarregar no lugar'
  );

  const chatViewSource = await fs.readFile(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8');
  assert.ok(
    chatViewSource.includes("if (e.code === 'STALE_CONNECTION') return null;"),
    'ChatView.load deve ignorar STALE_CONNECTION sem exibir banner offline falso'
  );
});
