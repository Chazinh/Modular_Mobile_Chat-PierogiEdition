import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {
  TOP_BAR_HANDLE_FADE_END,
  TOP_BAR_POP_END,
  topBarHandleOpacity,
  topBarPopProgress,
  TopBarMotion,
} from '../client/src/top-bar-motion.js';
import { nextTopBarStage } from '../client/src/gestures.js';

function makeNode(rect = { left: 0, top: 0, width: 40, height: 40 }) {
  const listeners = new Map();
  const classes = new Set();
  return {
    style: {},
    dataset: {},
    scrollTop: 0,
    classList: {
      toggle: (name, force) => {
        if (force === undefined) {
          if (classes.has(name)) classes.delete(name);
          else classes.add(name);
          return classes.has(name);
        }
        if (force) classes.add(name);
        else classes.delete(name);
        return force;
      },
      contains: (name) => classes.has(name),
    },
    addEventListener: (type, fn) => listeners.set(type, [...(listeners.get(type) || []), fn]),
    removeEventListener: (type, fn) => listeners.set(type, (listeners.get(type) || []).filter((f) => f !== fn)),
    dispatch(type, event = {}) {
      for (const fn of [...(listeners.get(type) || [])]) fn(event);
    },
    listenerCount: (type) => (listeners.get(type) || []).length,
    getBoundingClientRect: () => rect,
    querySelectorAll: () => [],
    setPointerCapture: () => {},
    releasePointerCapture: () => {},
  };
}

test('v5.0.2 bubble explosion: handle pill shrinks and fades completely BEFORE the soap bubble bursts', () => {
  assert.equal(topBarHandleOpacity(0), 1);
  assert.ok(TOP_BAR_HANDLE_FADE_END < 0.5, 'handle must vanish before bubble swell ends at 0.5');
  assert.ok(topBarHandleOpacity(TOP_BAR_HANDLE_FADE_END * 0.5) < 0.25, 'handle dissolves rapidly into bubble');
  assert.equal(topBarHandleOpacity(TOP_BAR_HANDLE_FADE_END), 0);
  assert.equal(topBarHandleOpacity(0.5), 0);
  assert.equal(topBarHandleOpacity(0.6), 0);
  assert.equal(topBarHandleOpacity(TOP_BAR_POP_END), 0);
  assert.equal(topBarHandleOpacity(1), 0);

  const originalRAF = globalThis.requestAnimationFrame;
  const originalCAF = globalThis.cancelAnimationFrame;
  const originalMatchMedia = globalThis.matchMedia;
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  globalThis.matchMedia = () => ({ matches: false });

  try {
    const bar = makeNode({ left: 0, top: 0, width: 390, height: 52 });
    const handle = makeNode({ left: 120, top: 6, width: 150, height: 30 });
    const bubble = makeNode({ left: 163, top: -11, width: 64, height: 64 });
    const ring = makeNode({ left: 163, top: -11, width: 64, height: 64 });
    const motion = new TopBarMotion({ bar, handle, bubble, ring, onState: () => {} });

    // At rest (p = 0): pill visible at natural scale, bubble & ring hidden
    assert.equal(Number(handle.style.opacity), 1);
    assert.equal(handle.style.visibility, '');
    assert.equal(handle.style.transform, '');
    assert.equal(handle.classList.contains('mc-bar-handle-animating'), false);
    assert.equal(Number(bubble.style.opacity), 0);
    assert.equal(Number(ring.style.opacity), 0);

    // Mid-dissolve (p = 0.14): pill shrinks (< 1) and fades while bubble swells
    motion.p = 0.14;
    motion.render();
    assert.ok(Number(handle.style.opacity) < 0.2);
    assert.match(handle.style.transform, /^scale\(0\./);
    assert.equal(handle.classList.contains('mc-bar-handle-animating'), true);
    assert.ok(Number(bubble.style.opacity) > 0.7);

    // Just before burst (p = 0.5) and mid-burst (p = 0.6): handle is 100% gone so it never overlaps the explosion
    for (const p of [TOP_BAR_HANDLE_FADE_END, 0.5, 0.6, TOP_BAR_POP_END]) {
      motion.p = p;
      motion.render();
      assert.equal(Number(handle.style.opacity), 0, `handle opacity must be 0 at p=${p}`);
      assert.equal(handle.style.visibility, 'hidden', `handle visibility must be hidden at p=${p}`);
    }
    motion.p = 0.6;
    motion.render();
    assert.ok(topBarPopProgress(0.6) > 0 && topBarPopProgress(0.6) < 1);
    assert.ok(Number(ring.style.opacity) > 0, 'burst ring must be visible during pop');
    assert.ok(Number(bubble.style.opacity) > 0, 'soap bubble must be visible during pop fade');

    // Return to rest (p = 0): pill cleanly restores
    motion.p = 0;
    motion.render();
    assert.equal(Number(handle.style.opacity), 1);
    assert.equal(handle.style.visibility, '');
    assert.equal(handle.style.transform, '');
    assert.equal(handle.classList.contains('mc-bar-handle-animating'), false);
  } finally {
    globalThis.requestAnimationFrame = originalRAF;
    globalThis.cancelAnimationFrame = originalCAF;
    if (originalMatchMedia) globalThis.matchMedia = originalMatchMedia;
    else delete globalThis.matchMedia;
  }
});

test('v5.0.2 TopBarMotion.measure falls back to bubble center when handle is tucked above viewport', () => {
  const originalRAF = globalThis.requestAnimationFrame;
  const originalCAF = globalThis.cancelAnimationFrame;
  const originalMatchMedia = globalThis.matchMedia;
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  globalThis.matchMedia = () => ({ matches: true });
  try {
    const bar = makeNode({ left: 0, top: 0, width: 390, height: 52 });
    const handle = makeNode({ left: 120, top: -48, width: 150, height: 30 });
    const bubble = makeNode({ left: 163, top: -11, width: 64, height: 64 });
    const ring = makeNode({ left: 163, top: -11, width: 64, height: 64 });
    const motion = new TopBarMotion({ bar, handle, bubble, ring, onState: () => {} });
    motion.measure();
    assert.equal(motion.center.x, 195);
    assert.equal(motion.center.y, 21);
  } finally {
    globalThis.requestAnimationFrame = originalRAF;
    globalThis.cancelAnimationFrame = originalCAF;
    if (originalMatchMedia) globalThis.matchMedia = originalMatchMedia;
    else delete globalThis.matchMedia;
  }
});

test('v5.0.2 2-stage pull-down stealth transitions: hidden -> peek -> open -> hidden', async () => {
  // Pure state helper checks
  assert.equal(nextTopBarStage({ currentStage: 'hidden', action: 'pull_down', dy: 12, fromTopZone: true }), 'hidden');
  assert.equal(nextTopBarStage({ currentStage: 'hidden', action: 'pull_down', dy: 28, fromTopZone: true }), 'peek');
  assert.equal(nextTopBarStage({ currentStage: 'hidden', action: 'pull_down', dy: 28, scrollTop: 200, fromTopZone: false }), 'hidden');
  assert.equal(nextTopBarStage({ currentStage: 'hidden', action: 'pull_down', dy: 48, scrollTop: 0, fromTopZone: false }), 'peek');
  assert.equal(nextTopBarStage({ currentStage: 'peek', action: 'pull_down', dy: 10 }), 'opening');
  assert.equal(nextTopBarStage({ currentStage: 'peek', action: 'swipe_up' }), 'hidden');
  assert.equal(nextTopBarStage({ currentStage: 'peek', action: 'scroll_dismiss' }), 'hidden');
  assert.equal(nextTopBarStage({ currentStage: 'peek', action: 'body_tap' }), 'hidden');
  assert.equal(nextTopBarStage({ currentStage: 'open', action: 'close_open' }), 'hidden');

  // Execute real useTopBar hook for full 2-stage gesture lifecycle
  const originalRAF = globalThis.requestAnimationFrame;
  const originalCAF = globalThis.cancelAnimationFrame;
  const originalMatchMedia = globalThis.matchMedia;
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  globalThis.matchMedia = () => ({ matches: true });

  const refs = [];
  const states = [];
  const callbacks = [];
  const layoutSlots = [];
  const effectSlots = [];
  let ri = 0, si = 0, ci = 0, li = 0, ei = 0;
  const depsChanged = (prev, next) => !prev || !next || prev.length !== next.length || next.some((d, i) => !Object.is(d, prev[i]));

  globalThis.__mcHooks502 = {
    useRef: (init) => {
      const i = ri++;
      if (!(i in refs)) refs[i] = { current: init };
      return refs[i];
    },
    useState: (init) => {
      const i = si++;
      if (!(i in states)) states[i] = typeof init === 'function' ? init() : init;
      const set = (next) => { states[i] = typeof next === 'function' ? next(states[i]) : next; };
      return [states[i], set];
    },
    useCallback: (fn, deps) => {
      const i = ci++;
      const prev = callbacks[i];
      if (!prev || depsChanged(prev.deps, deps)) callbacks[i] = { fn, deps };
      return callbacks[i].fn;
    },
    useLayoutEffect: (fn, deps) => {
      const i = li++;
      const prev = layoutSlots[i];
      if (depsChanged(prev?.deps, deps)) layoutSlots[i] = { fn, deps, run: true, cleanup: prev?.cleanup };
    },
    useEffect: (fn, deps) => {
      const i = ei++;
      const prev = effectSlots[i];
      if (depsChanged(prev?.deps, deps)) effectSlots[i] = { fn, deps, run: true, cleanup: prev?.cleanup };
    },
  };
  globalThis.__mcDrawer502 = {
    EDGE_PX: 24,
    pullEvent: () => {},
    resetPull: () => {},
    VelocityTracker: class { reset() {} push() {} velocity() { return 0; } },
  };
  globalThis.__mcTopBar502 = { TopBarMotion };

  const flushEffects = () => {
    for (const slot of layoutSlots) {
      if (slot?.run) { slot.cleanup?.(); slot.cleanup = slot.fn(); slot.run = false; }
    }
    for (const slot of effectSlots) {
      if (slot?.run) { slot.cleanup?.(); slot.cleanup = slot.fn(); slot.run = false; }
    }
  };

  try {
    const gesturesSrc = await fs.readFile(new URL('../client/src/gestures.js', import.meta.url), 'utf8');
    const patched = gesturesSrc
      .replace(/import \{[^}]+\} from 'react';/, 'const { useCallback, useEffect, useLayoutEffect, useRef, useState } = globalThis.__mcHooks502;')
      .replace(/import \{[^}]+\} from '\.\/drawer-motion\.js';/, 'const { EDGE_PX, pullEvent, resetPull, VelocityTracker } = globalThis.__mcDrawer502;')
      .replace(/import \{ TopBarMotion \} from '\.\/top-bar-motion\.js';/, 'const { TopBarMotion } = globalThis.__mcTopBar502;');
    const { useTopBar } = await import('data:text/javascript,' + encodeURIComponent(patched + '\n//v502'));

    const nodes = {
      bar: makeNode({ left: 0, top: 0, width: 390, height: 52 }),
      handle: makeNode({ left: 120, top: 6, width: 150, height: 30 }),
      bubble: makeNode({ left: 163, top: -11, width: 64, height: 64 }),
      ring: makeNode({ left: 163, top: -11, width: 64, height: 64 }),
      zone: makeNode({ left: 0, top: 0, width: 390, height: 42 }),
      scroller: makeNode({ left: 0, top: 0, width: 390, height: 800 }),
    };
    const scrollRef = { current: nodes.scroller };
    const render = () => {
      ri = si = ci = li = ei = 0;
      const tb = useTopBar(true, { scrollRef });
      tb.barRef.current = nodes.bar;
      tb.handleRef.current = nodes.handle;
      tb.bubbleRef.current = nodes.bubble;
      tb.ringRef.current = nodes.ring;
      tb.revealZoneRef.current = nodes.zone;
      flushEffects();
      return tb;
    };

    // 1. Default rest state is 'hidden' (stealth: no green dot visible)
    let tb = render();
    assert.equal(tb.stage, 'hidden');
    assert.equal(tb.peek, false);
    assert.equal(tb.open, false);

    // 2. 1st pull-down on top zone reveals 'peek' and does NOT burst open even if dragged very far
    nodes.zone.dispatch('pointerdown', { pointerId: 1, isPrimary: true, pointerType: 'touch', clientX: 190, clientY: 12 });
    nodes.zone.dispatch('pointermove', { pointerId: 1, clientX: 190, clientY: 44 });
    nodes.zone.dispatch('pointermove', { pointerId: 1, clientX: 190, clientY: 180 });
    nodes.zone.dispatch('pointerup', { pointerId: 1 });
    tb = render();
    assert.equal(tb.stage, 'peek', '1st pull-down must stop at peek, never burst in one gesture');
    assert.equal(tb.peek, true);
    assert.equal(tb.open, false);

    // 3. Tapping body below top zone tucks 'peek' back to 'hidden'
    tb.onBodyPointerDown({ clientY: 200 });
    tb = render();
    assert.equal(tb.stage, 'hidden');

    // 4. Scrolling down while at top reveals 'peek', scrolling messages >= 24px dismisses it
    nodes.scroller.scrollTop = 0;
    nodes.scroller.dispatch('touchstart', { touches: [{ clientX: 180, clientY: 120 }] });
    nodes.scroller.dispatch('touchmove', { touches: [{ clientX: 180, clientY: 170 }] });
    nodes.scroller.dispatch('touchend', {});
    tb = render();
    assert.equal(tb.stage, 'peek');
    nodes.scroller.scrollTop = 40;
    nodes.scroller.dispatch('scroll', {});
    tb = render();
    assert.equal(tb.stage, 'hidden');

    // 5. Reveal again and swipe up on pill -> 'hidden'
    tb.reveal();
    tb = render();
    assert.equal(tb.stage, 'peek');
    nodes.handle.dispatch('pointerdown', { pointerId: 2, isPrimary: true, pointerType: 'touch', clientX: 190, clientY: 24 });
    nodes.handle.dispatch('pointermove', { pointerId: 2, clientX: 190, clientY: 2 });
    nodes.handle.dispatch('pointerup', { pointerId: 2 });
    tb = render();
    assert.equal(tb.stage, 'hidden');

    // 6. 2-stage burst: 1st pull-down -> 'peek', 2nd pull-down on pill -> 'open'
    nodes.zone.dispatch('pointerdown', { pointerId: 3, isPrimary: true, pointerType: 'touch', clientX: 190, clientY: 10 });
    nodes.zone.dispatch('pointermove', { pointerId: 3, clientX: 190, clientY: 42 });
    nodes.zone.dispatch('pointerup', { pointerId: 3 });
    tb = render();
    assert.equal(tb.stage, 'peek');
    nodes.handle.dispatch('pointerdown', { pointerId: 4, isPrimary: true, pointerType: 'touch', clientX: 190, clientY: 20 });
    nodes.handle.dispatch('pointermove', { pointerId: 4, clientX: 190, clientY: 140 });
    nodes.handle.dispatch('pointerup', { pointerId: 4 });
    tb = render();
    assert.equal(tb.stage, 'open');
    assert.equal(tb.open, true);
    assert.equal(tb.settled, true);

    // 7. Closing 'open' returns straight to 'hidden' (no lingering green dot)
    tb.hide();
    tb = render();
    assert.equal(tb.stage, 'hidden');
    assert.equal(tb.peek, false);
    assert.equal(tb.open, false);
  } finally {
    delete globalThis.__mcHooks502;
    delete globalThis.__mcDrawer502;
    delete globalThis.__mcTopBar502;
    globalThis.requestAnimationFrame = originalRAF;
    globalThis.cancelAnimationFrame = originalCAF;
    if (originalMatchMedia) globalThis.matchMedia = originalMatchMedia;
    else delete globalThis.matchMedia;
  }
});

test('v5.0.2 compact assistant footer (~30% smaller buttons/icons/spacing) & stealth shell contracts', async () => {
  const [chatView, indexCss, glassCss] = await Promise.all([
    fs.readFile(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/index.css', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/glass.css', import.meta.url), 'utf8'),
  ]);

  // Footer icons shrunk ~30%: FastForward 22->15, RotateCcw 20->14, Layers 12->10, Square 16->12
  assert.match(chatView, /<FastForward size=\{15\}/);
  assert.match(chatView, /<RotateCcw size=\{14\}/);
  assert.match(chatView, /<Layers size=\{10\}/);
  assert.match(chatView, /<Square size=\{12\}/);
  assert.match(chatView, /mc-assistant-card-footer/);

  // Footer action buttons & vertical strip ~30% tighter
  assert.match(indexCss, /\.mc-chat-action\s*\{[\s\S]*?width:\s*25px;[\s\S]*?height:\s*25px;/);
  assert.match(indexCss, /\.mc-assistant-footer\s*\{[\s\S]*?margin-top:\s*7px;[\s\S]*?padding-top:\s*5px;/);
  assert.match(indexCss, /\.mc-assistant-card\.mc-assistant-card-footer\s*\{\s*padding-bottom:\s*9px;\s*\}/);

  // Stealth shell wraps handle and avoids backdrop-filter blur during bubble animation
  assert.match(chatView, /mc-bar-reveal-zone/);
  assert.match(chatView, /mc-bar-peek-shell/);
  assert.match(chatView, /topBar\.peek\s*\?\s*'mc-bar-peek-visible'\s*:\s*''/);
  assert.match(glassCss, /\.mc-bar-peek-shell\.mc-bar-open\s+\.mc-bar-handle,\s*[\r\n]+\.mc-bar-handle\.mc-bar-handle-animating\s*\{[\s\S]*?backdrop-filter:\s*none;/);
  assert.doesNotMatch(glassCss, /background-attachment:\s*fixed/, 'fixed background breaks scale transforms and flickers on Android keyboard resize');
  assert.match(indexCss, /button:focus-visible\s*\{[^}]*230 \* var\(--mc-tr, 1\)[^}]*146 \* var\(--mc-tg, 1\)[^}]*196 \* var\(--mc-tb, 1\)/);
  assert.doesNotMatch(indexCss, /button:focus-visible\s*\{[^}]*167 \* var\(--mc-tr, 1\)/);
});
