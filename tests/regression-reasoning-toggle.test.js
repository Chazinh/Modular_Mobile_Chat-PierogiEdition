import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { DEFAULT_PRESETS } from '../client/src/default-presets.js';

// Dynamically extract and load isReasoningModel and showEffortSelector directly from SettingsDrawer.jsx
const settingsDrawerSource = fs.readFileSync(new URL('../client/src/components/SettingsDrawer.jsx', import.meta.url), 'utf8');
const fnMatch = settingsDrawerSource.match(/export function isReasoningModel\(preset\) \{[\s\S]*?\n\}/);
if (!fnMatch) {
  throw new Error('isReasoningModel function declaration not found in SettingsDrawer.jsx');
}
const effortFnMatch = settingsDrawerSource.match(/export function showEffortSelector\(preset\) \{[\s\S]*?\n\}/);
if (!effortFnMatch) {
  throw new Error('showEffortSelector function declaration not found in SettingsDrawer.jsx');
}
const { isReasoningModel, showEffortSelector } = await import(
  'data:text/javascript,' + encodeURIComponent(`${fnMatch[0]}\n${effortFnMatch[0]}`)
);

test('R3: isReasoningModel returns false for falsy or empty presets', () => {
  assert.equal(isReasoningModel(null), false, 'null preset must return false');
  assert.equal(isReasoningModel(undefined), false, 'undefined preset must return false');
  assert.equal(isReasoningModel({}), false, 'empty preset object must return false');
});

test('R3: isReasoningModel returns false for mobile-local, generic and gemma-4', () => {
  assert.equal(isReasoningModel({ id: 'mobile-local', efforts: [] }), false, 'mobile-local by id must return false');
  assert.equal(isReasoningModel({ id: 'generic', efforts: [] }), false, 'generic by id must return false');
  assert.equal(isReasoningModel({ id: 'custom-local', family: 'local', efforts: ['low'] }), false, 'family local must return false');

  const gemma = DEFAULT_PRESETS.presets.find((p) => p.id === 'gemma-4');
  assert.ok(gemma, 'gemma-4 must exist in DEFAULT_PRESETS');
  assert.equal(isReasoningModel(gemma), false, 'gemma-4 must not be treated as reasoning model');
});

test('R3: isReasoningModel returns true for Gemini Helium and Gemini Neon, while showEffortSelector hides single-effort bar', () => {
  const helium = DEFAULT_PRESETS.presets.find((p) => p.id === 'gemini-helium');
  assert.ok(helium, 'Preset gemini-helium must exist in DEFAULT_PRESETS');
  assert.equal(isReasoningModel(helium), true, 'isReasoningModel must return true for gemini-helium');
  assert.equal(showEffortSelector(helium), true, 'showEffortSelector must return true for multi-effort gemini-helium');

  const neon = DEFAULT_PRESETS.presets.find((p) => p.id === 'gemini-neon');
  assert.ok(neon, 'Preset gemini-neon must exist in DEFAULT_PRESETS');
  assert.equal(isReasoningModel(neon), true, 'isReasoningModel must return true for gemini-neon');
  assert.equal(neon.thinkingCanDisable, true, 'gemini-neon must allow toggling deep thinking');
  assert.deepEqual(neon.efforts, ['low']);
  assert.equal(neon.defaultEffort, 'low');
  assert.equal(showEffortSelector(neon), false, 'showEffortSelector must hide effort bar for single-effort gemini-neon');

  const gemma = DEFAULT_PRESETS.presets.find((p) => p.id === 'gemma-4');
  assert.equal(showEffortSelector(gemma), false, 'showEffortSelector must return false for gemma-4');
});

test('R3: Thinking switch display condition evaluates correctly for controllable vs fixed vs non-reasoning models', () => {
  const canShowThinkingSwitch = (p) => isReasoningModel(p) && p?.thinkingCanDisable === true;

  // Non-reasoning models must evaluate to false
  assert.equal(canShowThinkingSwitch({ id: 'mobile-local', thinkingCanDisable: true }), false, 'mobile-local even with thinkingCanDisable true must be false');
  assert.equal(canShowThinkingSwitch({ id: 'generic', thinkingCanDisable: true }), false, 'generic even with thinkingCanDisable true must be false');
  assert.equal(canShowThinkingSwitch({ id: 'other', family: 'local', thinkingCanDisable: true }), false, 'local family must be false');
  assert.equal(canShowThinkingSwitch({ id: 'no-efforts', efforts: [], thinking: 'none', thinkingCanDisable: true }), false, 'none thinking must be false');

  // Reasoning models that CANNOT disable thinking must evaluate to false
  const fixedReasoning = { id: 'fixed-reasoning', efforts: ['high'], thinking: 'always', thinkingCanDisable: false };
  assert.equal(isReasoningModel(fixedReasoning), true);
  assert.equal(canShowThinkingSwitch(fixedReasoning), false);

  // Gemini Helium supports deep thinking toggle with low, medium and high efforts
  const helium = DEFAULT_PRESETS.presets.find((x) => x.id === 'gemini-helium');
  assert.ok(helium);
  assert.equal(canShowThinkingSwitch(helium), true, 'canShowThinkingSwitch must be true for gemini-helium');
  assert.deepEqual(helium.efforts, ['low', 'medium', 'high']);
});

test('R3: SettingsDrawer.jsx source code conforms strictly to R3 reasoning gate requirements', () => {
  assert.ok(
    settingsDrawerSource.includes('export function isReasoningModel(preset)'),
    'SettingsDrawer.jsx must declare and export isReasoningModel(preset)'
  );
  assert.ok(
    settingsDrawerSource.includes('isReasoningModel(preset) && preset?.thinkingCanDisable === true'),
    'Main page switch must be strictly guarded by isReasoningModel(preset) && preset?.thinkingCanDisable === true'
  );
  assert.ok(
    settingsDrawerSource.includes('isReasoningModel(p) && p.thinkingCanDisable === true'),
    'ModelPage switch must be strictly guarded by isReasoningModel(p) && p.thinkingCanDisable === true'
  );
  assert.ok(
    settingsDrawerSource.includes(') : isReasoningModel(p) ? ('),
    'ModelPage fallback disclaimer text must only be shown for reasoning models'
  );
  assert.ok(
    settingsDrawerSource.includes('const curCanDisable = isReasoningModel(cur) && cur?.thinkingCanDisable === true;'),
    'ModelPage curCanDisable must be guarded by isReasoningModel(cur) && cur?.thinkingCanDisable === true'
  );
});
