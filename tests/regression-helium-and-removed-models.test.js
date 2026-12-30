import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { DEFAULT_PRESETS, narrativePresetVisible, narrativeRouteVisible } from '../client/src/default-presets.js';
import { api, config, mergeWithDefaults, normalizeChatPreset, publicPresets } from '../client/src/api.js';

const settingsDrawerSource = fs.readFileSync(new URL('../client/src/components/SettingsDrawer.jsx', import.meta.url), 'utf8');
const chatViewSource = fs.readFileSync(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8');

test('Catálogo público padrão contém Gemini Helium, Gemini Neon (apenas low + pensamento profundo) e Gemma 4 31B', () => {
  const pub = publicPresets(DEFAULT_PRESETS);
  assert.deepEqual(pub.presets.map((p) => p.id), ['gemini-helium', 'gemini-neon', 'gemma-4']);

  const helium = pub.presets.find((p) => p.id === 'gemini-helium');
  assert.equal(helium.label, 'Gemini Helium');
  assert.equal(helium.groupRoute, 'antigravity:gemini-helium');
  assert.equal(helium.thinkingCanDisable, true);
  assert.equal(helium.thinkingDefault, true);
  assert.deepEqual(helium.efforts, ['low', 'medium', 'high']);
  assert.equal(helium.defaultEffort, 'low');
  assert.deepEqual(helium.routes.map((r) => r.id), ['antigravity:gemini-helium']);

  const neon = pub.presets.find((p) => p.id === 'gemini-neon');
  assert.equal(neon.label, 'Gemini Neon');
  assert.equal(neon.groupRoute, 'antigravity:gemini-4-neon');
  assert.equal(neon.thinkingCanDisable, true);
  assert.equal(neon.thinkingDefault, true);
  assert.deepEqual(neon.efforts, ['low']);
  assert.equal(neon.defaultEffort, 'low');
  assert.deepEqual(neon.routes.map((r) => r.id), ['antigravity:gemini-4-neon']);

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
  assert.equal(narrativeRouteVisible('antigravity:gemini-4-neon'), true);
  assert.equal(narrativeRouteVisible('colab:gemma-4-31b'), true);

  assert.equal(
    normalizeChatPreset({ id: 'n1', presetId: 'generic', routeId: 'antigravity:gemini-4-neon' }).presetId,
    'gemini-neon'
  );
  assert.equal(
    normalizeChatPreset({ id: 'n2', presetId: null, routeId: 'gemini-4-neon' }).presetId,
    'gemini-neon'
  );
  assert.equal(
    normalizeChatPreset({ id: 'n3', presetId: 'generic', routeId: 'gemini-pro-orchestrator-neon' }).presetId,
    'generic'
  );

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

test('SettingsDrawer não expõe AntigravityCliConfig no menu lateral, api remove atalhos CLI do cliente e oculta barra de esforço em modelos de esforço único', () => {
  assert.ok(!settingsDrawerSource.includes('<AntigravityCliConfig />'));
  assert.ok(!settingsDrawerSource.includes('function AntigravityCliConfig'));
  assert.ok(!settingsDrawerSource.includes('Conexão Antigravity CLI'));
  assert.ok(!settingsDrawerSource.includes('api.antigravityStatus()'));
  assert.ok(!settingsDrawerSource.includes('api.antigravityLogin()'));
  assert.equal('antigravityStatus' in api, false);
  assert.equal('antigravityLogin' in api, false);
  assert.ok(settingsDrawerSource.includes('export function showEffortSelector(preset)'));
  assert.ok(settingsDrawerSource.includes('{showEffortSelector(p) && ('));
  assert.ok(chatViewSource.includes("presetId: 'gemini-helium'"));
  assert.ok(!chatViewSource.includes("presetId: 'deepseek-v41-flash'"));
});
