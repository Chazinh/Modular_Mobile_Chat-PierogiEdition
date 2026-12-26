import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { DEFAULT_PRESETS } from '../client/src/default-presets.js';
import { mergeWithDefaults } from '../client/src/api.js';

const chatViewSource = fs.readFileSync(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8');

test('Regressão: Gemini Helium expõe esforço low e usa low como padrão no cliente', () => {
  const helium = DEFAULT_PRESETS.presets.find((p) => p.id === 'gemini-helium');
  assert.ok(helium);
  assert.deepEqual(helium.efforts, ['low', 'medium', 'high']);
  assert.equal(helium.defaultEffort, 'low');

  const staleCached = {
    presets: [
      {
        id: 'gemini-helium',
        groupRoute: 'antigravity:gemini-helium',
        efforts: ['medium', 'high'],
        defaultEffort: 'high',
        routes: [{ id: 'antigravity:gemini-helium' }],
      },
      { id: 'generic', label: 'Outro modelo', routes: [] },
    ],
  };
  const merged = mergeWithDefaults(staleCached);
  const mergedHelium = merged.presets.find((p) => p.id === 'gemini-helium');
  assert.deepEqual(mergedHelium.efforts, ['low', 'medium', 'high']);
  assert.equal(mergedHelium.defaultEffort, 'low');
});

test('Regressão: ChatView usa esforço low ao migrar para Gemini Helium', () => {
  assert.ok(
    chatViewSource.includes("presetId: 'gemini-helium', routeId: 'antigravity:gemini-helium', effort: 'low'"),
    'ChatView deve selecionar effort: low ao trocar para Gemini Helium'
  );
  assert.ok(
    !chatViewSource.includes("presetId: 'gemini-helium', routeId: 'antigravity:gemini-helium', effort: 'high'"),
    'ChatView não deve voltar a usar effort: high por padrão no Helium'
  );
});
