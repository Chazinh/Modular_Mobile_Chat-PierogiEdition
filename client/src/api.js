// Browser requests keep their same origin. Native requests capture a PC or embedded target and its credential.
import { kv } from './kv.js';
import { privateGet, privateSet, initializePrivacy, privacyNeedsPairing, clearPrivateConflicts } from './private-storage.js';
import { DEFAULT_PRESETS, narrativePresetVisible, narrativeRouteVisible } from './default-presets.js';
import { createCacheWriter } from './storage-writes.js';
import { createLatestRequest } from './connection-lifetime.js';
import { canDeleteHostEntry } from './hosting-pairing.js';
import { currentServer, configuredConnection, configureConnection, setConfiguredServer, hasConfiguredServer,
  acquireTarget, selectedKind, hasEmbeddedServer, invalidateConnection, confirmPcAlive, connectionFailed,
  switchToLocal, switchToPc, probePc, connectionSnapshot, resolveTarget } from './server-connection.js';

const LS_TOKEN = 'mc.token';

export const isNative = () => !!(typeof window !== 'undefined' && window.Capacitor?.isNativePlatform?.());

export const config = {
  get server() {
    return currentServer();
  },
  set server(v) {
    setConfiguredServer(v);
  },
  get connection() { return configuredConnection(); },
  configureConnection,
  get token() {
    return privateGet(LS_TOKEN) || '';
  },
  set token(v) {
    this.setToken(v);
  },
  setToken(v) {
    const persisted = privateSet(LS_TOKEN, v || null);
    invalidateConnection();
    return persisted;
  },
  get kind() { return selectedKind(); },
  get embeddedReady() { return hasEmbeddedServer(); },
  get needsServer() {
    return isNative() && !hasConfiguredServer();
  },
};

export function uuid() {
  const secure = globalThis.crypto;
  if (secure?.randomUUID) return secure.randomUUID();
  if (!secure?.getRandomValues) throw new Error('Gerador aleatório seguro indisponível.');
  const bytes = secure.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, value => value.toString(16).padStart(2, '0'));
  return `${hex.slice(0, 4).join('')}-${hex.slice(4, 6).join('')}-${hex.slice(6, 8).join('')}-${hex.slice(8, 10).join('')}-${hex.slice(10).join('')}`;
}

const headers = (target, json = true) => {
  const h = {};
  if (json) h['Content-Type'] = 'application/json';
  if (target.token) h.Authorization = `Bearer ${target.token}`;
  return h;
};

export class ApiError extends Error {
  constructor(message, status, data) {
    super(message);
    this.status = status;
    this.data = data || {};
    this.code = data?.code;
  }
}

function handleAuth(res, data, target) {
  if (res.status === 401 && data?.code === 'UNPAIRED') window.dispatchEvent(new CustomEvent('mc:unpaired', { detail: { kind: target.kind, server: target.server } }));
}

export const originGuard = target => ({ originServer: target.server, originKind: target.kind });
const originTarget = pending => pending?.originKind ? { server: pending.originServer, kind: pending.originKind } : undefined;

// A persisted receipt is stale when the origin that produced it can no longer be
// reached or the server no longer knows the generation it points to. It must never be
// reported as a network outage, nor keep the composer blocked forever.
export const staleReceiptError = error => error?.status === 404
  || ['ORIGIN_CHANGED', 'UNKNOWN_ORIGIN', 'OPERATION_MISMATCH', 'OPERATION_NOT_FOUND'].includes(error?.code);

const DEFAULT_RETRY_DELAYS_MS = [350, 1000];
const NON_RETRYABLE_CODES = new Set(['STALE_CONNECTION', 'ORIGIN_CHANGED', 'PC_UNPAIRED', 'UNPAIRED']);

function waitRetry(ms, signal) {
  if (!ms || ms <= 0) {
    return signal?.aborted
      ? Promise.reject(signal.reason || new DOMException('Aborted', 'AbortError'))
      : Promise.resolve();
  }
  return new Promise((resolve, reject) => {
    const onAbort = () => {
      clearTimeout(timer);
      reject(signal.reason || new DOMException('Aborted', 'AbortError'));
    };
    if (signal?.aborted) { onAbort(); return; }
    const timer = setTimeout(() => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

export function createApiTransport({ acquire = acquireTarget, fetch: send = (...args) => fetch(...args), failed = connectionFailed, auth = handleAuth,
  alive = confirmPcAlive, retryDelay = (ms, signal) => waitRetry(ms, signal) } = {}) {
  const networkError = target => new ApiError(target?.kind === 'local' ? 'Sem conexão com o host Android.' : 'Sem conexão com o PC.', 0, { offline: true });
  async function request(method, path, body, options = {}) {
    const maxRetries = method === 'GET' && !options.origin && options.pc === undefined && !options.embedded
      ? DEFAULT_RETRY_DELAYS_MS.length : 0;
    for (let attempt = 0; ; attempt++) {
      const timeout = AbortSignal.timeout(options.timeoutMs || 25000);
      const signal = options.signal ? AbortSignal.any([options.signal, timeout]) : timeout;
      let target, dispatched = false, waitMs = null;
      try {
        target = await acquire({ ...options, signal, write: method !== 'GET' });
        if (options.localOnly && selectedKind() !== 'local') throw new ApiError('A ativação exige o host Android selecionado.', 409, { code: 'HOST_CHANGED' });
        dispatched = true;
        const res = await send(`${target.server}${path}`, { method, headers: headers(options.unauthenticated ? { token: '' } : target, body !== undefined),
          body: body === undefined ? undefined : JSON.stringify(body), signal, redirect: 'error',
          credentials: target.server ? 'omit' : 'same-origin' });
        const data = await res.json();
        if (!res.ok) { auth(res, data, target); throw new ApiError(data.error || `HTTP ${res.status}`, res.status, data); }
        if (target?.kind === 'pc') alive?.();
        options.onTarget?.(target, data);
        return data;
      } catch (error) {
        if (options.signal?.aborted) throw options.signal.reason || error;
        if (error instanceof ApiError) throw error;
        if (NON_RETRYABLE_CODES.has(error?.code) || (typeof error?.code === 'string' && error.name !== 'TimeoutError' && error.name !== 'AbortError')) throw error;
        const canRetry = dispatched && attempt < maxRetries;
        if (attempt > 0 || !canRetry) failed(target);
        // Only reads may retry / move to a newly synchronized endpoint. An ambiguous write is never replayed.
        if (canRetry) {
          waitMs = DEFAULT_RETRY_DELAYS_MS[attempt];
        } else {
          throw networkError(target);
        }
      } finally { target?.release(); }
      await retryDelay(waitMs, options.signal);
      options.signal?.throwIfAborted();
    }
  }
  async function stream(method, path, body, onEvent, signal, options = {}) {
    let target;
    const handshake = new AbortController();
    const timer = setTimeout(() => handshake.abort(), 25000);
    try {
      const combined = signal ? AbortSignal.any([signal, handshake.signal]) : handshake.signal;
      target = await acquire({ ...options, signal: combined, write: method !== 'GET', generation: !!options.generation });
      await options.beforeSend?.(target);
      combined.throwIfAborted();
      const res = await send(`${target.server}${path}`, { method, headers: headers(target, body !== undefined),
        body: body === undefined ? undefined : JSON.stringify(body), signal: combined, redirect: 'error',
        credentials: target.server ? 'omit' : 'same-origin' });
      clearTimeout(timer);
      if (!res.ok || !res.body) {
        const data = await res.json().catch(() => ({}));
        auth(res, data, target);
        throw new ApiError(data.error || `HTTP ${res.status}`, res.status, data);
      }
      await readSSE(res, event => onEvent(event, target), !!options.generation);
    } catch (error) {
      if (!signal?.aborted && target && !(error instanceof ApiError) && !error.code && !options.passive) failed(target);
      if (signal?.aborted || error instanceof ApiError || error.code) throw error;
      throw networkError(target);
    } finally {
      clearTimeout(timer);
      target?.release(); // Includes the response body and the complete SSE lifetime.
    }
  }
  async function blob(path, options = {}) {
    const timeout = AbortSignal.timeout(options.timeoutMs || 45000);
    const signal = options.signal ? AbortSignal.any([options.signal, timeout]) : timeout;
    let target;
    try {
      target = await acquire({ ...options, signal, write: false });
      const res = await send(`${target.server}${path}`, {
        method: 'GET',
        headers: headers(target, false),
        signal,
        redirect: 'error',
        credentials: target.server ? 'omit' : 'same-origin',
      });
      if (!res.ok) {
        const data = await res.json().catch(() => ({}));
        auth(res, data, target);
        throw new ApiError(data.error || `HTTP ${res.status}`, res.status, data);
      }
      if (target?.kind === 'pc') alive?.();
      const data = await res.blob();
      return { blob: data, mime: res.headers.get('content-type') || data.type || 'image/jpeg' };
    } catch (error) {
      if (options.signal?.aborted) throw options.signal.reason || error;
      if (error instanceof ApiError) throw error;
      failed(target);
      throw networkError(target);
    } finally {
      target?.release();
    }
  }
  return { request, stream, blob };
}
const transport = createApiTransport();
const request = transport.request;
const embeddedOptions = (options = {}) => ({ signal: options.signal, embedded: true });
const generationWrites = new Set();

// Reads an SSE stream (through fetch, so the Authorization header can be sent).
export async function readSSE(res, onEvent, requireDone = false) {
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  let terminal = false;
  try {
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    let match;
    // The separator may be 2-4 chars ("\n\n", "\r\n\n", "\n\r\n", "\r\n\r\n"); skip exactly what matched.
    while ((match = /\r?\n\r?\n/.exec(buffer))) {
      const raw = buffer.slice(0, match.index);
      buffer = buffer.slice(match.index + match[0].length);
      const data = raw.split(/\r?\n/).filter(l => l.startsWith('data:')).map(l => l.slice(5).trim()).join('\n');
      if (!data) continue;
      let event;
      try {
        event = JSON.parse(data);
      } catch {
        continue;
      }
      terminal ||= !!event.done;
      onEvent(event);
    }
  }
  if (requireDone && !terminal) throw new ApiError('Fluxo interrompido; aguarde a recuperação no servidor de origem.', 0, { interrupted: true });
  } finally {
    await reader.cancel().catch(() => {});
    reader.releaseLock();
  }
}

// Cache writes stay off the critical path: the latest version of each key waits for the browser to be idle
// (or the page to be hidden) and only then is encrypted and written. The PC remains the source of truth.
const cache = createCacheWriter(kv);
const flushCache = cache.flush, queueCache = cache.queue, cacheGet = cache.get;
if (typeof document !== 'undefined') {
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') flushCache(); });
  window.addEventListener('pagehide', flushCache);
}

const GLOBAL_SETTINGS_TTL = 60000;
let globalSettingsCache = null; // { at, value, origin }
const settingsReads = createLatestRequest(connectionSnapshot);
function invalidateSettings() { globalSettingsCache = null; settingsReads.cancel(); }
const CACHE_LIST = 'chats';
const CACHE_CHAT = (id) => `chat.${id}`;
const PUBLIC_PRESETS = new Set(['gemini-helium', 'gemini-neon', 'gemini-hydrogen', 'gemma-4', 'mobile-local', 'mobile-api']);
export const publicPresets = data => data ? {
  ...data,
  presets: (data.presets || [])
    .filter(narrativePresetVisible)
    .filter(p => p.selectable !== false && (p.selectable === true || PUBLIC_PRESETS.has(p.id)))
    .filter(p => config.kind !== 'pc' || (p.id !== 'mobile-local' && p.id !== 'mobile-api'))
    .map(p => {
      const out = { ...p };
      if (Array.isArray(p.routes)) out.routes = p.routes.filter(r => narrativeRouteVisible(r.id || r.route));
      if (Array.isArray(p.preferredRoutes)) out.preferredRoutes = p.preferredRoutes.filter(narrativeRouteVisible);
      return out;
    }),
} : null;

export function normalizeChatPreset(chat) {
  if (!chat) return chat;
  if ((!chat.presetId || chat.presetId === 'generic') && chat.routeId) {
    const r = String(chat.routeId).toLowerCase();
    if ((r.includes('gemma-4') || r.includes('gemma4')) && !r.includes('embedding')) {
      return { ...chat, presetId: 'gemma-4' };
    }
    if (/^antigravity:gemini-?(?:4-)?helium|gemini-?(?:4-)?helium(?:[^0-9]|$)|(?:^|[/:])helium(?:-|$)/.test(r)) {
      return { ...chat, presetId: 'gemini-helium' };
    }
    if (/^antigravity:gemini-?(?:4-)?neon|gemini-?(?:4-)?neon(?:[^0-9]|$)|(?:^|[/:])neon(?:-|$)/.test(r) && !r.includes('orchestrator')) {
      return { ...chat, presetId: 'gemini-neon' };
    }
    if (/^antigravity:gemini-?(?:4-)?hydrogen(?:[^0-9]|$)/.test(r)) {
      return { ...chat, presetId: 'gemini-hydrogen' };
    }
  }
  return chat;
}

export function mergeWithDefaults(data, { injectMissing = true } = {}) {
  if (data?.presets) data = { ...data, presets: data.presets.filter(narrativePresetVisible).map(p => ({
    ...p,
    ...(Array.isArray(p.routes) ? { routes: p.routes.filter(r => narrativeRouteVisible(r.id || r.route)) } : {}),
    ...(Array.isArray(p.preferredRoutes) ? { preferredRoutes: p.preferredRoutes.filter(narrativeRouteVisible) } : {}),
  })) };
  const defaults = publicPresets(DEFAULT_PRESETS);
  if (!data?.presets?.length) return defaults;
  const hasStandardPresets = data.presets.some(p => p.id === 'gemini-helium' || p.id === 'gemini-neon' || p.id === 'gemini-hydrogen' || p.id === 'gemma-4');
  if (!hasStandardPresets) return data;

  const map = new Map(data.presets.map((p) => [p.id, p]));
  for (const dp of (defaults?.presets || [])) {
    const existing = map.get(dp.id);
    if (!existing) {
      if (injectMissing) data.presets.push({ ...dp });
    } else {
      if (dp.groupRoute && !existing.groupRoute) existing.groupRoute = dp.groupRoute;
      if (injectMissing && dp.thinkingCanDisable && existing.thinkingCanDisable === undefined) existing.thinkingCanDisable = true;
      if (Array.isArray(dp.efforts) && (!Array.isArray(existing.efforts) || (injectMissing && existing.efforts.length < dp.efforts.length))) {
        existing.efforts = [...dp.efforts];
      }
      if (dp.defaultEffort !== undefined && existing.defaultEffort === undefined) {
        existing.defaultEffort = dp.defaultEffort;
      }
      if (dp.label && (existing.label === 'GLM 5.2' || !existing.label)) existing.label = dp.label;
      if (Array.isArray(dp.routes)) {
        if (!Array.isArray(existing.routes)) {
          existing.routes = dp.routes.map((r) => ({ ...r }));
        } else {
          const routeIds = new Set(existing.routes.map((r) => r.id));
          for (const dr of dp.routes) {
            if (!routeIds.has(dr.id)) existing.routes.push({ ...dr });
          }
        }
        if (existing.groupRoute) {
          const grpIndex = existing.routes.findIndex((r) => r.id === existing.groupRoute);
          if (grpIndex > 0) {
            const [grp] = existing.routes.splice(grpIndex, 1);
            existing.routes.unshift(grp);
          }
        }
        if (existing.available === false && existing.routes.length > 0 && dp.available !== false) {
          existing.available = true;
        }
      }
      if (Array.isArray(dp.preferredRoutes) && Array.isArray(existing.preferredRoutes)) {
        const prefSet = new Set(existing.preferredRoutes);
        for (const pr of dp.preferredRoutes) {
          if (!prefSet.has(pr)) existing.preferredRoutes.push(pr);
        }
      }
    }
  }
  // Ensure 'generic' ("Outro modelo") is always at the very end of presets
  const genericIndex = data.presets.findIndex(p => p.id === 'generic');
  if (genericIndex !== -1 && genericIndex !== data.presets.length - 1) {
    const [genericPreset] = data.presets.splice(genericIndex, 1);
    data.presets.push(genericPreset);
  }
  return data;
}

export const api = {
  // ----- cache local (IndexedDB) -----
  cachedChats: async () => {
    const list = await cacheGet(CACHE_LIST, []);
    return (list || []).map(normalizeChatPreset);
  },
  cachedChat: async (id) => {
    const c = await cacheGet(CACHE_CHAT(id), null);
    return normalizeChatPreset(c);
  },
  saveChatCache: (chat) => queueCache(CACHE_CHAT(chat.id), chat),
  flushCache,
  cachedPresets: async () => {
    const raw = await kv.get('presets', null);
    const cached = mergeWithDefaults(publicPresets(raw));
    await kv.set('presets', cached).catch(() => {});
    return cached;
  },

  // ----- per-conversation drafts -----
  getDraft: (id) => privateGet(`mc.draft.${id}`) || '',
  setDraft: (id, text) => privateSet(`mc.draft.${id}`, text || null),
  getPending: (id) => { try { return JSON.parse(privateGet(`mc.pending.${id}`) || 'null'); } catch { return null; } },
  setPending: async (id, operation) => {
    try { await privateSet(`mc.pending.${id}`, operation ? JSON.stringify(operation) : null); }
    catch (error) { throw new ApiError('Não foi possível proteger a pendência do envio.', 0, { code: 'PRIVATE_CACHE_FAILED', cause: error.message }); }
  },

  // ----- pareamento / status -----
  health: (options) => request('GET', '/api/health', undefined, { ...options, unauthenticated: true }),
  pairInfo: (pc) => request('GET', '/api/pair/info', undefined, { pc: pc ?? (config.connection.local || config.connection.remote || ''), unauthenticated: true }),
  async pair(code, deviceName, pc = config.connection.local || config.connection.remote || '') {
    const r = await request('POST', '/api/pair', { code, deviceName }, { pc, unauthenticated: true });
    const needsPairing = privacyNeedsPairing();
    // The server has already spent the code: keep the token before opening the cache protection. Before, a
    // timeout fetching the cache key threw first and the token was dropped (a new code was needed).
    // While waiting for pairing, privateSet stages the value in memory and throws by design; initializePrivacy
    // then persists the staged state.
    if(needsPairing) {
      await privateSet(LS_TOKEN,r.token).catch(() => {});
      await initializePrivacy(pc,r.token);
    } else await privateSet(LS_TOKEN,r.token);
    if(needsPairing) await kv.migratePrivacy();
    await clearPrivateConflicts().catch(() => {});
    invalidateConnection();
    return r;
  },
  startPairing: () => request('POST', '/api/pair/start', undefined, { pc: config.connection.local || config.connection.remote || '' }),
  status: () => request('GET', '/api/status'),
  devices: (options) => request('GET', '/api/devices', undefined, options),
  pruneOldDevices: (options) => request('POST', '/api/devices/prune', {}, options),
  revokeDevice: (id, options) => {
    if (!id || String(id).trim().toLowerCase() === 'local' || (options?.device && !canDeleteHostEntry(options.device))) {
      return Promise.reject(new ApiError('O host Android embutido não pode ser removido.', 403, { code: 'PROTECTED_LOCAL_HOST' }));
    }
    return request('DELETE', `/api/devices/${id}`, undefined, options);
  },
  localStatus: (options) => request('GET', '/api/local/status', undefined, embeddedOptions(options)),
  localProviders: (options) => request('GET', '/api/local/providers', undefined, embeddedOptions(options)),
  localDiscovery: (options) => request('GET', '/api/local/discovery', undefined, embeddedOptions(options)),
  saveLocalProviders: (body, options) => request('PUT', '/api/local/providers', body, embeddedOptions(options)),
  localPolicy: (options) => request('GET', '/api/local/policy', undefined, embeddedOptions(options)),
  saveLocalPolicy: (body, options) => request('PUT', '/api/local/policy', body, embeddedOptions(options)),
  localActivate: (options) => request('POST', '/api/local/activate', undefined, { ...embeddedOptions(options), localOnly: true }),
  downloadLocalModel: (model, options) => request('POST', '/api/local/models/download', { model }, embeddedOptions(options)),
  deleteLocalModel: (model, options) => request('POST', '/api/local/models/delete', { model }, embeddedOptions(options)),
  remoteLlm: (options) => request('GET', '/api/remote-llm', undefined, options),
  saveRemoteLlm: (body, options) => request('PUT', '/api/remote-llm', body, options),
  remoteLlmHealth: (options) => request('GET', '/api/remote-llm/health', undefined, options),

  // ----- conversas -----
  async listChats(archived = false, q = '', options = {}) {
    const { chats } = await request('GET', `/api/chats?archived=${archived ? 1 : 0}&q=${encodeURIComponent(q)}`, undefined, options);
    options.signal?.throwIfAborted();
    if (options.isCurrent && !options.isCurrent()) throw Object.assign(Error('A lista pertence a uma conexão anterior.'), { code: 'STALE_CONNECTION' });
    if (!archived && !q) queueCache(CACHE_LIST, chats);
    return chats;
  },
  async getChat(id, options) {
    const chat = await request('GET', `/api/chats/${id}`, undefined, { ...options, onTarget: (target, data) => {
      if (data.generation) Object.assign(data.generation, originGuard(target));
    } });
    chat.history = chat.history.filter(m => m.status !== 'generating');
    queueCache(CACHE_CHAT(id), chat);
    return chat;
  },
  async createChat(data = {}) {
    const chat = await request('POST', '/api/chats', data);
    const result = normalizeChatPreset(chat);
    queueCache(CACHE_CHAT(result.id), result);
    return result;
  },
  async updateChat(id, patch) {
    const updated = await request('PUT', `/api/chats/${id}`, patch);
    const prev = (await cacheGet(CACHE_CHAT(id), {})) || {};
    const result = normalizeChatPreset({ ...prev, ...updated });
    queueCache(CACHE_CHAT(id), result);
    return result;
  },
  // The copy is a brand-new conversation (new id, empty history): callers must open it, never keep the source.
  async duplicateChat(id) {
    const copy = normalizeChatPreset({ ...(await request('POST', `/api/chats/${id}/duplicate`)), history: [] });
    queueCache(CACHE_CHAT(copy.id), copy);
    return copy;
  },
  deleteChat: async (id) => {
    const r = await request('DELETE', `/api/chats/${id}`);
    await cache.remove(CACHE_CHAT(id));
    return r;
  },
  clearHistory: (id) => request('DELETE', `/api/chats/${id}/history`),
  clearAllHistory: () => request('DELETE', '/api/history'),
  trash: () => request('GET', '/api/trash'),
  restoreTrash: (item) => request('POST', '/api/trash/restore', item),
  globalSettings: () => request('GET', '/api/settings/global'),
  // Summary shown by the side menu: the menu is opened over and over, and each open used to hit the PC (TLS, JSON,
  // radio) just to print "75% falas · 2.000 car.". Kept for a minute and dropped by any save of the settings.
  peekGlobalSettings: () => {
    if (globalSettingsCache?.origin !== connectionSnapshot()) globalSettingsCache = null;
    return globalSettingsCache && Date.now() - globalSettingsCache.at < GLOBAL_SETTINGS_TTL ? globalSettingsCache.value : null;
  },
  globalSettingsCached: async () => {
    const hit = api.peekGlobalSettings();
    if (hit) return { settings: hit };
    // Initial endpoint selection can itself change kind/address without changing the epoch.
    // Capture the cache origin after that shared selection, before starting the settings GET.
    await resolveTarget(AbortSignal.timeout(15000));
    const selectedHit = api.peekGlobalSettings();
    if (selectedHit) return { settings: selectedHit };
    return settingsReads.run('global', async (signal, isCurrent) => {
      const origin = connectionSnapshot();
      const r = await request('GET', '/api/settings/global', undefined, { signal });
      if (!isCurrent()) throw new ApiError('As configurações pertencem a uma conexão anterior.', 0, { code: 'STALE_CONNECTION' });
      globalSettingsCache = { at: Date.now(), value: r.settings, origin };
      return r;
    });
  },
  saveGlobalSettings: async (patch) => {
    invalidateSettings();
    try { return await request('PUT', '/api/settings/global', patch); }
    finally { invalidateSettings(); }
  },
  purgeTrash: async (item) => {
    const r = await request('POST', '/api/trash/purge', item);
    if (item?.type === 'conversation' && item?.id) {
      await cache.remove(CACHE_CHAT(item.id)).catch(() => {});
    }
    return r;
  },
  purgeAllTrash: () => request('POST', '/api/trash/purge', { all: true }),

  // ----- mensagens -----
  editMessage: (chatId, messageId, content, opId = uuid()) => request('PUT', `/api/chats/${chatId}/messages/${messageId}`, { content, opId }),
  deleteMessage: (chatId, messageId) => request('DELETE', `/api/chats/${chatId}/messages/${messageId}`),
  versions: (chatId, messageId) => request('GET', `/api/chats/${chatId}/messages/${messageId}/versions`),
  selectVersion: (chatId, messageId, versionId) => request('POST', `/api/chats/${chatId}/messages/${messageId}/versions/${versionId}/select`),
  imageGenStatus: () => request('GET', '/api/image-gen/status'),
  generateMessageImage: (chatId, messageId) => request('POST', `/api/chats/${chatId}/messages/${messageId}/image`, {}, { timeoutMs: 150000 }),
  fetchMessageImageBlob: (chatId, imageId, options = {}) => transport.blob(`/api/chats/${chatId}/images/${encodeURIComponent(imageId)}`, options),
  deleteMessageImage: (chatId, imageId) => request('DELETE', `/api/chats/${chatId}/images/${encodeURIComponent(imageId)}`),
  activateBranch: (chatId, interactionId) => request('POST', `/api/chats/${chatId}/branches/activate`, { interactionId }),
  resolveFlag: (chatId, flagId, action) => request('POST', `/api/chats/${chatId}/flags/${flagId}/resolve`, { action }),
  stopGeneration: (chatId, genId = 'active', body = undefined) => {
    const pending = api.getPending(chatId);
    const targetId = encodeURIComponent(genId || 'active');
    return request('POST', `/api/chats/${chatId}/generations/${targetId}/stop`, body, { origin: originTarget(pending) });
  },
  async queryOperation(chatId, pending = api.getPending(chatId)) {
    if (!originTarget(pending)) throw new ApiError('O envio pendente não registra a origem; preserve-o para revisão.', 409, { code: 'UNKNOWN_ORIGIN' });
    const target = originTarget(pending);
    const chat = await request('GET', `/api/chats/${chatId}`, undefined, { origin: target });
    if (pending.generationId) return { id: pending.generationId, mode: pending.mode, partId: pending.partId };
    if (pending.opId) {
      try {
        const op = await request('GET', `/api/chats/${chatId}/operations/${pending.opId}`, undefined, { origin: target });
        if (op?.generationId) return { id: op.generationId, mode: op.mode || pending.mode, partId: op.partId, status: op.status };
        if (op?.status === 'completed') return { id: null, status: 'completed', completed: true };
      } catch (err) {
        if (err.code === 'ORIGIN_CHANGED') throw err;
        if (err.status === 404 && (err.data?.code === 'OPERATION_NOT_FOUND' || err.code === 'OPERATION_NOT_FOUND')) {
          throw Object.assign(err, { code: 'OPERATION_NOT_FOUND' });
        }
      }
    }
    if (chat.generation) {
      if (!pending.opId || !chat.generation.opId || chat.generation.opId === pending.opId) {
        return chat.generation;
      }
    }
    throw new ApiError('O recebimento do envio ficou incerto. Os dados foram preservados; consulte o servidor de origem antes de enviar novamente.', 409, { code: 'AMBIGUOUS_WRITE' });
  },

  // ----- cast and memory -----
  cast: (id) => request('GET', `/api/chats/${id}/cast`),
  addCast: (id, c) => request('POST', `/api/chats/${id}/cast`, c),
  updateCast: (id, cid, patch) => request('PUT', `/api/chats/${id}/cast/${cid}`, patch),
  deleteCast: (id, cid) => request('DELETE', `/api/chats/${id}/cast/${cid}`),
  mergeCast: (id, cid, intoId) => request('POST', `/api/chats/${id}/cast/${cid}/merge`, { intoId }),
  reanalyzeCast: (id) => request('POST', `/api/chats/${id}/cast/reanalyze`),

  // ----- persona profiles -----
  personas: () => request('GET', '/api/personas'),
  createPersona: (p) => request('POST', '/api/personas', p),
  updatePersona: (id, p) => request('PUT', `/api/personas/${id}`, p),
  deletePersona: (id) => request('DELETE', `/api/personas/${id}`),
  memory: (id) => request('GET', `/api/chats/${id}/memory`),
  addMemory: (id, m) => request('POST', `/api/chats/${id}/memory`, m),
  updateMemory: (id, mid, patch) => request('PUT', `/api/chats/${id}/memory/${mid}`, patch),
  deleteMemory: (id, mid) => request('DELETE', `/api/chats/${id}/memory/${mid}`),
  retryJobs: (id) => request('POST', `/api/chats/${id}/jobs/retry`),
  source: (id, iid) => request('GET', `/api/chats/${id}/interactions/${iid}/source`),

  // ----- modelos / presets -----
  async presets(options = {}) {
    const raw = await request('GET', '/api/presets', undefined, options);
    const data = mergeWithDefaults(publicPresets(raw), { injectMissing: false });
    options.signal?.throwIfAborted();
    if (options.isCurrent && !options.isCurrent()) throw Object.assign(Error('Catálogo de uma conexão anterior.'), { code: 'STALE_CONNECTION' });
    await kv.set('presets', data).catch(() => {});
    return data;
  },

  // ----- busca / backup -----
  search: (q, chat) => request('GET', `/api/search?q=${encodeURIComponent(q)}${chat ? `&chat=${chat}` : ''}`),
  backup: () => request('POST', '/api/backup'),
  async exportAll(chatId) {
    return request('GET', chatId ? `/api/chats/${chatId}/export` : '/api/export');
  },
  importData: (data) => request('POST', '/api/import', data),

  // ----- streaming send -----
  // onEvent receives: { ack } | { delta } | { done, status, message, error, usage } | { error }
  async sendMessage(id, payload, onEvent, signal) {
    if (config.kind === 'pc' && (payload?.routeId === 'mobile-local' || payload?.routeId?.startsWith('mobile-api:'))) {
      throw new ApiError('Modelos locais do Android não podem ser executados enquanto conectado ao servidor do PC.', 400);
    }
    const existing = api.getPending(id);
    if (existing || generationWrites.has(id)) throw new ApiError('Este chat aguarda confirmação de um envio no servidor de origem.', 409, { code: 'AMBIGUOUS_WRITE' });
    generationWrites.add(id);
    let persisted = Promise.resolve();
    const outgoing = { ...payload, opId: payload.opId || uuid() };
    for (const key of ['originServer', 'originKind', 'generationId', 'partId']) delete outgoing[key];
    try {
      await transport.stream('POST', `/api/chats/${id}/message`, outgoing, (event, target) => {
        if (event.ack) persisted = api.setPending(id, { ...api.getPending(id), ...originGuard(target), generationId: event.ack.generationId,
          mode: event.ack.mode, partId: event.ack.partId }).catch(error => { throw new ApiError('Não foi possível proteger a confirmação do envio.', 0, { code: 'PRIVATE_CACHE_FAILED', cause: error.message }); });
        persisted.catch(() => {});
        onEvent(event);
      }, signal, { generation: true, beforeSend: target => api.setPending(id, { ...outgoing, ...originGuard(target) }) });
    } finally { try { await persisted; } finally { generationWrites.delete(id); } }
  },
  async attachGeneration(chatId, genId, from, onEvent, signal) {
    const pending = api.getPending(chatId);
    let persisted = Promise.resolve();
    try { await transport.stream('GET', `/api/chats/${chatId}/generations/${genId}/stream?from=${from}`, undefined, (event, target) => {
      if (event.ack && pending?.opId && pending.opId !== event.ack.opId) throw new ApiError('A geração encontrada pertence a outro envio; a pendência foi preservada.', 409, { code: 'OPERATION_MISMATCH' });
      if (event.ack) persisted = api.setPending(chatId, { ...api.getPending(chatId), ...originGuard(target), opId: event.ack.opId,
        generationId: event.ack.generationId, mode: event.ack.mode, partId: event.ack.partId });
      persisted.catch(() => {}); // Observed below, after the stream, just like sendMessage.
      onEvent(event);
    }, signal, { generation: true, origin: originTarget(pending), beforeSend: target => api.setPending(chatId, {
      ...pending, ...originGuard(target), generationId: genId,
    }) }); } finally { await persisted; }
  },

  // ----- cross-device sync events -----
  async subscribeEvents(onEvent, signal) {
    for (;;) {
      if (signal?.aborted) return;
      try {
        await transport.stream('GET', '/api/events', undefined, onEvent, signal, { passive: true });
      } catch (e) {
        if (e.name === 'AbortError') return;
      }
      await new Promise((r) => {
        const timer = setTimeout(done, 3000);
        function done() { clearTimeout(timer); signal?.removeEventListener('abort', done); r(); }
        signal?.addEventListener('abort', done, { once: true });
        if (signal?.aborted) done();
      });
    }
  },

  switchToLocal: (signal, options) => switchToLocal(signal, options),
  switchToPc: (signal, options) => switchToPc(signal, options),
  probePc: signal => probePc(signal),
  resolveSyncConflict: async (strategy = 'prefer-pc') => {
    await clearPrivateConflicts().catch(() => {});
    return switchToPc(undefined, { resolveConflict: true, resolveStrategy: strategy });
  },
};

export { switchToLocal, switchToPc, probePc };
