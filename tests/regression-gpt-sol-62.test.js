import test from 'node:test';
import assert from 'node:assert/strict';
import { DEFAULT_PRESETS, narrativePresetVisible, narrativeRouteVisible } from '../client/src/default-presets.js';
import { mergeWithDefaults, normalizeChatPreset, publicPresets } from '../client/src/api.js';

test('Regressão: modelo OpenAI (gpt-6-2-sol / Gpt-sol-6.2) removido dos presets públicos e filtrado de legados', () => {
  assert.ok(!DEFAULT_PRESETS.presets.some((p) => p.id === 'gpt-6-2-sol'), 'gpt-6-2-sol não deve estar em DEFAULT_PRESETS');

  const defaults = publicPresets(mergeWithDefaults({ presets: [] }));
  assert.ok(!defaults.presets.some((p) => p.id === 'gpt-6-2-sol'), 'gpt-6-2-sol não deve aparecer nos defaults públicos');

  assert.equal(narrativePresetVisible({ id: 'gpt-6-2-sol', family: 'openai', groupRoute: 'Gpt-sol-6.2' }), false);
  assert.equal(narrativeRouteVisible('Gpt-sol-6.2'), false);
  assert.equal(narrativeRouteVisible('cx/gpt-6.2-sol'), false);
  assert.equal(narrativeRouteVisible('cx/gpt-6.2-sol(high)'), false);

  const legacyServerPayload = {
    presets: [
      { id: 'gemini-helium', groupRoute: 'antigravity:gemini-helium', selectable: true, routes: [{ id: 'antigravity:gemini-helium' }] },
      {
        id: 'gpt-6-2-sol',
        groupRoute: 'Gpt-sol-6.2',
        family: 'openai',
        selectable: true,
        routes: [{ id: 'Gpt-sol-6.2' }, { id: 'cx/gpt-6.2-sol' }],
      },
      {
        id: 'generic',
        selectable: true,
        routes: [{ id: 'Gpt-sol-6.2' }, { id: 'cx/gpt-6.2-sol' }, { id: 'custom/other' }],
      },
    ],
  };

  const merged = mergeWithDefaults(publicPresets(legacyServerPayload));
  assert.ok(!merged.presets.some((p) => p.id === 'gpt-6-2-sol'), 'gpt-6-2-sol vindo de servidor antigo/cache deve ser filtrado');
  const generic = merged.presets.find((p) => p.id === 'generic');
  assert.deepEqual(generic?.routes?.map((r) => r.id), ['custom/other']);

  assert.equal(
    normalizeChatPreset({ id: 'g1', presetId: 'generic', routeId: 'Gpt-sol-6.2' }).presetId,
    'generic'
  );
  assert.equal(
    normalizeChatPreset({ id: 'g2', presetId: null, routeId: 'cx/gpt-6.2-sol(high)' }).presetId,
    null
  );
});
