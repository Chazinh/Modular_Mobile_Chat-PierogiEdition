import { flushSync } from 'react-dom';
import { TopBarMotion, TOP_BAR_POP_END, topBarPopProgress } from './top-bar-motion.js';
import { springStep } from './drawer-motion.js';

let current = null;
let revision = 0;
let activeTransition = false;
let idlePromise = null;
let resolveIdle = null;

// Snappy, near-critically-damped spring (~280 ms) tuned for 60/90/120 Hz mobile chat expansion.
export const CHAT_OPEN_SPRING = { k: 460, c: 40 };

const boxCurve = [0];
let boxState = { x: 0, v: 0 };
for (let i = 0; i < 60; i++) {
  boxState = springStep(boxState, 1, 1 / 60, CHAT_OPEN_SPRING.k, CHAT_OPEN_SPRING.c);
  boxCurve.push(boxState.x);
  if (Math.abs(boxState.x - 1) < .004 && Math.abs(boxState.v) < .05) break;
}
boxCurve[boxCurve.length - 1] = 1;

export function isTransitionActive() {
  return activeTransition;
}

export function whenTransitionIdle() {
  return activeTransition && idlePromise ? idlePromise : Promise.resolve();
}

function beginTransitionIdleGate() {
  if (!activeTransition) {
    activeTransition = true;
    idlePromise = new Promise((resolve) => { resolveIdle = resolve; });
  }
}

function endTransitionIdleGate() {
  if (!activeTransition) return;
  activeTransition = false;
  const done = resolveIdle;
  resolveIdle = null;
  idlePromise = null;
  done?.();
}

function soapElements(origin) {
  const make = (className, faceClass) => {
    const el = document.createElement('span');
    el.className = className; el.setAttribute('aria-hidden', 'true');
    Object.assign(el.style, { left: `${origin.x}px`, top: `${origin.y}px`, zIndex: '120' });
    const face = document.createElement('span'); face.className = faceClass;
    el.append(face); document.body.append(el); return el;
  };
  return { bubble: make('mc-bar-bubble', 'mc-glass-pill mc-bar-bubble-face absolute inset-0'), ring: make('mc-bar-ring', 'mc-bar-ring-face') };
}

function normalizeStartRect(rect, viewport) {
  const width = Math.max(1, viewport?.width || 360);
  const height = Math.max(1, viewport?.height || 800);
  const r = rect && rect.width > 0 && rect.height > 0
    ? rect
    : { left: Math.max(0, width * 0.04), top: Math.min(height * 0.25, 120), width: Math.max(68, width * 0.92), height: 76 };
  return { width, height, r };
}

// Pure GPU-compositor keyframes (ONLY transform + opacity). Never animate borderRadius or
// boxShadow on the full-screen .mc-chat layer: Blink demotes them to main-thread CPU repaints.
export function computeExpandFrames(rect, viewport) {
  const { width, height, r } = normalizeStartRect(rect, viewport);
  return boxCurve.map((rawP) => {
    const p = Math.max(0, Math.min(1.02, rawP));
    const clampedP = Math.min(1, p);
    const sx = Math.max(0.05, r.width / width + (1 - r.width / width) * p);
    const sy = Math.max(0.05, r.height / height + (1 - r.height / height) * p);
    const tx = r.left * (1 - clampedP);
    const ty = r.top * (1 - clampedP);
    const opacity = Math.min(1, 0.88 + clampedP * 0.6);
    return {
      transform: `translate3d(${tx.toFixed(2)}px,${ty.toFixed(2)}px,0) scale(${sx.toFixed(4)},${sy.toFixed(4)})`,
      opacity: Number(opacity.toFixed(3)),
    };
  });
}

// Lightweight compositor-only keyframes for the transient plum-pearl rim overlay (rasterized once).
export function computeRimFrames(rect, viewport) {
  const { width, height, r } = normalizeStartRect(rect, viewport);
  return boxCurve.map((rawP) => {
    const p = Math.max(0, Math.min(1.02, rawP));
    const clampedP = Math.min(1, p);
    const sx = Math.max(0.05, r.width / width + (1 - r.width / width) * p);
    const sy = Math.max(0.05, r.height / height + (1 - r.height / height) * p);
    const tx = r.left * (1 - clampedP);
    const ty = r.top * (1 - clampedP);
    const pop = topBarPopProgress(clampedP);
    const rimOpacity = Math.min(1, clampedP * 2.4) * (1 - pop);
    return {
      transform: `translate3d(${tx.toFixed(2)}px,${ty.toFixed(2)}px,0) scale(${sx.toFixed(4)},${sy.toFixed(4)})`,
      opacity: Number(rimOpacity.toFixed(3)),
    };
  });
}

function readEyeCareTint() {
  try {
    const s = getComputedStyle(document.documentElement);
    const num = (k) => {
      const v = parseFloat(s.getPropertyValue(k));
      return Number.isFinite(v) ? v : 1;
    };
    return { r: num('--mc-tr'), g: num('--mc-tg'), b: num('--mc-tb') };
  } catch {
    return { r: 1, g: 1, b: 1 };
  }
}

function createRimOverlay(radius, tint) {
  if (typeof document === 'undefined' || !document.body || typeof document.createElement !== 'function') return null;
  const safeRadius = Number.isFinite(radius) && radius >= 0 ? radius : 20;
  const ch = (base, k) => Math.round(Math.min(255, Math.max(0, base * (tint?.[k] ?? 1))));
  const rimRgb = `${ch(230, 'r')}, ${ch(146, 'g')}, ${ch(196, 'b')}`;
  const glowRgb = `${ch(244, 'r')}, ${ch(182, 'g')}, ${ch(224, 'b')}`;
  const el = document.createElement('span');
  el.setAttribute('aria-hidden', 'true');
  Object.assign(el.style, {
    position: 'fixed',
    inset: '0',
    zIndex: '36',
    pointerEvents: 'none',
    transformOrigin: '0 0',
    borderRadius: `${safeRadius}px`,
    border: `1.5px solid rgba(${rimRgb}, 0.46)`,
    boxShadow: `inset 0 0 10px rgba(${glowRgb}, 0.22)`,
    willChange: 'transform, opacity',
    contain: 'strict',
  });
  document.body.append(el);
  return el;
}

function expandChatBox(update, rect, source, token, onDone) {
  const width = window.innerWidth, height = window.innerHeight;
  const radius = source?.radius ?? (source && typeof getComputedStyle === 'function' ? parseFloat(getComputedStyle(source).borderTopLeftRadius) || 20 : 20);
  const tint = readEyeCareTint();
  beginTransitionIdleGate();
  try {
    flushSync(update);
  } catch {
    update();
  }
  const page = document.querySelector('.mc-chat');
  if (!page || typeof page.animate !== 'function') {
    endTransitionIdleGate();
    onDone?.();
    return;
  }
  const old = {
    transform: page.style.transform,
    transformOrigin: page.style.transformOrigin,
    opacity: page.style.opacity,
    overflow: page.style.overflow,
    contain: page.style.contain,
    willChange: page.style.willChange,
  };
  const frames = computeExpandFrames(rect, { width, height });
  const rimFrames = computeRimFrames(rect, { width, height });
  const rimEl = createRimOverlay(radius, tint);

  page.style.transformOrigin = '0 0';
  page.style.overflow = 'hidden';
  page.style.contain = 'layout style paint';
  page.style.willChange = 'transform, opacity';
  page.style.transform = frames[0].transform;
  page.style.opacity = String(frames[0].opacity);
  if (rimEl) {
    rimEl.style.transform = rimFrames[0].transform;
    rimEl.style.opacity = String(rimFrames[0].opacity);
  }

  const duration = Math.round((boxCurve.length - 1) * 1000 / 60);
  const reveal = Math.round(Math.max(0, boxCurve.findIndex(p => p >= TOP_BAR_POP_END)) * 1000 / 60);
  let cleaned = false;
  let fallbackTimer = 0;
  let animation = null;
  let rimAnim = null;
  let content = [];
  const clean = () => {
    if (cleaned) return;
    cleaned = true;
    clearTimeout(fallbackTimer);
    rimEl?.remove?.();
    Object.assign(page.style, old);
    page.querySelector('.mc-scroll')?.dispatchEvent(new Event('scroll'));
    if (current?.token === token) current = null;
    endTransitionIdleGate();
    onDone?.();
  };
  try {
    animation = page.animate(frames, { duration, easing: 'linear', fill: 'both' });
    if (rimEl && typeof rimEl.animate === 'function') {
      rimAnim = rimEl.animate(rimFrames, { duration, easing: 'linear', fill: 'both' });
    }
    const children = [...page.querySelectorAll(':scope > .mc-scroll, .mc-composer-shell')];
    content = children.map(el => el.animate([{ opacity: 0 }, { opacity: 1 }], { delay: reveal, duration: Math.max(90, duration - reveal + 40), fill: 'backwards', easing: 'ease-out' }));
  } catch {
    clean();
    return;
  }
  fallbackTimer = setTimeout(clean, duration + 140);
  current = {
    token,
    cancel: () => {
      animation?.cancel();
      rimAnim?.cancel();
      content.forEach(a => a.cancel());
      clean();
    },
  };
  animation.finished.catch(() => {}).finally(clean);
}

// The same bubble, pop ring and release springs used by the chat's top bar.
// The original button is the handle; no icon/image is cloned.
export function transitionTo(update, selector, source, onDone) {
  const token = ++revision;
  current?.cancel();
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
    update();
    onDone?.();
    return;
  }
  const rect = source?.getBoundingClientRect?.();
  if (selector === '.mc-chat') { expandChatBox(update, rect, source, token, onDone); return; }
  const origin = { x: rect ? rect.left + rect.width / 2 : window.innerWidth / 2, y: rect ? rect.top + rect.height / 2 : 48 };
  const handle = source?.style ? source : { style: {}, getBoundingClientRect: () => ({ left: origin.x, top: origin.y, width: 0, height: 0 }) };
  const old = { transform: handle.style.transform, opacity: handle.style.opacity, transition: handle.style.transition };
  handle.style.transition = 'none';
  const { bubble, ring } = soapElements(origin);
  let groups = [], committed = false, motion;
  const bar = { style: {}, querySelectorAll: () => groups };
  const clean = () => {
    bubble.remove(); ring.remove();
    Object.assign(handle.style, old);
    for (const el of groups) { el.style.transform = ''; el.style.opacity = ''; }
    if (current?.token === token) current = null;
    onDone?.();
  };
  const collect = () => {
    const page = [...document.querySelectorAll(selector)].at(-1);
    if (!page) return [];
    if (selector === '.mc-chat') return [...page.querySelectorAll(':scope > .mc-scroll > .mc-col, .mc-composer-shell')];
    return [...page.querySelectorAll(':scope > header > .mc-col, :scope > .overflow-y-auto > .mc-col')];
  };
  motion = new TopBarMotion({
    bar, handle, bubble, ring, origin,
    onProgress: p => {
      if (!committed && p >= TOP_BAR_POP_END && token === revision) {
        committed = true;
        flushSync(update);
        groups = collect();
        motion.measure();
      }
    },
    onState: state => { if (state === 'open') { motion.destroy(); clean(); } },
  });
  current = { token, cancel: () => { motion.destroy(); clean(); } };
  motion.open();
}
