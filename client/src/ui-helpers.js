import { tr } from './i18n.js';

// navigator.clipboard only exists in a secure context; outside it the legacy method is used.
export async function copyText(text) {
  if (typeof navigator !== 'undefined' && navigator.clipboard && typeof window !== 'undefined' && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      /* falls back */
    }
  }
  if (typeof document === 'undefined') return false;
  const ta = document.createElement('textarea');
  ta.value = text;
  ta.setAttribute('readonly', '');
  ta.style.cssText = 'position:fixed;top:0;left:0;opacity:0;';
  document.body.appendChild(ta);
  ta.select();
  ta.setSelectionRange(0, text.length);
  let ok = false;
  try {
    ok = document.execCommand('copy');
  } catch {
    ok = false;
  }
  document.body.removeChild(ta);
  return ok;
}

export function timeAgo(iso) {
  if (!iso) return '';
  const diff = (Date.now() - new Date(iso).getTime()) / 1000;
  if (diff < 60) return tr('agora');
  const min = Math.floor(diff / 60);
  if (min < 60) return `${min} min`;
  const h = Math.floor(min / 60);
  if (h < 24) return `${h} h`;
  const d = Math.floor(h / 24);
  if (d < 30) return `${d} d`;
  const mo = Math.floor(d / 30);
  if (mo < 12) return tr('{0} {1}', [mo, mo > 1 ? tr('meses') : tr('mês')]);
  return tr('{0} ano(s)', [Math.floor(mo / 12)]);
}

export const fold = (s) => String(s || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().trim();

export function findCast(cast, name) {
  const k = fold(name);
  if (!k || !cast) return null;
  return (
    cast.find((c) => fold(c.name) === k || (c.aliases || []).some((a) => fold(a) === k)) ||
    cast.find((c) => fold(c.name).startsWith(`${k} `) || k.startsWith(`${fold(c.name)} `)) ||
    null
  );
}

// True while the composer still shows exactly the message being confirmed (nothing typed since sending).
// The send confirmation used to wipe the box and the saved draft unconditionally, losing what was typed meanwhile.
export const composerHoldsSent = (current, sent) => String(current ?? '').trim() === String(sent ?? '').trim();

// Areas marked with data-keep-keyboard (the chat history) may be touched and scrolled while typing
// without closing the keyboard.
export const keepsKeyboard = (target) => !!target?.closest?.('[data-keep-keyboard]');

// User messages remain editable/copyable while the model is generating; editing/deleting interrupts
// the active generation first instead of forcing the user to wait for the reply to finish.
export const canOpenMessageMenu = (msg, busy) => !busy || msg?.role === 'user';

export const clampPreferredPairs = (value) => Math.min(50, Math.max(8, Math.round(Number(value) || 15)));

// Desktop browser same-origin ('browser') and Android paired to PC ('pc') both talk directly to the PC server.
export const isPcConnectedKind = (kind) => kind === 'pc' || kind === 'browser';

export const DESKTOP_SIDEBAR_MIN = 264;
export const DESKTOP_SIDEBAR_MAX = 560;
export const DESKTOP_SIDEBAR_DEFAULT = 316;

export function clampSidebarWidth(value, viewportWidth = 1280) {
  const num = Number(value);
  const base = Number.isFinite(num) && num > 0 ? Math.round(num) : DESKTOP_SIDEBAR_DEFAULT;
  const vp = Number(viewportWidth);
  const dynamicMax = Number.isFinite(vp) && vp > 0
    ? Math.min(DESKTOP_SIDEBAR_MAX, Math.max(DESKTOP_SIDEBAR_MIN, Math.floor(vp * 0.52)))
    : DESKTOP_SIDEBAR_MAX;
  return Math.min(dynamicMax, Math.max(DESKTOP_SIDEBAR_MIN, base));
}

export const CHAT_ZOOM_MIN = 0.7;
export const CHAT_ZOOM_MAX = 2.0;
export const CHAT_ZOOM_STEP = 0.1;

export function clampChatZoom(value) {
  const num = Number(value);
  if (!Number.isFinite(num) || num <= 0) return 1;
  const clamped = Math.min(CHAT_ZOOM_MAX, Math.max(CHAT_ZOOM_MIN, num));
  return Math.round(clamped * 100) / 100;
}

export function stepChatZoom(current, action) {
  if (action === 0) return 1;
  const base = clampChatZoom(current);
  return clampChatZoom(base + (action > 0 ? CHAT_ZOOM_STEP : -CHAT_ZOOM_STEP));
}

// Recognizes Ctrl/Cmd + / - / 0 keyboard shortcuts; returns 1 (in), -1 (out), 0 (reset), or null.
export function chatZoomKeyAction(e) {
  if (!e || !(e.ctrlKey || e.metaKey) || e.altKey) return null;
  const key = String(e.key || '');
  const code = String(e.code || '');
  if (key === '+' || key === '=' || code === 'Equal' || code === 'NumpadAdd') return 1;
  if (key === '-' || key === '_' || code === 'Minus' || code === 'NumpadSubtract') return -1;
  if (key === '0' || code === 'Digit0' || code === 'Numpad0') return 0;
  return null;
}

// Picks the previous/next finished version of an assistant message, wrapping around cleanly.
export function pickAdjacentVersion(versions, currentVersionId, delta) {
  const ready = (Array.isArray(versions) ? versions : []).filter((v) => v && v.status !== 'generating');
  if (ready.length < 2) return null;
  let idx = ready.findIndex((v) => (currentVersionId ? v.id === currentVersionId : !!v.selected));
  if (idx < 0) idx = ready.findIndex((v) => v.selected);
  if (idx < 0) idx = ready.length - 1;
  const step = Number(delta) || 0;
  if (!step) return ready[idx];
  const nextIdx = ((idx + step) % ready.length + ready.length) % ready.length;
  return ready[nextIdx] || null;
}

// Coalesces rapid slider drags into a single persisted write (or immediate flush on drawer close/back).
export function createDebouncedSaver(onFlush, delayMs = 400, { setTimer = setTimeout, clearTimer = clearTimeout } = {}) {
  let timer = null;
  let dirty = false;
  let latest;
  return {
    schedule(value) {
      latest = value;
      dirty = true;
      if (timer !== null) clearTimer(timer);
      timer = setTimer(() => {
        timer = null;
        if (!dirty) return;
        dirty = false;
        onFlush(latest);
      }, delayMs);
    },
    flush() {
      if (timer !== null) {
        clearTimer(timer);
        timer = null;
      }
      if (!dirty) return false;
      dirty = false;
      onFlush(latest);
      return true;
    },
    isDirty() {
      return dirty;
    },
  };
}
