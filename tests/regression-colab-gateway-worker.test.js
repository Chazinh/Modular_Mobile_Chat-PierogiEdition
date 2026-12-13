import test from 'node:test';
import assert from 'node:assert/strict';
import worker, { UpstreamState } from '../scripts/colab-gateway-worker.js';

test('Regressao: Worker colab-gateway-worker.js usa Durable Object sem cache stale de KV, limpa via DELETE e trata 530 com retry + JSON 503', async () => {
  const doStore = new Map();
  const doInstance = new UpstreamState({
    storage: {
      get: async (k) => doStore.get(k),
      put: async (k, v) => doStore.set(k, v),
      delete: async (k) => doStore.delete(k),
    },
  });
  const kvStore = new Map([['upstream', JSON.stringify({ upstream: 'https://stale-dead.trycloudflare.com', updatedAt: '2026-01-01T00:00:00Z' })]]);
  const env = {
    ADMIN_TOKEN: 'admin-secret',
    LLM_API_KEY: 'llm-secret',
    TUNNEL_RETRY_DELAY_MS: '1',
    UPSTREAM_DO: {
      idFromName: (name) => name,
      get: () => ({ fetch: (url, init) => doInstance.fetch(new Request(url, init)) }),
    },
    STATE: {
      get: async (k, type) => {
        const raw = kvStore.get(k);
        if (!raw) return null;
        return type === 'json' ? JSON.parse(raw) : raw;
      },
      put: async (k, v) => kvStore.set(k, v),
      delete: async (k) => kvStore.delete(k),
    },
  };

  const origFetch = globalThis.fetch;
  const fetchedUrls = [];
  let mode = '530_then_recover';

  globalThis.fetch = async (url) => {
    fetchedUrls.push(String(url));
    if (mode === '530_then_recover') {
      if (String(url).startsWith('https://stale-dead.trycloudflare.com')) {
        await worker.fetch(new Request('https://gw.test/_admin/upstream', {
          method: 'POST',
          headers: { 'X-Admin-Token': 'admin-secret', 'Content-Type': 'application/json' },
          body: JSON.stringify({ upstream: 'https://fresh-live.trycloudflare.com' }),
        }), env);
        return new Response('<html>error code: 1033</html>', { status: 530 });
      }
      return Response.json({ choices: [{ message: { content: 'OK' } }] });
    }
    if (mode === 'always_530') {
      return new Response('<html>error code: 1033</html>', { status: 530 });
    }
    return Response.json({ ok: true });
  };

  try {
    const r1 = await worker.fetch(new Request('https://gw.test/v1/chat/completions', {
      method: 'POST',
      headers: { Authorization: 'Bearer llm-secret', 'Content-Type': 'application/json' },
      body: JSON.stringify({ model: 'gemma-4-31b', messages: [{ role: 'user', content: 'hi' }] }),
    }), env);
    assert.equal(r1.status, 200);
    assert.deepEqual(fetchedUrls, [
      'https://stale-dead.trycloudflare.com/v1/chat/completions',
      'https://fresh-live.trycloudflare.com/v1/chat/completions',
    ]);

    mode = 'always_530';
    const r2 = await worker.fetch(new Request('https://gw.test/v1/chat/completions', {
      method: 'POST',
      headers: { Authorization: 'Bearer llm-secret', 'Content-Type': 'application/json' },
      body: JSON.stringify({ model: 'gemma-4-31b', messages: [{ role: 'user', content: 'hi' }] }),
    }), env);
    assert.equal(r2.status, 503);
    const body2 = await r2.json();
    assert.equal(body2.error.code, 'COLAB_TUNNEL_530');
    assert.equal(body2.error.upstreamStatus, 530);

    kvStore.set('upstream', JSON.stringify({ upstream: 'https://stale-kv-ghost.trycloudflare.com' }));
    const del = await worker.fetch(new Request('https://gw.test/_admin/upstream', {
      method: 'DELETE',
      headers: { 'X-Admin-Token': 'admin-secret' },
    }), env);
    assert.equal(del.status, 200);

    const hOffline = await worker.fetch(new Request('https://gw.test/health'), env);
    assert.equal(hOffline.status, 503);
    const hBody = await hOffline.json();
    assert.equal(hBody.status, 'offline');
  } finally {
    globalThis.fetch = origFetch;
  }
});
