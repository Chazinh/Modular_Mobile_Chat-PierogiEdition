// Select an endpoint before opening a request. Health probes never replay writes.
import { privateGet } from './private-storage.js';
import { localHost } from './local-host.js';
import { mobileSync } from './mobile-sync.js';
import { waitForOperation } from './connection-lifetime.js';
import { mergePcHealthMeta } from './hosting-pairing.js';

import { normalizeServer, normalizePcServer } from './server-address.js';
export { normalizeServer, normalizePcServer, isLocalAddress } from './server-address.js';

// A candidate health check is public: it never changes the saved PC or sends its credential.
export async function testPcConnection(value, { httpsOnly = false, signal, fetch: send = globalThis.fetch,
  now = Date.now } = {}) {
  const server = normalizePcServer(value, httpsOnly);
  if (!server) throw Error('Informe o endereço do PC primeiro.');
  const deadline = AbortSignal.timeout(5000);
  const combined = signal ? AbortSignal.any([signal, deadline]) : deadline;
  combined.throwIfAborted();
  const started = now();
  const response = await waitForOperation(send(`${server}/api/health`, {
    method: 'GET', cache: 'no-store', credentials: 'omit', redirect: 'error', signal: combined,
  }), { signal: combined });
  const data = await waitForOperation(response.json(), { signal: combined });
  if (!response.ok || data.ok !== true || data.name !== 'modularchat' || data.encrypted !== true) {
    throw Error('O PC respondeu, mas não é um servidor ModularChat válido.');
  }
  return { ...data, server, latencyMs: Math.max(0, Math.round(now() - started)) };
}

// Dependencies are explicit so network changes and concurrent probes can be verified in isolation.
const PC_HEARTBEAT_MS = 25000;
const PC_SYNC_INTERVAL_MS = 600000;
const PC_IDLE_SYNC_INTERVAL_MS = 1800000;
const PC_ACTIVE_TIMEOUT_MS = 5000;
const PC_MISS_COOLDOWN_MS = 2500;
const PC_MAX_MISSES = 3;

export function createServerConnection({ storage, native, token, fetch: probe, now = Date.now, onChange = () => {},
  onStatus: notifyStatus = () => {}, onHealth = null, embedded = null, sync = null, mode = 'legacy', timers = globalThis }) {
  let health = null;
  const onStatus = detail => { health = detail; notifyStatus(detail); };
  let active = null, validUntil = 0, syncedUntil = 0, idleSyncedUntil = 0, syncDirty = false, syncRetryAt = 0, epoch = 0, pending = null, boundary = null, stopWatching = null;
  let preferredKind = 'auto', pcMisses = 0, lastMissAt = 0, lastProbeAt = 0, lastAliveAt = 0, lastSessionSig = '';
  const leases = new Map();
  const capturedEpochs = new WeakMap();
  const local = () => mode === 'auto' && native() ? embedded?.target() : null;
  function hasGenerationLease() {
    for (const entry of leases.values()) if (entry?.generation) return true;
    return false;
  }
  function pushSessionState() {
    if (!native() || typeof embedded?.syncSessionState !== 'function') return;
    const currentKind = active?.kind === 'pc' ? 'pc' : 'local';
    const currentServer = currentKind === 'pc' ? (active?.server || '') : '';
    const generating = hasGenerationLease();
    const sig = `${currentKind}|${currentServer}|${generating}`;
    if (sig === lastSessionSig) return;
    lastSessionSig = sig;
    void Promise.resolve(embedded.syncSessionState({ kind: currentKind, server: currentServer, generating })).catch(() => {});
  }
  const error = (code, message) => Object.assign(Error(message), { code });
  const captured = target => {
    if (!target) throw error('ORIGIN_UNAVAILABLE', 'O servidor de origem não está disponível.');
    const result = Object.freeze({ server: target.server, kind: target.kind,
      token: target.kind === 'local' ? local()?.token || '' : token() || '' });
    capturedEpochs.set(result, epoch);
    return result;
  };
  const read = key => { try { return storage.getItem(key) || ''; } catch { return ''; } };
  const write = (key, value) => { try { if (value == null) storage.removeItem(key); else storage.setItem(key, value); } catch {} };
  function configured() {
    try {
      const saved = JSON.parse(read('mc.connection'));
      if (saved && typeof saved.local === 'string' && typeof saved.remote === 'string') return { local: saved.local, remote: saved.remote };
    } catch { /* Older clients store just one address. */ }
    return { local: read('mc.server').replace(/\/+$/, ''), remote: '' };
  }
  function invalidate() {
    validUntil = 0; syncedUntil = 0; idleSyncedUntil = 0; syncRetryAt = 0; lastAliveAt = 0; epoch++;
    const previous = pending;
    pending = null;
    previous?.controller.abort(error('STALE_CONNECTION', 'A conexão mudou. Tente novamente.'));
  }
  // Gentle invalidation: forces the next health check without bumping epoch or aborting in-flight writes.
  function softInvalidate() {
    const currentNow = now();
    if (active?.kind === 'pc' && lastProbeAt > 0 && currentNow - lastProbeAt < 1500 && validUntil > 0) {
      validUntil = Math.min(validUntil, lastProbeAt + 1500);
      return;
    }
    validUntil = 0;
  }
  function confirmPcAlive() {
    if (active?.kind !== 'pc') return;
    const currentNow = now();
    pcMisses = 0;
    lastMissAt = 0;
    lastAliveAt = currentNow;
    validUntil = Math.max(validUntil, currentNow + PC_HEARTBEAT_MS);
  }
  function markSyncDirty() {
    syncDirty = true;
  }
  function configure({ local: newLocal = '', remote: newRemote = '' } = {}) {
    const normalize = native() ? normalizePcServer : normalizeServer;
    const next = { local: normalize(newLocal, false), remote: normalize(newRemote, true) };
    const previous = { record: read('mc.connection'), legacy: read('mc.server'), active };
    // Keep both endpoints together: changing computers cannot inherit another computer's domain.
    storage.setItem('mc.connection', JSON.stringify(next));
    try { storage.removeItem('mc.server'); } catch { /* The new record takes precedence. */ }
    if (!leases.size) active = local();
    pcMisses = 0;
    lastMissAt = 0;
    lastProbeAt = 0;
    pushSessionState();
    invalidate();
    return () => {
      if (previous.record) storage.setItem('mc.connection', previous.record); else storage.removeItem('mc.connection');
      if (previous.legacy) storage.setItem('mc.server', previous.legacy); else storage.removeItem('mc.server');
      active = previous.active;
      pushSessionState();
      invalidate();
    };
  }
  const current = () => !native() && mode === 'auto' ? '' : active?.server || local()?.server || configured().local || configured().remote;
  const kind = () => active?.kind || (local() ? 'local' : native() ? mode === 'auto' ? 'starting' : 'pc' : 'browser');
  const snapshot = () => JSON.stringify([epoch, current(), kind()]);
  const hasLocal = () => !!local();
  function hasServer() {
    if (mode === 'auto' && native() && (embedded?.supported?.() || local())) return true;
    if (local()) return true;
    const saved = configured();
    try { return !!(normalizeServer(saved.local, false) || normalizeServer(saved.remote)); } catch { return false; }
  }
  async function available(server, key, signal, timeoutMs) {
    const timeout = new AbortController();
    // Tolerate Android Wi-Fi power-save / brief PC disk fsync spikes on an already-active PC session.
    const deadline = timeoutMs || (local() ? (active?.kind === 'pc' ? PC_ACTIVE_TIMEOUT_MS : 1200) : PC_ACTIVE_TIMEOUT_MS);
    const timer = timers.setTimeout(() => timeout.abort(), deadline);
    try {
      const combined = signal ? AbortSignal.any([signal, timeout.signal]) : timeout.signal;
      combined.throwIfAborted();
      const response = await waitForOperation(probe(`${server}/api/health`, {
        cache: 'no-store', credentials: 'omit', redirect: 'error',
        headers: key ? { Authorization: `Bearer ${key}` } : {},
        signal: combined,
      }), { signal: combined });
      const data = await waitForOperation(response.json(), { signal: combined });
      // Revocation is an authentication event, not a reason to switch computers.
      if (mode === 'legacy' && response.status === 401 && data.code === 'UNPAIRED') return true;
      const valid = response.ok && data.ok === true && data.name === 'modularchat' && data.encrypted === true;
      if (valid && onHealth) {
        try { onHealth(server, data); } catch { /* metadata hook never blocks connection */ }
      }
      return valid;
    } catch (failure) { if (signal?.aborted) throw signal.reason || failure; return false; }
    finally { timers.clearTimeout(timer); }
  }
  const waitFor = (promise, signal) => waitForOperation(promise, { signal });
  async function consume(job, signal) {
    job.consumers++;
    try { return await waitFor(job.promise, signal); }
    finally {
      if (--job.consumers === 0 && !job.settled) job.controller.abort(error('STALE_CONNECTION', 'A seleção foi cancelada.'));
    }
  }
  async function resolveTarget(signal, { fresh = false, requiredKind, resolveConflict = false, resolveStrategy = 'prefer-pc', skipPeriodicSync = false } = {}) {
    signal?.throwIfAborted();
    if (!native()) return captured({ server: current() ? normalizeServer(current(), mode === 'auto') : '', kind: 'browser' });
    if (pending?.epoch === epoch && !pending.controller.signal.aborted) {
      if (!requiredKind || pending.requiredKind === requiredKind) return consume(pending, signal);
      invalidate();
    }
    if (leases.size) {
      if (requiredKind) throw error('ORIGIN_BUSY', 'Aguarde a operação do servidor de origem antes de trocar de host.');
      return captured(active || leases.values().next().value || local());
    }
    if (!fresh && active && now() < validUntil) return captured(active);
    const startedAt = epoch;
    const controller = new AbortController();
    const pcToken = token() || '';
    const wasPc = active ? active.kind === 'pc' : read('mc.active_kind') === 'pc';
    const check = () => {
      if (startedAt !== epoch || controller.signal.aborted) throw error('STALE_CONNECTION', 'A conexão mudou. Tente novamente.');
    };
    const job = { epoch: startedAt, requiredKind, controller, consumers: 0, settled: false };
    // Register the transaction before any await, including native startup.
    pending = job;
    job.promise = (async () => {
      let startupFailure;
      if (mode === 'auto' && embedded?.ensureStarted && !embedded.target()) {
        try {
          await waitForOperation(embedded.ensureStarted(), { signal: controller.signal, timeoutMs: 5000, timers,
            timeoutError: error('LOCAL_HOST_TIMEOUT', 'O host Android está demorando para iniciar. Tente novamente.') });
        } catch (failure) {
          check();
          startupFailure = failure.code ? failure : error('LOCAL_HOST_FAILED', failure.message || 'Falha ao iniciar o host Android.');
        }
      }
      check();
      const host = local(), desired = requiredKind || preferredKind;
      if (mode === 'auto' && requiredKind === 'pc' && !host) throw startupFailure || error('LOCAL_HOST_UNAVAILABLE', 'O host Android precisa estar disponível para sincronizar com o PC.');
      const activate = async () => {
        check();
        try { await embedded.activate(controller.signal); }
        catch (failure) { check(); throw failure.code ? failure : error('LOCAL_ACTIVATE_FAILED', failure.message || 'Falha ao ativar o host Android.'); }
        check();
      };
      let lan = '', remote = '', selected = null, syncResult, pcReachable = false;
      if (desired !== 'local') {
        const saved = configured();
        try { lan = normalizePcServer(saved.local, false); remote = normalizePcServer(saved.remote, true); }
        catch (failure) { if (!host || requiredKind === 'pc') throw failure; onStatus({ code: 'INVALID_PC_CONFIG', message: failure.message, kind: 'local' }); }
        if (lan || remote) lastProbeAt = now();
        if (lan && await available(lan, pcToken, controller.signal)) selected = { server: lan, kind: 'pc' };
        else if (remote && remote !== lan && await available(remote, pcToken, controller.signal)) selected = { server: remote, kind: 'pc' };
        check();
        if (lan || remote) lastProbeAt = now();
        pcReachable = !!selected;
        if (pcReachable) { pcMisses = 0; lastMissAt = 0; }
      }
      if (desired === 'local' && !host) throw startupFailure || error('LOCAL_HOST_UNAVAILABLE', 'O host Android não está disponível. Tente novamente ou configure o PC.');
      if (host && selected && !pcToken) {
        if (requiredKind === 'pc') throw error('PC_UNPAIRED', 'Faça o pareamento com o PC antes de reconectar.');
        onStatus({ code: 'PC_UNPAIRED', message: 'O PC precisa de pareamento; o host Android continua disponível.', kind: 'local' });
        selected = null;
      }
      if (!requiredKind && !wasPc && host && selected && now() < syncRetryAt) selected = null;
      const switchingToPc = active?.server !== selected?.server || active?.kind !== 'pc';
      const periodicSyncDue = !skipPeriodicSync && (syncDirty ? now() >= syncedUntil : now() >= idleSyncedUntil);
      const shouldSync = host && selected && (requiredKind || now() >= syncRetryAt)
        && (switchingToPc || periodicSyncDue);
      if (shouldSync) {
        boundary = controller;
        try {
          if (!sync) throw error('SYNC_REQUIRED', 'A sincronização precisa ser concluída antes de usar o PC.');
          onStatus({ code: 'SYNCING', kind: 'local' });
          await embedded.standby(controller.signal);
          check();
          syncResult = await sync({ pc: { ...selected, token: pcToken }, mobile: host, signal: controller.signal, pauseMemory: !wasPc || requiredKind === 'pc',
            isCurrent: () => startedAt === epoch && !controller.signal.aborted,
            resolveConflict, resolveStrategy });
          check();
          if (syncResult?.converged !== true) throw error('INCOMPLETE_SYNC', 'Os cofres ainda não convergiram.');
          syncedUntil = now() + PC_SYNC_INTERVAL_MS;
          idleSyncedUntil = now() + PC_IDLE_SYNC_INTERVAL_MS;
          syncDirty = false;
          syncRetryAt = 0;
        } catch (failure) {
          check();
          syncResult = undefined;
          onStatus({ code: failure.code || 'SYNC_FAILED', message: failure.message, kind: wasPc ? 'pc' : 'local', data: failure.data });
          syncRetryAt = now() + 10000;
          if (wasPc) syncDirty = true;
          if (requiredKind === 'pc') {
            if (active?.kind !== 'pc') await activate();
            throw failure;
          }
          // An active PC connection must not be dropped by periodic sync failures.
          // Periodic checks observe it and schedule retry without interrupting active chat.
          if (!wasPc) selected = null;
        } finally { if (boundary === controller) boundary = null; }
      }
      check();
      if (!selected && !requiredKind && active?.kind === 'pc' && !pcReachable) {
        // Require consecutive time-spaced probe failures before dropping an active PC session to local host.
        const currentNow = now();
        if (pcMisses === 0 || (currentNow - lastMissAt >= PC_MISS_COOLDOWN_MS)) {
          pcMisses++;
          lastMissAt = currentNow;
        }
        if (pcMisses < PC_MAX_MISSES) {
          selected = active;
        }
      }
      if (!selected && requiredKind === 'pc') throw error('PC_UNAVAILABLE', 'Não consegui conectar ao PC. Confira o endereço, a porta, o servidor e o firewall.');
      if (!selected && host) {
        if (wasPc && !pcReachable) {
          onStatus({ code: 'PC_CONNECTION_LOST', message: 'Conexão com o PC perdida.', server: lan || remote, kind: 'pc' });
        }
        await activate(); // Host activation does not mean the model is online.
        selected = host;
      }
      if (!selected) {
        if (wasPc && !pcReachable) {
          onStatus({ code: 'PC_CONNECTION_LOST', message: 'Conexão com o PC perdida.', server: lan || remote, kind: 'pc' });
        }
        if (mode === 'auto') throw startupFailure || error('LOCAL_HOST_UNAVAILABLE', 'O host Android não está disponível. Tente novamente ou configure o PC.');
        throw Error('Não consegui conectar ao PC por HTTPS. Confira os endereços e o certificado.');
      }
      if (startedAt !== epoch || controller.signal.aborted) throw error('STALE_CONNECTION', 'A conexão mudou. Tente novamente.');
      const changed = active?.server !== selected.server || active?.kind !== selected.kind;
      active = selected;
      if (selected.kind !== 'pc') { pcMisses = 0; lastMissAt = 0; lastAliveAt = 0; }
      write('mc.active_kind', selected.kind);
      pushSessionState();
      validUntil = now() + (pcMisses > 0 ? 3000 : host ? (selected.kind === 'pc' ? PC_HEARTBEAT_MS : 10000) : 30000);
      if (requiredKind) preferredKind = requiredKind === 'local' ? 'local' : 'auto';
      if (changed || requiredKind) onChange(selected.server, { kind: selected.kind, sync: syncResult });
      if (syncResult) onStatus({ code: 'SYNCED', kind: selected.kind, skippedVectors: syncResult.skippedVectors,
        compatibleEmbeddings: syncResult.compatibleEmbeddings });
      return captured(selected);
    })();
    const finish = () => { job.settled = true; if (pending === job) pending = null; };
    job.promise.then(finish, finish);
    return consume(job, signal);
  }

  async function acquireTarget({ signal, write = false, generation = false, origin, pc, embedded: wantLocal = false } = {}) {
    let target;
    if (origin || pc !== undefined || wantLocal) {
      // Recovery and pairing never go through automatic selection or cross to another database.
      // Wait for an in-flight selection/sync boundary to settle, but never inherit its outcome:
      // a failed automatic selection says nothing about the fixed origin being recovered.
      if (boundary || pending) await waitFor((pending?.promise || Promise.resolve()).catch(() => {}), signal);
      const fixed = origin || (wantLocal ? local() : { server: pc || configured().local || configured().remote, kind: native() ? 'pc' : 'browser' });
      if (!fixed) throw error('LOCAL_HOST_NOT_READY', 'O host Android não está pronto.');
      if (fixed.kind === 'local') {
        if (fixed.server !== local()?.server) throw error('ORIGIN_UNAVAILABLE', 'O host Android de origem não está disponível.');
        target = captured(fixed);
      } else {
        const server = fixed.server ? (native() ? normalizePcServer(fixed.server, false) : normalizeServer(fixed.server, false)) : '';
        const saved = configured();
        if (native() && (!server || ![saved.local, saved.remote].includes(server))) throw error('ORIGIN_CHANGED', 'Reconfigure o PC de origem antes de recuperar esta operação.');
        target = captured({ server, kind: fixed.kind });
      }
    } else {
      // Reuse an already-validated active PC target for writes instead of blocking every menu save
      // behind a fresh health probe + full vault sync. Promotions from local -> PC still probe fresh.
      const reuseActivePc = active?.kind === 'pc';
      target = await resolveTarget(signal, { fresh: write && !reuseActivePc, skipPeriodicSync: write && reuseActivePc });
      if (capturedEpochs.get(target) !== epoch) throw error('STALE_CONNECTION', 'A conexão mudou. Tente novamente.');
    }
    signal?.throwIfAborted();
    const id = {};
    if (write || generation) {
      leases.set(id, { ...target, generation: !!generation });
      if (target.kind === 'pc') syncDirty = true;
      if (generation) pushSessionState();
    }
    if (write && (origin || pc !== undefined) && target.kind === 'pc') {
      try {
        const control = new AbortController();
        if (!await available(target.server, target.token, signal || control.signal, 3000)) throw error('ORIGIN_UNAVAILABLE', 'Sem conexão com o PC de origem. O envio não foi repetido.');
        if (capturedEpochs.get(target) !== epoch) throw error('STALE_CONNECTION', 'A conexão mudou. Tente novamente.');
      } catch (failure) { leases.delete(id); if (generation) pushSessionState(); throw failure; }
    }
    let released = false;
    return Object.freeze({ ...target, release() {
      if (released) return;
      released = true;
      leases.delete(id);
      if (generation) pushSessionState();
    } });
  }
  const resolve = async signal => (await resolveTarget(signal)).server;
  function start({ window: win, document: doc, navigator: nav } = {}) {
    stopWatching?.();
    if (!native()) return () => {};
    let timer = null, stopped = false, watchEpoch = 0, hiddenAt = 0, lastResumeAt = -1, checkBgOnTick = false;
    const foreground = () => !doc || doc.visibilityState !== 'hidden';
    const nextDelay = () => (active?.kind === 'pc' ? (pcMisses > 0 ? 3000 : PC_HEARTBEAT_MS) : 10000);
    const tick = async () => {
      const cycle = watchEpoch;
      timer = null;
      if (stopped || !foreground()) return;
      const shouldCheckBg = checkBgOnTick;
      checkBgOnTick = false;
      let skipSyncOnProbe = false;
      try {
        if (shouldCheckBg && active?.kind === 'pc' && typeof embedded?.backgroundState === 'function') {
          const bg = await Promise.resolve(embedded.backgroundState()).catch(() => null);
          if (stopped || !foreground() || cycle !== watchEpoch) return;
          if (bg?.keepAliveExpired) {
            embedded?.invalidateLifecycle?.();
          }
          if (bg?.pcAlive === true) {
            // Native Foreground Service heartbeat kept the PC link alive while backgrounded:
            // verify /api/health without blocking return on standby + full vault sync.
            syncedUntil = Math.max(syncedUntil, now() + 5000);
            idleSyncedUntil = Math.max(idleSyncedUntil, now() + 5000);
            skipSyncOnProbe = true;
          } else if (bg && bg.pcAlive === false && bg.backgroundDurationMs > 30000) {
            syncedUntil = 0;
            idleSyncedUntil = 0;
            syncDirty = true;
            embedded?.invalidateLifecycle?.();
          }
        }
        if (!leases.size) {
          const currentNow = now();
          const periodicSyncDue = !skipSyncOnProbe && (syncDirty ? currentNow >= syncedUntil : currentNow >= idleSyncedUntil);
          const confirmedRecently = !shouldCheckBg
            && active?.kind === 'pc'
            && pcMisses === 0
            && !periodicSyncDue
            && lastAliveAt > 0
            && (currentNow - lastAliveAt) < PC_HEARTBEAT_MS
            && currentNow < validUntil;
          if (!confirmedRecently) {
            await resolveTarget(undefined, { fresh: true, skipPeriodicSync: skipSyncOnProbe });
          }
        }
      }
      catch (failure) { if (!stopped && failure.code !== 'STALE_CONNECTION') onStatus({ code: failure.code || 'CONNECTION_FAILED', message: failure.message, kind: kind(), selectionFailed: true }); }
      finally { if (!stopped && foreground() && cycle === watchEpoch) timer = timers.setTimeout(tick, nextDelay()); }
    };
    const changed = (event) => {
      const isOffline = event?.type === 'offline';
      const isResumeEvent = event?.type === 'visibilitychange' || event?.type === 'mc:resume';
      const activePcPreservable = !isOffline && active?.kind === 'pc' && nav?.onLine !== false;
      if (doc && doc.visibilityState === 'hidden') {
        hiddenAt = now();
        lastResumeAt = -1;
        lastAliveAt = 0;
        timers.clearTimeout(timer);
        timer = null;
        pushSessionState();
        return;
      }
      if (isResumeEvent) {
        if (stopped || !foreground()) return;
        const currentNow = now();
        // Coalesce back-to-back visibilitychange + Capacitor mc:resume events so the second
        // signal never aborts the first probe with STALE_CONNECTION.
        if (lastResumeAt >= 0 && currentNow - lastResumeAt < 500 && (timer !== null || pending !== null)) return;
        lastResumeAt = currentNow;
        const hiddenDuration = hiddenAt > 0 ? Math.max(0, currentNow - hiddenAt) : 0;
        hiddenAt = 0;
        const hasNativeBg = typeof embedded?.backgroundState === 'function';
        if (activePcPreservable && (hiddenDuration <= 30000 || hasNativeBg)) {
          validUntil = Math.max(validUntil, currentNow + 5000);
          syncedUntil = Math.max(syncedUntil, currentNow + 5000);
          idleSyncedUntil = Math.max(idleSyncedUntil, currentNow + 5000);
          checkBgOnTick = hasNativeBg;
          if (!pending) {
            timers.clearTimeout(timer);
            timer = timers.setTimeout(tick, leases.size ? 500 : 0);
          }
          return;
        }
        if (active?.kind === 'local' && hiddenDuration <= 30000) {
          validUntil = Math.max(validUntil, currentNow + 5000);
          if (!pending) {
            timers.clearTimeout(timer);
            timer = timers.setTimeout(tick, 0);
          }
          return;
        }
      }
      if (activePcPreservable && (leases.size > 0 || isResumeEvent || event?.type === 'online')) {
        // Gentle re-probe without aborting in-flight menu saves or chats on Android resume/focus jitter.
        embedded?.invalidateLifecycle?.();
        softInvalidate();
        if (!pending) {
          timers.clearTimeout(timer);
          timer = timers.setTimeout(tick, leases.size ? 500 : 0);
        }
        return;
      }
      watchEpoch++;
      hiddenAt = 0;
      checkBgOnTick = false;
      embedded?.invalidateLifecycle?.();
      invalidate();
      timers.clearTimeout(timer);
      timer = null;
      if (foreground() && !stopped) timer = timers.setTimeout(tick, 0);
    };
    const networkChanged = () => {
      // Android fires navigator.connection 'change' on minor Wi-Fi RSSI/link-speed fluctuations.
      // When already connected to PC and still online, re-probe gently after settle instead of aborting requests.
      if (active?.kind === 'pc' && nav?.onLine !== false && foreground() && !stopped) {
        validUntil = 0;
        if (!pending) {
          timers.clearTimeout(timer);
          timer = timers.setTimeout(tick, 500);
        }
        return;
      }
      changed();
    };
    for (const event of ['online', 'offline', 'mc:resume']) win?.addEventListener(event, changed);
    doc?.addEventListener('visibilitychange', changed);
    nav?.connection?.addEventListener('change', networkChanged);
    const stopHost = embedded?.subscribe?.(state => {
      if (state.phase === 'ready' && (!pending || pending.controller.signal.aborted)) changed();
    });
    timer = timers.setTimeout(tick, 0);
    const stop = () => {
      if (stopped) return;
      stopped = true;
      timers.clearTimeout(timer);
      invalidate();
      stopHost?.();
      for (const event of ['online', 'offline', 'mc:resume']) win?.removeEventListener(event, changed);
      doc?.removeEventListener('visibilitychange', changed);
      nav?.connection?.removeEventListener('change', networkChanged);
      if (stopWatching === stop) stopWatching = null;
    };
    stopWatching = stop;
    return stop;
  }
  function switchKind(requiredKind, signal, options = {}) {
    signal?.throwIfAborted();
    if (leases.size) return Promise.reject(error('ORIGIN_BUSY', 'Aguarde a operação do servidor de origem antes de trocar de host.'));
    if (!native()) return Promise.reject(error('HOST_UNAVAILABLE', 'A troca de host exige o aplicativo Android.'));
    if (pending?.requiredKind !== requiredKind || pending.controller.signal.aborted) invalidate();
    return resolveTarget(signal, { fresh: true, requiredKind, ...options });
  }
  const switchToLocal = (signal, options) => switchKind('local', signal, options);
  const switchToPc = (signal, options) => switchKind('pc', signal, options);
  async function probePc(signal) {
    signal?.throwIfAborted();
    const saved = configured();
    let lan = '', remote = '';
    try {
      lan = normalizePcServer(saved.local, false);
      remote = normalizePcServer(saved.remote, true);
    } catch {
      return false;
    }
    const pcToken = token() || '';
    if (lan && await available(lan, pcToken, signal, 2500)) return true;
    if (remote && remote !== lan && await available(remote, pcToken, signal, 2500)) return true;
    return false;
  }
  return { configured, configure, current, kind, snapshot, health: () => health, hasLocal, hasServer, resolve, resolveTarget, acquireTarget, invalidate, softInvalidate, confirmPcAlive, markSyncDirty, start, switchToLocal, switchToPc, probePc };
}

const native = () => !!(typeof window !== 'undefined' && window.Capacitor?.isNativePlatform?.());
const connection = createServerConnection({
  storage: {
    getItem: key => localStorage.getItem(key),
    setItem: (key, value) => localStorage.setItem(key, value),
    removeItem: key => localStorage.removeItem(key),
  },
  native, mode: 'auto', embedded: localHost, sync: options => mobileSync.synchronize(options),
  token: () => privateGet('mc.token'), fetch: (...args) => fetch(...args),
  onChange: (server, detail) => window.dispatchEvent(new CustomEvent('mc:connection-change', { detail: { server, ...detail } })),
  onHealth: (server, data) => { mergePcHealthMeta(server, data); },
  onStatus: detail => {
    window.dispatchEvent(new CustomEvent('mc:connection-health', { detail }));
    if (detail?.code === 'PC_CONNECTION_LOST') {
      window.dispatchEvent(new CustomEvent('mc:pc-connection-lost', { detail }));
    }
  },
});
export const configuredConnection = () => connection.configured();
export const configureConnection = value => connection.configure(value);
export const currentServer = () => connection.current();
export const hasConfiguredServer = () => connection.hasServer();
export const setConfiguredServer = value => connection.configure({ local: value || '', remote: '' });
export const resolveServer = signal => connection.resolve(signal);
export const resolveTarget = (signal, options) => connection.resolveTarget(signal, options);
export const acquireTarget = options => connection.acquireTarget(options);
export const selectedKind = () => connection.kind();
export const connectionSnapshot = () => connection.snapshot();
export const connectionHealth = () => connection.health();
export const hasEmbeddedServer = () => connection.hasLocal();
export const startConnection = () => connection.start({ window, document, navigator });
export const invalidateConnection = () => connection.invalidate();
export const confirmPcAlive = () => connection.confirmPcAlive();
export const notifyPcActivity = () => connection.markSyncDirty();
export const connectionFailed = target => {
  if (native() && (!target || target.server === connection.current())) {
    if (connection.kind() === 'pc') connection.softInvalidate();
    else connection.invalidate();
  }
};
export const switchToLocal = (signal, options) => connection.switchToLocal(signal, options);
export const switchToPc = (signal, options) => connection.switchToPc(signal, options);
export const probePc = signal => connection.probePc(signal);
