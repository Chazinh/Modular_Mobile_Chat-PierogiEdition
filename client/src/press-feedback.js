import { flushSync } from 'react-dom';
import { TopBarMotion, TOP_BAR_POP_END, TOP_BAR_OPEN_SPRING, topBarPopProgress } from './top-bar-motion.js';
import { springStep } from './drawer-motion.js';

let current = null;
let revision = 0;

const boxCurve = [0];
let boxState = { x: 0, v: 0 };
for (let i = 0; i < 120; i++) {
  boxState = springStep(boxState, 1, 1 / 60, TOP_BAR_OPEN_SPRING.k, TOP_BAR_OPEN_SPRING.c);
  boxCurve.push(boxState.x);
  if (Math.abs(boxState.x - 1) < .002 && Math.abs(boxState.v) < .02) break;
}
boxCurve[boxCurve.length - 1] = 1;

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

export function computeExpandFrames(rect, viewport, radius = 20, tint = { r: 1, g: 1, b: 1 }) {
  const width = Math.max(1, viewport?.width || 360);
  const height = Math.max(1, viewport?.height || 800);
  const r = rect && rect.width > 0 && rect.height > 0
    ? rect
    : { left: Math.max(0, width * 0.04), top: Math.min(height * 0.25, 120), width: Math.max(68, width * 0.92), height: 76 };
  const safeRadius = Number.isFinite(radius) && radius >= 0 ? radius : 20;
  const ch = (base, k) => Math.round(Math.min(255, Math.max(0, base * (tint?.[k] ?? 1))));
  const rimRgb = `${ch(230, 'r')}, ${ch(146, 'g')}, ${ch(196, 'b')}`;
  const glowRgb = `${ch(244, 'r')}, ${ch(182, 'g')}, ${ch(224, 'b')}`;
  return boxCurve.map((rawP) => {
    const p = Math.max(0, rawP);
    const sx = Math.max(0.05, r.width / width + (1 - r.width / width) * p);
    const sy = Math.max(0.05, r.height / height + (1 - r.height / height) * p);
    const pop = topBarPopProgress(p);
    const rim = Math.min(1, p * 2) * (1 - pop);
    const corner = safeRadius * (1 - pop);
    // Keep horizontal scale grounded to avoid side-edge flicker; resolve RGB once instead of calc(var(--mc-*)) per frame.
    const tx = r.left * (1 - Math.min(1, p));
    const ty = r.top * (1 - Math.min(1, p));
    return {
      transform: `translate3d(${tx.toFixed(2)}px,${ty.toFixed(2)}px,0) scale(${sx.toFixed(4)},${sy.toFixed(4)})`,
      borderRadius: `${(corner / sx).toFixed(2)}px / ${(corner / sy).toFixed(2)}px`,
      boxShadow: `inset 0 0 0 ${(1 + pop).toFixed(2)}px rgba(${rimRgb}, ${(rim * 0.44).toFixed(3)}), inset 0 0 ${(6 + pop * 8).toFixed(2)}px rgba(${glowRgb}, ${(rim * 0.22).toFixed(3)})`,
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

function expandChatBox(update, rect, source, token) {
  const width = window.innerWidth, height = window.innerHeight;
  const radius = source?.radius ?? (source && typeof getComputedStyle === 'function' ? parseFloat(getComputedStyle(source).borderTopLeftRadius) || 20 : 20);
  const tint = readEyeCareTint();
  try {
    flushSync(update);
  } catch {
    update();
  }
  const page = document.querySelector('.mc-chat');
  if (!page || typeof page.animate !== 'function') return;
  const old = {
    transform: page.style.transform,
    transformOrigin: page.style.transformOrigin,
    overflow: page.style.overflow,
    borderRadius: page.style.borderRadius,
    boxShadow: page.style.boxShadow,
    willChange: page.style.willChange,
  };
  const frames = computeExpandFrames(rect, { width, height }, radius, tint);
  page.style.transformOrigin = '0 0';
  page.style.overflow = 'hidden';
  page.style.willChange = 'transform, border-radius';
  page.style.transform = frames[0].transform;
  page.style.borderRadius = frames[0].borderRadius;
  page.style.boxShadow = frames[0].boxShadow;
  const duration = (boxCurve.length - 1) * 1000 / 60;
  const reveal = Math.max(0, boxCurve.findIndex(p => p >= TOP_BAR_POP_END)) * 1000 / 60;
  let cleaned = false;
  let fallbackTimer = 0;
  let animation = null;
  let content = [];
  const clean = () => {
    if (cleaned) return;
    cleaned = true;
    clearTimeout(fallbackTimer);
    Object.assign(page.style, old);
    page.querySelector('.mc-scroll')?.dispatchEvent(new Event('scroll'));
    if (current?.token === token) current = null;
  };
  try {
    animation = page.animate(frames, { duration, easing: 'linear' });
    const children = [...page.querySelectorAll(':scope > .mc-scroll, .mc-composer-shell')];
    content = children.map(el => el.animate([{ opacity: 0 }, { opacity: 1 }], { delay: reveal, duration: Math.max(1, duration - reveal), fill: 'backwards', easing: 'ease-out' }));
  } catch {
    clean();
    return;
  }
  fallbackTimer = setTimeout(clean, Math.ceil(duration) + 180);
  current = {
    token,
    cancel: () => {
      animation?.cancel();
      content.forEach(a => a.cancel());
      clean();
    },
  };
  animation.finished.catch(() => {}).finally(clean);
}

// The same bubble, pop ring and release springs used by the chat's top bar.
// The original button is the handle; no icon/image is cloned.
export function transitionTo(update, selector, source) {
  const token = ++revision;
  current?.cancel();
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) { update(); return; }
  const rect = source?.getBoundingClientRect?.();
  if (selector === '.mc-chat') { expandChatBox(update, rect, source, token); return; }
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
