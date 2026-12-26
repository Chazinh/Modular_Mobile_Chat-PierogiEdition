import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { DEFAULT_PRESETS, narrativePresetVisible, narrativeRouteVisible } from '../client/src/default-presets.js';
import { api, config, mergeWithDefaults, normalizeChatPreset, publicPresets } from '../client/src/api.js';

const settingsDrawerSource = fs.readFileSync(new URL('../client/src/components/SettingsDrawer.jsx', import.meta.url), 'utf8');
const fnMatch = settingsDrawerSource.match(/export function isReasoningModel\(preset\) \{[\s\S]*?\n\}/);
if (!fnMatch) throw new Error('isReasoningModel not found in SettingsDrawer.jsx');
const { isReasoningModel } = await import('data:text/javascript,' + encodeURIComponent(fnMatch[0]));

test('Gemma 4 31B (Colab) é visível nos presets públicos e mergeWithDefaults mantém ocultos escondidos', () => {
  const pub = publicPresets(DEFAULT_PRESETS);
  const gemma = pub.presets.find((p) => p.id === 'gemma-4');
  assert.ok(gemma, 'gemma-4 deve estar em publicPresets(DEFAULT_PRESETS)');
  assert.equal(gemma.label, 'Gemma 4 31B (Colab)');
  assert.equal(gemma.groupRoute, 'colab:gemma-4-31b');
  assert.equal(gemma.sampling, 'temperature');
  assert.equal(gemma.thinking, 'none');
  assert.equal(gemma.thinkingCanDisable, false);
  assert.deepEqual(gemma.efforts, []);

  assert.equal(narrativeRouteVisible('colab:gemma-4-31b'), true);
  assert.equal(narrativeRouteVisible('gemma-4-31b'), true);
  assert.equal(narrativeRouteVisible('Gemma4'), true);

  for (const hiddenId of ['minimax-m31', 'nemotron-35', 'muse-spark-13']) {
    assert.equal(narrativePresetVisible({ id: hiddenId, family: 'x', groupRoute: 'y' }), false);
  }
  assert.equal(narrativeRouteVisible('minimax'), false);
  assert.equal(narrativeRouteVisible('nemotron'), false);
  assert.equal(narrativeRouteVisible('muse'), false);

  const merged = mergeWithDefaults({
    presets: [
      { id: 'gemini-helium', routes: [{ id: 'antigravity:gemini-helium' }] },
      { id: 'minimax-m31', family: 'minimax', groupRoute: 'MiniMaxM3.1', routes: [{ id: 'MiniMaxM3.1' }] },
      { id: 'nemotron-35', family: 'nemotron', groupRoute: 'Nemotron', routes: [{ id: 'Nemotron' }] },
      { id: 'muse-spark-13', family: 'muse', groupRoute: 'Muse', routes: [{ id: 'Muse' }] },
    ],
  });

  assert.ok(merged.presets.some((p) => p.id === 'gemma-4'), 'mergeWithDefaults deve incluir gemma-4');
  for (const hiddenId of ['minimax-m31', 'nemotron-35', 'muse-spark-13']) {
    assert.ok(!merged.presets.some((p) => p.id === hiddenId), `${hiddenId} deve permanecer oculto`);
  }
});

test('normalizeChatPreset promove rotas gemma-4 e exclui embeddinggemma-300m', () => {
  for (const routeId of ['colab:gemma-4-31b', 'gemma-4-31b', 'Gemma4']) {
    const normalized = normalizeChatPreset({ id: 'c1', presetId: 'generic', routeId });
    assert.equal(normalized.presetId, 'gemma-4', `${routeId} deve normalizar para gemma-4`);
  }

  const embedding = normalizeChatPreset({ id: 'c2', presetId: 'generic', routeId: 'embeddinggemma-300m' });
  assert.equal(embedding.presetId, 'generic', 'embeddinggemma-300m não deve virar gemma-4');
});

test('isReasoningModel retorna false para gemma-4', () => {
  const gemma = DEFAULT_PRESETS.presets.find((p) => p.id === 'gemma-4');
  assert.ok(gemma);
  assert.equal(isReasoningModel(gemma), false);
});

test('SettingsDrawer contém RemoteColabConfig acessível para configurar URL do Colab', () => {
  assert.ok(settingsDrawerSource.includes('<RemoteColabConfig />'), 'ModelPage deve renderizar RemoteColabConfig');
  assert.ok(settingsDrawerSource.includes('Configurar URL do Colab'), 'Deve exibir botão Configurar URL do Colab');
  assert.ok(settingsDrawerSource.includes('notifyProviderCatalog'), 'Deve atualizar catálogo após salvar');
});

test('api.remoteLlm, api.saveRemoteLlm e api.remoteLlmHealth chamam as rotas corretas', async () => {
  const originals = { window: globalThis.window, storage: globalThis.localStorage, fetch: globalThis.fetch };
  const store = new Map();
  const requests = [];

  globalThis.window = { Capacitor: { isNativePlatform: () => true }, dispatchEvent() {} };
  globalThis.localStorage = {
    getItem: (k) => store.get(k) || null,
    setItem: (k, v) => store.set(k, String(v)),
    removeItem: (k) => store.delete(k),
  };

  globalThis.fetch = async (url, options = {}) => {
    const parsed = new URL(url);
    const method = options.method || 'GET';
    const body = options.body ? JSON.parse(options.body) : null;
    requests.push({ method, path: parsed.pathname, body });

    if (parsed.pathname === '/api/health') {
      return new Response(JSON.stringify({ ok: true, name: 'modularchat', encrypted: true }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    }
    if (parsed.pathname === '/api/remote-llm' && method === 'GET') {
      return new Response(JSON.stringify({ baseUrl: 'https://colab.example.workers.dev/v1', hasApiKey: true, model: 'gemma-4-31b' }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    }
    if (parsed.pathname === '/api/remote-llm' && method === 'PUT') {
      return new Response(JSON.stringify({ baseUrl: body.baseUrl, hasApiKey: true, model: body.model }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    }
    if (parsed.pathname === '/api/remote-llm/health' && method === 'GET') {
      return new Response(JSON.stringify({ ok: true, httpStatus: 200, latencyMs: 42 }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    }
    return new Response(JSON.stringify({ error: 'not found' }), {
      status: 404,
      headers: { 'Content-Type': 'application/json' },
    });
  };

  try {
    config.configureConnection({ local: 'https://pc.example.com' });

    const cfg = await api.remoteLlm();
    assert.equal(cfg.baseUrl, 'https://colab.example.workers.dev/v1');
    assert.equal(cfg.hasApiKey, true);
    assert.equal(cfg.model, 'gemma-4-31b');

    const saved = await api.saveRemoteLlm({
      enabled: true,
      baseUrl: 'https://new-colab.example.workers.dev/v1',
      apiKey: 'secret-test',
      model: 'gemma-4-31b',
    });
    assert.equal(saved.baseUrl, 'https://new-colab.example.workers.dev/v1');

    const health = await api.remoteLlmHealth();
    assert.equal(health.ok, true);
    assert.equal(health.latencyMs, 42);

    const apiCalls = requests.filter((r) => r.path.startsWith('/api/remote-llm'));
    assert.deepEqual(
      apiCalls.map((r) => `${r.method} ${r.path}`),
      ['GET /api/remote-llm', 'PUT /api/remote-llm', 'GET /api/remote-llm/health']
    );
    assert.equal(apiCalls[1].body.apiKey, 'secret-test');
  } finally {
    globalThis.window = originals.window;
    globalThis.localStorage = originals.storage;
    globalThis.fetch = originals.fetch;
  }
});
