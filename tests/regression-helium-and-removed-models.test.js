import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { DEFAULT_PRESETS, narrativePresetVisible, narrativeRouteVisible } from '../client/src/default-presets.js';
import { api, config, mergeWithDefaults, normalizeChatPreset, publicPresets } from '../client/src/api.js';

const settingsDrawerSource = fs.readFileSync(new URL('../client/src/components/SettingsDrawer.jsx', import.meta.url), 'utf8');
const chatViewSource = fs.readFileSync(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8');

test('Catálogo público padrão contém somente Gemini Helium (medium/high + pensamento profundo) e Gemma 4 31B', () => {
  const pub = publicPresets(DEFAULT_PRESETS);
  assert.deepEqual(pub.presets.map((p) => p.id), ['gemini-helium', 'gemma-4']);

  const helium = pub.presets.find((p) => p.id === 'gemini-helium');
  assert.equal(helium.label, 'Gemini Helium');
  assert.equal(helium.groupRoute, 'antigravity:gemini-helium');
  assert.equal(helium.thinkingCanDisable, true);
  assert.equal(helium.thinkingDefault, true);
  assert.deepEqual(helium.efforts, ['low', 'medium', 'high']);
  assert.equal(helium.defaultEffort, 'low');
  assert.deepEqual(helium.routes.map((r) => r.id), ['antigravity:gemini-helium']);

  const gemma = pub.presets.find((p) => p.id === 'gemma-4');
  assert.equal(gemma.label, 'Gemma 4 31B (Colab)');
  assert.equal(gemma.groupRoute, 'colab:gemma-4-31b');
});

test('Todos os 6 modelos removidos (DeepSeek, Opus, Sonnet, Argon, Hydrogen, GLM) são filtrados de payloads legados e caches', () => {
  const removedPresets = [
    { id: 'deepseek-v41-flash', family: 'deepseek', groupRoute: 'Deepseek', routes: [{ id: 'Deepseek' }, { id: 'cbai/deepseek-v4.1-flash' }] },
    { id: 'claude-opus-5-5', family: 'claude', groupRoute: 'Opus', routes: [{ id: 'Opus' }, { id: 'cc/claude-opus-5-5' }] },
    { id: 'claude-sonnet-5-5', family: 'claude', groupRoute: 'Sonnet', routes: [{ id: 'Sonnet' }, { id: 'cc/claude-sonnet-5-5' }] },
    { id: 'gemini-4-argon-medium', family: 'gemini', groupRoute: 'Argon', routes: [{ id: 'Argon' }, { id: 'ag/gemini-4-argon-medium' }] },
    { id: 'gemini-4-hydrogen', family: 'gemini', groupRoute: 'Hydrogen', routes: [{ id: 'Hydrogen' }, { id: 'ag/gemini-4-hydrogen-high' }] },
    { id: 'glm-52', family: 'glm', groupRoute: 'GLM', routes: [{ id: 'GLM' }, { id: 'cbai/glm-5.2' }, { id: 'openrouter/z-ai/glm-5.3-flash' }] },
  ];

  for (const p of removedPresets) {
    assert.equal(narrativePresetVisible(p), false, `preset ${p.id} deve estar oculto`);
    for (const r of p.routes) {
      assert.equal(narrativeRouteVisible(r.id), false, `rota ${r.id} deve estar oculta`);
    }
  }

  assert.equal(narrativeRouteVisible('antigravity:gemini-helium'), true);
  assert.equal(narrativeRouteVisible('colab:gemma-4-31b'), true);

  const merged = mergeWithDefaults(publicPresets({
    presets: [
      ...removedPresets.map((p) => ({ ...p, selectable: true })),
      { id: 'gemini-helium', selectable: true, routes: [{ id: 'antigravity:gemini-helium' }] },
      { id: 'generic', selectable: true, routes: [{ id: 'cbai/deepseek-v4.1-flash' }, { id: 'ag/gemini-4-hydrogen-high' }, { id: 'cc/claude-opus-5-5' }, { id: 'custom/ok' }] },
    ],
  }));

  for (const p of removedPresets) {
    assert.ok(!merged.presets.some((x) => x.id === p.id), `${p.id} não pode reaparecer após mergeWithDefaults`);
  }
  assert.ok(merged.presets.some((x) => x.id === 'gemini-helium'));
  assert.ok(merged.presets.some((x) => x.id === 'gemma-4'));
  const generic = merged.presets.find((x) => x.id === 'generic');
  assert.deepEqual(generic?.routes?.map((r) => r.id), ['custom/ok']);
});

test('SettingsDrawer expõe AntigravityCliConfig e ChatView usa Gemini Helium ao sair do modo local', () => {
  assert.ok(settingsDrawerSource.includes('<AntigravityCliConfig />'));
  assert.ok(settingsDrawerSource.includes('Conexão Antigravity CLI (Helium)'));
  assert.ok(settingsDrawerSource.includes('api.antigravityStatus()'));
  assert.ok(settingsDrawerSource.includes('api.antigravityLogin()'));
  assert.ok(chatViewSource.includes("presetId: 'gemini-helium'"));
  assert.ok(!chatViewSource.includes("presetId: 'deepseek-v41-flash'"));
});

test('api.antigravityStatus e api.antigravityLogin chamam os endpoints corretos', async () => {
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
    requests.push(`${options.method || 'GET'} ${parsed.pathname}`);
    if (parsed.pathname === '/api/health') {
      return Response.json({ ok: true, name: 'modularchat', encrypted: true });
    }
    if (parsed.pathname === '/api/antigravity/status') {
      return Response.json({ available: true, authenticated: true, version: '1.5.25', model: 'gemini-helium' });
    }
    if (parsed.pathname === '/api/antigravity/login') {
      return Response.json({ ok: true, authenticated: true, message: 'Conta Google conectada ao Antigravity CLI.' });
    }
    return Response.json({ error: 'not found' }, { status: 404 });
  };

  try {
    config.configureConnection({ local: 'https://pc.example.com' });
    const st = await api.antigravityStatus();
    assert.equal(st.available, true);
    assert.equal(st.authenticated, true);
    const login = await api.antigravityLogin();
    assert.equal(login.ok, true);
    assert.deepEqual(
      requests.filter((r) => r.includes('/api/antigravity/')),
      ['GET /api/antigravity/status', 'POST /api/antigravity/login']
    );
  } finally {
    globalThis.window = originals.window;
    globalThis.localStorage = originals.storage;
    globalThis.fetch = originals.fetch;
  }
});
