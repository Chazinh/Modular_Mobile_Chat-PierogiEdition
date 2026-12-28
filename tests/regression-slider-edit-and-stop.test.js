import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {
  canOpenMessageMenu,
  clampPreferredPairs,
  createDebouncedSaver,
} from '../client/src/ui-helpers.js';

const ROOT = path.resolve(import.meta.dirname, '..');

test('preferredPairs slider debounce coalesces 20 rapid drags into a single save and flushes on close', () => {
  const saved = [];
  const timers = new Map();
  let nextId = 1;
  const setTimer = (fn, ms) => {
    const id = nextId++;
    timers.set(id, { fn, ms });
    return id;
  };
  const clearTimer = (id) => {
    timers.delete(id);
  };

  const saver = createDebouncedSaver((v) => saved.push(v), 400, { setTimer, clearTimer });
  // Simulate dragging the slider across 20 values (15 -> 35) without waiting.
  for (let v = 16; v <= 35; v++) {
    saver.schedule(clampPreferredPairs(v));
  }
  assert.equal(saved.length, 0, 'dragging slider must not dispatch immediate PUT requests per tick');
  assert.equal(timers.size, 1, 'only one pending debounce timer may exist while dragging');
  assert.equal(saver.isDirty(), true);

  // Firing the single debounce timer sends only the final settled value.
  const [[timerId, entry]] = [...timers.entries()];
  assert.equal(entry.ms, 400);
  timers.delete(timerId);
  entry.fn();
  assert.deepEqual(saved, [35]);
  assert.equal(saver.isDirty(), false);

  // Dragging again and closing the drawer immediately flushes once without duplicating.
  saver.schedule(clampPreferredPairs(48));
  assert.equal(saver.flush(), true);
  assert.deepEqual(saved, [35, 48]);
  assert.equal(timers.size, 0);
  assert.equal(saver.flush(), false);

  // Boundary clamping (8..50).
  assert.equal(clampPreferredPairs(2), 8);
  assert.equal(clampPreferredPairs(99), 50);
  assert.equal(clampPreferredPairs('invalid'), 15);
});

test('SettingsDrawer wires preferredPairs to local state + debounced saver with flush on back/close/unmount', () => {
  const src = fs.readFileSync(path.join(ROOT, 'client/src/components/SettingsDrawer.jsx'), 'utf8');
  assert.match(src, /const \[pairs, setPairs\] = useState/);
  assert.match(src, /pairsSaverRef\.current = createDebouncedSaver/);
  assert.match(src, /onChange=\{\(e\) => changePairs\(e\.target\.value\)\}/);
  assert.doesNotMatch(
    src,
    /onChange=\{\(e\) => save\(\{\s*settings:\s*\{\s*context:/,
    'preferredPairs slider must never call save() directly on every onChange tick'
  );
  assert.match(src, /onBack=\{\(\) => \{\s*flushPairs\(\);\s*setPage\(null\);\s*\}\}/);
  assert.match(src, /useEffect\(\(\) => \(\) => flushPendingSaves\(\), \[\]\)/);
});

test('user messages remain editable while busy, assistant messages remain locked while busy', () => {
  assert.equal(canOpenMessageMenu({ role: 'user', id: 'u1' }, true), true);
  assert.equal(canOpenMessageMenu({ role: 'user', id: 'u1' }, false), true);
  assert.equal(canOpenMessageMenu({ role: 'assistant', id: 'a1' }, true), false);
  assert.equal(canOpenMessageMenu({ role: 'assistant', id: 'a1' }, false), true);
});

test('ChatView interrupts active generation before editing/deleting and handles pre/post-ack stop reliably', () => {
  const chatSrc = fs.readFileSync(path.join(ROOT, 'client/src/components/ChatView.jsx'), 'utf8');
  const apiSrc = fs.readFileSync(path.join(ROOT, 'client/src/api.js'), 'utf8');

  // openMenu uses canOpenMessageMenu(m, busy)
  assert.match(chatSrc, /canOpenMessageMenu\(m, busy\)/);

  // saveEdit interrupts active generation before dispatching mode: 'edit'
  assert.match(
    chatSrc,
    /if \(m\.role === 'user'\) \{\s*if \(busyRef\.current\) \{\s*await interruptActiveGeneration\(\{ silent: true \}\);\s*\}/
  );

  // Pre-ack stop clears pending/busy without setOffline(true) and sends stopGeneration(..., 'active', body)
  assert.match(chatSrc, /api\.stopGeneration\(chatId, 'active', body\)/);
  assert.match(chatSrc, /e\.status === 499 \|\| e\.code === 'GENERATION_CANCELLED'/);

  // Post-ack stop reconciles directly if SSE done frame stalls and StreamCard no longer reverts after 6s timeout
  assert.match(chatSrc, /await finishRun\(ctx\);/);
  assert.match(chatSrc, /<StreamCard onStop=\{onStop\} idle=\{offline\} stopping=\{!!stream\?\.stopping\} \/>/);
  assert.doesNotMatch(chatSrc, /setTimeout\(\(\) => setStopping\(false\), 6000\)/);

  // api.stopGeneration accepts optional body ({ opId }) and defaults genId to 'active'
  assert.match(apiSrc, /stopGeneration:\s*\(chatId,\s*genId = 'active',\s*body = undefined\)/);
});
