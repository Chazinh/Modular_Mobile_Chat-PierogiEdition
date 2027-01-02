import { api, config } from './api.js';

const LS_LAST_GLOBAL_SETTINGS = 'mc.lastGlobalSettings';

let pending = {};
let saving = null;
let lastKnown = null; // { origin, settings }
const listeners = new Set();

function currentHostOrigin() {
  return `${config.kind || 'unknown'}:${config.server || config.connection?.local || config.connection?.remote || ''}`;
}

export function hasValidGlobalSettings(settings) {
  return Boolean(
    settings
    && typeof settings === 'object'
    && Number.isFinite(Number(settings.dialoguePct))
    && Number.isFinite(Number(settings.botChars)),
  );
}

function readStoredGlobalSettings(origin) {
  if (typeof localStorage === 'undefined') return null;
  try {
    const raw = localStorage.getItem(LS_LAST_GLOBAL_SETTINGS);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (parsed?.origin === origin && hasValidGlobalSettings(parsed.settings)) {
      return parsed.settings;
    }
  } catch {
    /* ignore storage errors */
  }
  return null;
}

function writeStoredGlobalSettings(origin, settings) {
  if (typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(LS_LAST_GLOBAL_SETTINGS, JSON.stringify({ origin, settings }));
  } catch {
    /* ignore storage errors */
  }
}

export function recordGlobalSettings(settings, origin = currentHostOrigin()) {
  if (!hasValidGlobalSettings(settings)) return null;
  const snapshot = { ...settings };
  lastKnown = { origin, settings: snapshot };
  writeStoredGlobalSettings(origin, snapshot);
  for (const fn of listeners) {
    try { fn(snapshot); } catch { /* ignore listener errors */ }
  }
  return snapshot;
}

export function peekDisplayGlobalSettings(origin = currentHostOrigin()) {
  const fresh = api.peekGlobalSettings();
  if (hasValidGlobalSettings(fresh)) {
    if (!lastKnown || lastKnown.origin !== origin || lastKnown.settings !== fresh) {
      lastKnown = { origin, settings: fresh };
      writeStoredGlobalSettings(origin, fresh);
    }
    return fresh;
  }
  if (lastKnown?.origin === origin && hasValidGlobalSettings(lastKnown.settings)) {
    return lastKnown.settings;
  }
  const stored = readStoredGlobalSettings(origin);
  if (stored) {
    lastKnown = { origin, settings: stored };
    return stored;
  }
  return null;
}

export function subscribeGlobalSettings(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

// Loads global settings for sidebar summaries and automatically recovers from transient
// cancellations (e.g. a concurrent StyleForm unmount flush or host reconnection).
export async function loadGlobalSettingsSummary({ retries = 2, retryDelayMs = 180 } = {}) {
  for (let attempt = 0; attempt <= retries; attempt++) {
    try {
      const r = await api.globalSettingsCached();
      if (hasValidGlobalSettings(r?.settings)) {
        return recordGlobalSettings(r.settings);
      }
      return peekDisplayGlobalSettings();
    } catch (err) {
      const transient = err?.code === 'STALE_CONNECTION' || err?.name === 'AbortError';
      if (!transient || attempt >= retries) {
        return peekDisplayGlobalSettings();
      }
      await new Promise((resolve) => setTimeout(resolve, retryDelayMs));
    }
  }
  return peekDisplayGlobalSettings();
}

export function resetDisplayGlobalSettingsForTests() {
  lastKnown = null;
}

export function queueStyleSettings(patch) {
  pending = { ...pending, ...patch };
}

// A shared queue prevents out-of-order PUTs and lets the save finish
// when the form unmounts. Sending a message waits on the same queue.
export async function flushStyleSettings() {
  if (saving) {
    await saving;
    return flushStyleSettings();
  }
  if (!Object.keys(pending).length) return null;
  const body = pending;
  pending = {};
  saving = api.saveGlobalSettings(body);
  let result;
  try {
    result = await saving;
    if (hasValidGlobalSettings(result?.settings)) {
      recordGlobalSettings(result.settings);
    }
  } catch (error) {
    pending = { ...body, ...pending };
    throw error;
  } finally {
    saving = null;
  }
  return (await flushStyleSettings()) || result;
}
