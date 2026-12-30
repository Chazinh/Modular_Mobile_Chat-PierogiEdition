import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs/promises';
import { api, config } from '../client/src/api.js';
import {
  buildTrashPayload,
  createTrashActions,
  trashDaysLeft,
  trashItemKey,
  trashItemSummary,
} from '../client/src/trash-helpers.js';

function createStatefulTrashServer({ failOnPurgeId = null, failOnRestoreId = null } = {}) {
  const chats = new Map([
    ['chat-a-00000000000000000001', { id: 'chat-a-00000000000000000001', name: 'Ayla', archived: false, deletedAt: '2026-12-28T10:00:00.000Z', count: 6, preview: 'Ayla: Olá!' }],
    ['chat-b-00000000000000000002', { id: 'chat-b-00000000000000000002', name: 'Bram', archived: false, deletedAt: '2026-12-29T10:00:00.000Z', count: 3, preview: 'Bram: Até logo.' }],
    ['chat-c-00000000000000000003', { id: 'chat-c-00000000000000000003', name: 'Cora', archived: false, deletedAt: null, count: 2, preview: 'Cora: Ativa.' }],
  ]);
  const requests = [];

  const server = http.createServer((req, res) => {
    let raw = '';
    req.on('data', (chunk) => { raw += chunk; });
    req.on('end', () => {
      const url = new URL(req.url, 'http://127.0.0.1');
      const body = raw ? JSON.parse(raw) : null;
      requests.push({ method: req.method, path: url.pathname, body });

      if (req.method === 'GET' && url.pathname === '/api/health') {
        res.writeHead(200, { 'Content-Type': 'application/json' });
        return res.end(JSON.stringify({ ok: true, name: 'modularchat', encrypted: true }));
      }
      if (req.method === 'GET' && url.pathname === '/api/chats') {
        const archived = url.searchParams.get('archived') === '1';
        const list = [...chats.values()].filter((c) => !c.deletedAt && Boolean(c.archived) === archived);
        res.writeHead(200, { 'Content-Type': 'application/json' });
        return res.end(JSON.stringify({ chats: list }));
      }
      if (req.method === 'GET' && url.pathname === '/api/trash') {
        const items = [...chats.values()]
          .filter((c) => c.deletedAt)
          .map((c) => ({
            type: 'conversation',
            id: c.id,
            name: c.name,
            deletedAt: c.deletedAt,
            count: c.count,
            preview: c.preview,
          }));
        res.writeHead(200, { 'Content-Type': 'application/json' });
        return res.end(JSON.stringify({ days: 30, items }));
      }
      if (req.method === 'POST' && url.pathname === '/api/trash/restore') {
        if (failOnRestoreId && body?.id === failOnRestoreId) {
          res.writeHead(409, { 'Content-Type': 'application/json' });
          return res.end(JSON.stringify({ error: 'Falha simulada ao restaurar.' }));
        }
        const chat = chats.get(body?.id);
        if (!chat || !chat.deletedAt) {
          res.writeHead(404, { 'Content-Type': 'application/json' });
          return res.end(JSON.stringify({ error: 'Chat não encontrado.' }));
        }
        chat.deletedAt = null;
        res.writeHead(200, { 'Content-Type': 'application/json' });
        return res.end(JSON.stringify({ ...chat }));
      }
      if (req.method === 'POST' && url.pathname === '/api/trash/purge') {
        if (body?.all === true) {
          let conversations = 0;
          for (const [id, c] of [...chats.entries()]) {
            if (c.deletedAt) {
              chats.delete(id);
              conversations++;
            }
          }
          res.writeHead(200, { 'Content-Type': 'application/json' });
          return res.end(JSON.stringify({ ok: true, conversations, interactions: 0, parts: 0 }));
        }
        if (failOnPurgeId && body?.id === failOnPurgeId) {
          res.writeHead(409, { 'Content-Type': 'application/json' });
          return res.end(JSON.stringify({ error: 'Já existe uma resposta em andamento.' }));
        }
        const chat = chats.get(body?.id);
        if (!chat || !chat.deletedAt) {
          res.writeHead(400, { 'Content-Type': 'application/json' });
          return res.end(JSON.stringify({ error: 'Esta conversa não está na lixeira.' }));
        }
        chats.delete(body.id);
        res.writeHead(200, { 'Content-Type': 'application/json' });
        return res.end(JSON.stringify({ ok: true, conversations: 1, interactions: 0, parts: 0 }));
      }
      res.writeHead(404, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: 'Não encontrado' }));
    });
  });

  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => {
      resolve({
        url: `http://127.0.0.1:${server.address().port}`,
        requests,
        chats,
        close: () => new Promise((r) => server.close(r)),
      });
    });
  });
}

async function withMockClient(mock, fn) {
  const originals = { window: globalThis.window, storage: globalThis.localStorage, fetch: globalThis.fetch };
  const store = new Map();
  globalThis.window = { Capacitor: { isNativePlatform: () => true }, dispatchEvent() {} };
  globalThis.localStorage = {
    getItem: (k) => store.get(k) || null,
    setItem: (k, v) => store.set(k, String(v)),
    removeItem: (k) => store.delete(k),
  };
  globalThis.fetch = async (url, options) => {
    const parsed = new URL(url);
    return originals.fetch(`${mock.url}${parsed.pathname}${parsed.search}`, options);
  };
  try {
    config.configureConnection({ local: 'https://pc.example.com' });
    return await fn();
  } finally {
    config.configureConnection({});
    if (originals.window) globalThis.window = originals.window; else delete globalThis.window;
    if (originals.storage) globalThis.localStorage = originals.storage; else delete globalThis.localStorage;
    globalThis.fetch = originals.fetch;
  }
}

test('trash-helpers: chaves únicas, payloads estritos e dias restantes seguros', () => {
  const conv = { type: 'conversation', id: 'c1', name: 'Ayla', count: 5 };
  const msgs = { type: 'interactions', convId: 'c1', batch: 'b1', name: 'Ayla', count: 2 };
  const resps = { type: 'responses', convId: 'c1', batch: 'b1', name: 'Ayla', count: 1 };

  assert.notEqual(trashItemKey(conv), trashItemKey(msgs));
  assert.notEqual(trashItemKey(msgs), trashItemKey(resps));

  assert.deepEqual(buildTrashPayload(conv), { type: 'conversation', id: 'c1' });
  assert.deepEqual(buildTrashPayload(msgs), { type: 'interactions', convId: 'c1', batch: 'b1' });
  assert.deepEqual(buildTrashPayload(resps), { type: 'responses', convId: 'c1', batch: 'b1' });
  assert.throws(() => buildTrashPayload({ type: 'unknown' }));
  assert.throws(() => buildTrashPayload({ type: 'conversation' }));

  const now = Date.parse('2026-12-30T12:00:00.000Z');
  assert.equal(trashDaysLeft('2026-12-25T12:00:00.000Z', 30, now), 25);
  assert.equal(trashDaysLeft('2020-01-01T00:00:00.000Z', 30, now), 0);
  assert.equal(trashDaysLeft('invalid-date', 30, now), null);
  assert.equal(trashDaysLeft(null, 30, now), null);

  assert.match(trashItemSummary(conv), /Ayla/);
  assert.match(trashItemSummary(conv), /5/);
});

test('lixeira E2E: recuperar chat individual move para o menu principal e preserva outros itens na lixeira', async () => {
  const mock = await createStatefulTrashServer();
  await withMockClient(mock, async () => {
    let trash = null;
    let busy = null;
    let notice = null;
    let actionError = '';
    let activeChats = await api.listChats(false, '');
    assert.deepEqual(activeChats.map((c) => c.name), ['Cora']);

    const actions = createTrashActions({
      api,
      confirm: async () => true,
      getTrash: () => trash,
      setTrash: (next) => { trash = typeof next === 'function' ? next(trash) : next; },
      setTrashError: () => {},
      setLoading: () => {},
      getBusy: () => busy,
      setBusy: (b) => { busy = b; },
      setActionError: (e) => { actionError = e; },
      setNotice: (n) => { notice = n; },
      onChanged: async () => {
        activeChats = await api.listChats(false, '');
      },
    });

    await actions.load();
    assert.equal(trash.items.length, 2);

    const ayla = trash.items.find((i) => i.name === 'Ayla');
    const res = await actions.restore(ayla);
    assert.equal(res.ok, true);
    assert.equal(actionError, '');
    assert.equal(busy, null);
    assert.equal(notice.kind, 'restored');
    assert.match(notice.text, /menu principal/i);

    // Restored chat immediately appears in the refreshed active main list.
    assert.ok(activeChats.some((c) => c.name === 'Ayla'), 'Ayla deve voltar para o menu principal');
    assert.ok(!activeChats.some((c) => c.name === 'Bram'), 'Bram continua na lixeira');
    assert.deepEqual(trash.items.map((i) => i.name), ['Bram']);
  });
  await mock.close();
});

test('lixeira E2E: exclusão definitiva individual apaga só o chat escolhido, respeita cancelamento e exibe erros', async () => {
  const mock = await createStatefulTrashServer({ failOnPurgeId: 'chat-b-00000000000000000002' });
  await withMockClient(mock, async () => {
    let trash = null;
    let busy = null;
    let notice = null;
    let actionError = '';
    const busyStates = [];
    let allowConfirm = false;

    const actions = createTrashActions({
      api,
      confirm: async () => allowConfirm,
      getTrash: () => trash,
      setTrash: (next) => { trash = typeof next === 'function' ? next(trash) : next; },
      setTrashError: () => {},
      setLoading: () => {},
      getBusy: () => busy,
      setBusy: (b) => { busy = b; busyStates.push(b); },
      setActionError: (e) => { actionError = e; },
      setNotice: (n) => { notice = n; },
      onChanged: async () => {},
    });

    await actions.load();
    assert.equal(trash.items.length, 2);

    // Cancelling confirmation must NOT send any purge request.
    const ayla = trash.items.find((i) => i.name === 'Ayla');
    const cancelled = await actions.purgeOne(ayla);
    assert.equal(cancelled.cancelled, true);
    assert.equal(mock.requests.filter((r) => r.path === '/api/trash/purge').length, 0);

    // Confirming purges ONLY Ayla, leaving Bram intact.
    allowConfirm = true;
    const deleted = await actions.purgeOne(ayla);
    assert.equal(deleted.ok, true);
    assert.equal(busy, null);
    assert.ok(busyStates.some((b) => b?.kind === 'purge' && b.key === trashItemKey(ayla)));
    assert.equal(notice.kind, 'purged');
    assert.deepEqual(trash.items.map((i) => i.name), ['Bram']);

    // Server error on Bram must surface in actionError (never swallowed) and preserve Bram.
    const bram = trash.items.find((i) => i.name === 'Bram');
    const failed = await actions.purgeOne(bram);
    assert.equal(failed.ok, false);
    assert.match(actionError, /resposta em andamento/i);
    assert.equal(busy, null);
    assert.deepEqual(trash.items.map((i) => i.name), ['Bram']);
  });
  await mock.close();
});

test('lixeira E2E: esvaziar lixeira envia uma única requisição batch ({ all: true }) e limpa todos os itens', async () => {
  const mock = await createStatefulTrashServer();
  await withMockClient(mock, async () => {
    let trash = null;
    let busy = null;
    let notice = null;
    const busyStates = [];
    let changedCalls = 0;

    const actions = createTrashActions({
      api,
      confirm: async () => true,
      getTrash: () => trash,
      setTrash: (next) => { trash = typeof next === 'function' ? next(trash) : next; },
      setTrashError: () => {},
      setLoading: () => {},
      getBusy: () => busy,
      setBusy: (b) => { busy = b; busyStates.push(b); },
      setActionError: () => {},
      setNotice: (n) => { notice = n; },
      onChanged: async () => { changedCalls++; },
    });

    await actions.load();
    assert.equal(trash.items.length, 2);

    const res = await actions.purgeAll();
    assert.equal(res.ok, true);
    assert.equal(trash.items.length, 0);
    assert.equal(busy, null);
    assert.equal(changedCalls, 1);
    assert.equal(notice.kind, 'purgedAll');
    assert.ok(busyStates.some((b) => b?.kind === 'purgeAll'));

    const purgeReqs = mock.requests.filter((r) => r.path === '/api/trash/purge');
    assert.equal(purgeReqs.length, 1, 'esvaziar lixeira deve fazer uma única chamada batch');
    assert.deepEqual(purgeReqs[0].body, { all: true });
  });
  await mock.close();
});

test('contratos de UI e tradução da Lixeira: botão Recuperar claro, Apagar de vez separado, feedback e en.json', async () => {
  const [trashPanel, homeDrawer, globalSettings, appSrc, enJsonRaw] = await Promise.all([
    fs.readFile(new URL('../client/src/components/TrashPanel.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/components/HomeDrawer.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/components/GlobalSettings.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/App.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/locales/en.json', import.meta.url), 'utf8'),
  ]);
  const en = JSON.parse(enJsonRaw);

  // Clear visible Restore button ("Recuperar") with icon and v5.0 Plum accent + separate permanent delete button
  assert.match(trashPanel, /data-trash-action="restore"/);
  assert.match(trashPanel, /mc-glass-accent/);
  assert.match(trashPanel, /tr\('Recuperar'\)/);
  assert.match(trashPanel, /data-trash-action="purge"/);
  assert.match(trashPanel, /tr\('Apagar de vez'\)/);
  assert.match(trashPanel, /data-trash-action="purge-all"/);
  assert.match(trashPanel, /role="alert"/);
  assert.match(trashPanel, /role="status"/);

  // Both HomeDrawer and GlobalSettings render TrashPanel
  assert.match(homeDrawer, /<TrashPanel\b/);
  assert.match(globalSettings, /<TrashPanel\b/);

  // App.jsx cancels stale coalesced list fetches on mutation so restored chats appear immediately
  assert.match(appSrc, /refreshAfterMutation/);
  assert.match(appSrc, /listRequests\.current\.cancel\(\)/);

  // New UI strings exist in en.json
  for (const key of [
    'Recuperar',
    'Recuperando…',
    'Apagando…',
    'Esvaziando…',
    'A lixeira está vazia.',
    '1 item na lixeira',
    'Ver menu principal',
    'Conversa “{0}” recuperada e de volta no menu principal.',
    'Conversa “{0}” apagada definitivamente.',
  ]) {
    assert.ok(en[key], `Missing en.json translation for: ${key}`);
  }
});
