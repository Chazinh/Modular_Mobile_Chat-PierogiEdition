import test from 'node:test';
import assert from 'node:assert/strict';
import { DEFAULT_PRESETS } from '../client/src/default-presets.js';
import { mergeWithDefaults, normalizeChatPreset } from '../client/src/api.js';

test('Regressão: mergeWithDefaults recupera modelos novos e remove presets aposentados do cache do IndexedDB', () => {
  const staleCached = {
    presets: [
      {
        id: 'gemini-helium',
        groupRoute: 'antigravity:gemini-helium',
        efforts: ['high'],
        routes: [{ id: 'antigravity:gemini-helium' }],
        preferredRoutes: ['antigravity:gemini-helium']
      },
      {
        id: 'deepseek-v41-flash',
        groupRoute: 'Deepseek',
        efforts: ['low', 'medium', 'high'],
        routes: [{ id: 'Deepseek' }],
        preferredRoutes: ['Deepseek']
      },
      {
        id: 'gemini-4-hydrogen',
        groupRoute: 'Hydrogen',
        efforts: ['low', 'high'],
        routes: [{ id: 'Hydrogen' }],
        preferredRoutes: ['Hydrogen']
      },
      {
        id: 'generic',
        label: 'Outro modelo (sem controle de esforço)',
        routes: []
      }
    ]
  };

  const merged = mergeWithDefaults(staleCached);
  assert.ok(!merged.presets.some((p) => p.id === 'minimax-m31'), 'cache não deve reinjetar MiniMax removido');
  assert.ok(!merged.presets.some((p) => p.id === 'deepseek-v41-flash'), 'cache não deve manter DeepSeek removido');
  assert.ok(!merged.presets.some((p) => p.id === 'gemini-4-hydrogen'), 'cache não deve manter Hydrogen removido');
  const helium = merged.presets.find((p) => p.id === 'gemini-helium');
  assert.deepEqual(helium.efforts, ['low', 'medium', 'high'], 'mergeWithDefaults deve atualizar lista de esforços do Helium');
  assert.equal(helium.thinkingCanDisable, true, 'mergeWithDefaults deve garantir thinkingCanDisable no Helium');
  assert.ok(merged.presets.some((p) => p.id === 'gemma-4'), 'mergeWithDefaults deve recuperar gemma-4');
});

test('Regressão: Outro modelo (generic) SEMPRE deve ficar em último lugar na lista de presets', () => {
  const staleServerData = {
    presets: [
      { id: 'gemini-helium', label: 'Gemini Helium' },
      { id: 'generic', label: 'Outro modelo' }
    ]
  };

  const merged = mergeWithDefaults(staleServerData);
  const lastPreset = merged.presets[merged.presets.length - 1];
  assert.equal(lastPreset.id, 'generic', '"generic" (Outro modelo) deve ser obrigatoriamente o último item da lista');

  assert.equal(merged.presets.findIndex(p => p.id === 'minimax-m31'), -1);
});

test('Regressão: normalizeChatPreset promove rotas Helium e Gemma 4 sem ressuscitar modelos removidos', () => {
  assert.equal(
    normalizeChatPreset({ id: 'c1', name: 'Chat', presetId: 'generic', routeId: 'antigravity:gemini-helium' }).presetId,
    'gemini-helium'
  );
  assert.equal(
    normalizeChatPreset({ id: 'c2', name: 'Chat 2', presetId: null, routeId: 'colab:gemma-4-31b' }).presetId,
    'gemma-4'
  );
  assert.equal(
    normalizeChatPreset({ id: 'c3', name: 'Chat 3', presetId: 'generic', routeId: 'MiniMaxM3.1' }).presetId,
    'generic'
  );
});
