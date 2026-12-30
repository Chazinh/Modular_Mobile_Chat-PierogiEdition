import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import { createServerConnection } from '../client/src/server-connection.js';
import { createLocalHost } from '../client/src/local-host.js';

const localPc = 'http://192.168.1.50:3000';
const embeddedTarget = { server: 'http://127.0.0.1:3011', token: 'local-secret', kind: 'local' };

function createBackgroundFixture(overrides = {}) {
  const data = new Map();
  const statuses = [];
  const changes = [];
  const lifecycle = [];
  const sessionStates = [];
  let bgState = null;
  let syncs = 0;
  let healthProbes = 0;
  let seq = 0;
  const jobs = new Map();
  const timers = {
    setTimeout: (fn, ms) => { jobs.set(++seq, { fn, ms }); return seq; },
    clearTimeout: (id) => jobs.delete(id),
  };

  data.set('mc.connection', JSON.stringify({ local: localPc, remote: '' }));
  const storage = {
    getItem: (k) => data.get(k) || null,
    setItem: (k, v) => data.set(k, v),
    removeItem: (k) => data.delete(k),
  };
  const embedded = {
    target: () => embeddedTarget,
    activate: async () => lifecycle.push('activate'),
    standby: async () => lifecycle.push('standby'),
    invalidateLifecycle: () => lifecycle.push('invalidateLifecycle'),
    syncSessionState: async (state) => { sessionStates.push(state); return { updated: true }; },
    backgroundState: overrides.withNativeBg === false ? undefined : async () => bgState,
  };
  let now = 1000;
  const connection = createServerConnection({
    storage,
    native: () => true,
    mode: 'auto',
    token: () => 'pc-token',
    embedded,
    now: () => now,
    timers,
    fetch: async () => {
      healthProbes++;
      return Response.json({ ok: true, name: 'modularchat', encrypted: true });
    },
    sync: async () => {
      syncs++;
      return { converged: true };
    },
    onStatus: (s) => statuses.push(s),
    onChange: (server, detail) => changes.push({ server, ...detail }),
    ...overrides,
  });

  const runTimer = async (ms) => {
    const entry = [...jobs].find(([, j]) => j.ms === ms);
    assert.ok(entry, `esperava timer de ${ms}ms; fila atual: ${JSON.stringify([...jobs.values()].map(j => j.ms))}`);
    jobs.delete(entry[0]);
    await entry[1].fn();
  };

  return {
    connection,
    jobs,
    lifecycle,
    sessionStates,
    statuses,
    changes,
    runTimer,
    setNow: (v) => { now = v; },
    setBgState: (v) => { bgState = v; },
    getSyncs: () => syncs,
    getHealthProbes: () => healthProbes,
  };
}

test('Regressão: ir para segundo plano e voltar rápido mantém PC quente sem invalidar época nem bloquear em sync', async () => {
  const f = createBackgroundFixture({ withNativeBg: false });
  const win = new EventTarget();
  const doc = new EventTarget();
  doc.visibilityState = 'visible';
  const nav = { onLine: true, connection: new EventTarget() };

  const stop = f.connection.start({ window: win, document: doc, navigator: nav });
  await f.runTimer(0);
  assert.equal(f.connection.kind(), 'pc');
  assert.equal(f.getSyncs(), 1);
  const snapshotBefore = f.connection.snapshot();

  // App vai para segundo plano: limpa timer de foreground, mas NÃO invalida época nem standby.
  f.setNow(5000);
  doc.visibilityState = 'hidden';
  doc.dispatchEvent(new Event('visibilitychange'));
  assert.equal(f.jobs.size, 0, 'timer foreground deve parar em segundo plano');
  assert.equal(f.connection.snapshot(), snapshotBefore, 'ocultar app não deve invalidar época do PC ativo');
  assert.equal(f.lifecycle.includes('invalidateLifecycle'), false, 'ocultar app não deve descartar standby do serviço local');

  // Usuário volta em 15s: visibilitychange + mc:resume disparam em sequência
  f.setNow(20000);
  doc.visibilityState = 'visible';
  doc.dispatchEvent(new Event('visibilitychange'));
  win.dispatchEvent(new Event('mc:resume'));
  assert.equal(f.connection.snapshot(), snapshotBefore, 'retorno rápido não deve disparar STALE_CONNECTION');
  assert.deepEqual([...f.jobs.values()].map(j => j.ms), [0], 'visibilitychange + mc:resume devem coalescer em um único tick');

  // Leitura imediata ao retornar usa alvo quente sem esperar sync
  const immediateTarget = await f.connection.acquireTarget();
  assert.equal(immediateTarget.kind, 'pc');
  assert.equal(immediateTarget.server, localPc);
  immediateTarget.release();
  assert.equal(f.getSyncs(), 1, 'leitura imediata no retorno não deve bloquear em mobileSync');

  // Tick de verificação de saúde confirma PC sem forçar novo full sync
  const probesBefore = f.getHealthProbes();
  await f.runTimer(0);
  assert.equal(f.getHealthProbes(), probesBefore + 1, 'tick de retorno ainda verifica /api/health');
  assert.equal(f.getSyncs(), 1, 'retorno quente dentro da janela não força sync bloqueante');

  stop();
});

test('Regressão: segundo plano longo (5 min) com heartbeat nativo pcAlive=true evita sync bloqueante na volta; pcAlive=false força ressincronização', async () => {
  const f = createBackgroundFixture();
  const win = new EventTarget();
  const doc = new EventTarget();
  doc.visibilityState = 'visible';
  const nav = { onLine: true, connection: new EventTarget() };

  const stop = f.connection.start({ window: win, document: doc, navigator: nav });
  await f.runTimer(0);
  assert.equal(f.getSyncs(), 1);

  // Vai para segundo plano por 5 minutos, mantido vivo pelo heartbeat do LocalHostService
  f.setNow(10000);
  doc.visibilityState = 'hidden';
  doc.dispatchEvent(new Event('visibilitychange'));

  f.setNow(310000);
  f.setBgState({ inBackground: false, pcAlive: true, lastHeartbeatAgeMs: 4000, backgroundDurationMs: 300000 });
  doc.visibilityState = 'visible';
  doc.dispatchEvent(new Event('visibilitychange'));
  await f.runTimer(0);
  assert.equal(f.getSyncs(), 1, 'heartbeat nativo vivo dispensa sync bloqueante no primeiro tick de retorno');

  // Novo ciclo em segundo plano longo, agora com heartbeat nativo indicando queda/expiração
  f.setNow(320000);
  doc.visibilityState = 'hidden';
  doc.dispatchEvent(new Event('visibilitychange'));

  f.setNow(620000);
  f.setBgState({ inBackground: false, pcAlive: false, lastHeartbeatAgeMs: -1, backgroundDurationMs: 300000 });
  doc.visibilityState = 'visible';
  doc.dispatchEvent(new Event('visibilitychange'));
  await f.runTimer(0);
  assert.equal(f.getSyncs(), 2, 'quando heartbeat nativo não confirma PC vivo após longo segundo plano, deve ressincronizar');
  assert.equal(f.lifecycle.includes('invalidateLifecycle'), true);

  stop();
});

test('Regressão: server-connection informa estado da sessão (kind, server, generating) ao serviço nativo sem expor credenciais', async () => {
  const f = createBackgroundFixture();
  await f.connection.resolveTarget();
  assert.deepEqual(f.sessionStates.at(-1), { kind: 'pc', server: localPc, generating: false });

  const genLease = await f.connection.acquireTarget({ write: true, generation: true });
  assert.deepEqual(f.sessionStates.at(-1), { kind: 'pc', server: localPc, generating: true });
  assert.equal(JSON.stringify(f.sessionStates).includes('pc-token'), false, 'nunca enviar token ao serviço de notificação');

  genLease.release();
  assert.deepEqual(f.sessionStates.at(-1), { kind: 'pc', server: localPc, generating: false });

  await f.connection.switchToLocal();
  assert.deepEqual(f.sessionStates.at(-1), { kind: 'local', server: '', generating: false });
});

test('Regressão: localHost.syncSessionState e backgroundState isolam credenciais e degradam com segurança', async () => {
  const calls = [];
  const host = createLocalHost({
    native: () => true,
    available: () => true,
    plugin: {
      updateSessionState: async (payload) => { calls.push(payload); return { updated: true }; },
      backgroundState: async () => ({ pcAlive: true, lastHeartbeatAgeMs: 2500 }),
    },
    fetch: async () => Response.json({ ok: true }),
  });

  await host.syncSessionState({ kind: 'pc', server: localPc, generating: true, token: 'must-never-leak' });
  assert.deepEqual(calls.at(-1), { kind: 'pc', server: localPc, generating: true });

  await host.syncSessionState({ kind: 'local', server: localPc, generating: false });
  assert.deepEqual(calls.at(-1), { kind: 'local', server: '', generating: false });

  assert.deepEqual(await host.backgroundState(), { pcAlive: true, lastHeartbeatAgeMs: 2500 });

  const webHost = createLocalHost({ native: () => false, available: () => false, plugin: {}, fetch: async () => Response.json({}) });
  assert.equal(await webHost.syncSessionState({ kind: 'pc', server: localPc }), null);
  assert.equal(await webHost.backgroundState(), null);
});

test('Regressão: contratos nativos Android e App.jsx para sessão ativa em segundo plano e Android 16 Live Updates', async () => {
  const manifest = await fs.readFile(new URL('../client/android/app/src/main/AndroidManifest.xml', import.meta.url), 'utf8');
  assert.match(manifest, /android\.permission\.POST_PROMOTED_NOTIFICATIONS/);
  assert.match(manifest, /android\.permission\.WAKE_LOCK/);
  assert.match(manifest, /android\.permission\.FOREGROUND_SERVICE_SPECIAL_USE/);
  assert.match(manifest, /android:name="\.LocalHostService"[\s\S]*?android:exported="false"[\s\S]*?android:foregroundServiceType="specialUse"/);

  const service = await fs.readFile(new URL('../client/android/app/src/main/java/io/github/modularchat/pierogiedition/LocalHostService.java', import.meta.url), 'utf8');
  assert.match(service, /NotificationCompat\.Builder/);
  assert.match(service, /FOREGROUND_SERVICE_IMMEDIATE/);
  assert.match(service, /setRequestPromotedOngoing/);
  assert.match(service, /setShortCriticalText/);
  assert.match(service, /VISIBILITY_SECRET/);
  assert.match(service, /WifiManager\.WifiLock/);
  assert.match(service, /WIFI_LOCK_IDLE_GRACE_MS/);
  assert.match(service, /shouldHoldWifiLock/);
  assert.match(service, /nextHeartbeatDelayMs/);
  assert.match(service, /onTimeout\(int startId, int fgsType\)/);

  const storagePlugin = await fs.readFile(new URL('../client/android/app/src/main/java/io/github/modularchat/pierogiedition/PrivateStoragePlugin.java', import.meta.url), 'utf8');
  assert.match(storagePlugin, /if \(cachedKey != null\) return cachedKey;/, 'Keystore handle deve ficar em cache em memória para economizar IPC/bateria');

  const activity = await fs.readFile(new URL('../client/android/app/src/main/java/io/github/modularchat/pierogiedition/MainActivity.java', import.meta.url), 'utf8');
  assert.match(activity, /setAppInBackground\(false\)/);
  assert.match(activity, /setAppInBackground\(true\)/);
  assert.match(activity, /POST_NOTIFICATIONS/);
  assert.match(activity, /if \(!perf\) getWindow\(\)\.addFlags\(WindowManager\.LayoutParams\.FLAG_SECURE\);/);

  const app = await fs.readFile(new URL('../client/src/App.jsx', import.meta.url), 'utf8');
  assert.match(app, /if \(!isNative\(\)\) \{ ac\?\.abort\(\); ac = null; \}/, 'Android nativo deve manter /api/events vivo em segundo plano');
  assert.match(app, /notifyPcActivity\(\);/, 'eventos SSE do PC devem sinalizar mudança para habilitar sync periódico');
});

test('Regressão: PC ocioso sem escrita/evento pula sync completo de 10 min e só sincroniza por atividade ou teto de 30 min', async () => {
  const f = createBackgroundFixture({ withNativeBg: false });
  const win = new EventTarget();
  const doc = new EventTarget();
  doc.visibilityState = 'visible';
  const nav = { onLine: true, connection: new EventTarget() };

  const stop = f.connection.start({ window: win, document: doc, navigator: nav });
  await f.runTimer(0);
  assert.equal(f.connection.kind(), 'pc');
  assert.equal(f.getSyncs(), 1);

  // 2 min e 12 min ocioso (nenhuma escrita nem evento SSE): verifica /api/health, mas NÃO roda mobileSync
  f.setNow(121000);
  await f.runTimer(25000);
  assert.equal(f.getSyncs(), 1, 'sem atividade no PC, tick intermediário não deve acordar SQLite/sync');

  f.setNow(720000);
  await f.runTimer(25000);
  assert.equal(f.getSyncs(), 1, 'leitura ociosa abaixo de 30 min não deve disparar full sync');

  // Evento SSE ou escrita no PC marca syncDirty -> próximo tick após 10 min sincroniza e limpa flag
  f.connection.markSyncDirty();
  f.setNow(750000);
  await f.runTimer(25000);
  assert.equal(f.getSyncs(), 2, 'atividade no PC deve disparar sync espelhado no próximo ciclo após 10 min');

  // Novo período ocioso volta a pular sync em 10 min (750000 + 610000 = 1360000)
  f.setNow(1360000);
  await f.runTimer(25000);
  assert.equal(f.getSyncs(), 2, 'após convergir, volta a pular sync enquanto ocioso');

  // Teto de segurança ocioso (30 min = 1800000ms após último sync em 750000 -> 2550000) executa 1 sync
  f.setNow(2551000);
  await f.runTimer(25000);
  assert.equal(f.getSyncs(), 3, 'teto de segurança de 30 min mantém cópia offline eventualmente sincronizada');

  stop();
});
