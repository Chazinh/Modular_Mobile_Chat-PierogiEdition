import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import { createServerConnection } from '../client/src/server-connection.js';
import { shouldStartPanelDrag } from '../client/src/gestures.js';
import { TopBarMotion } from '../client/src/top-bar-motion.js';

const localPc = 'http://192.168.1.50:3000';
const embeddedTarget = { server: 'http://127.0.0.1:3011', token: 'local-secret', kind: 'local' };

function pcFixture(overrides = {}) {
  const data = new Map([['mc.connection', JSON.stringify({ local: localPc, remote: '' })]]);
  const calls = [];
  let syncCount = 0;
  const storage = {
    getItem: (k) => data.get(k) || null,
    setItem: (k, v) => data.set(k, v),
    removeItem: (k) => data.delete(k),
  };
  const embedded = {
    target: () => embeddedTarget,
    activate: async () => {},
    standby: async () => {},
    invalidateLifecycle: () => {},
  };
  const connection = createServerConnection({
    storage,
    native: () => true,
    mode: 'auto',
    token: () => 'pc-token',
    embedded,
    fetch: async (url) => {
      calls.push(url);
      return Response.json({ ok: true, name: 'modularchat', encrypted: true });
    },
    sync: async () => {
      syncCount++;
      return { converged: true };
    },
    ...overrides,
  });
  return { connection, calls, syncs: () => syncCount };
}

test('v5.0 Bloco 1: escritas de menu no PC ativo reutilizam sessão válida e nunca bloqueiam em sync periódico', async () => {
  let now = 0;
  const f = pcFixture({ now: () => now });

  // Conexão inicial promove e sincroniza uma vez
  const initial = await f.connection.resolveTarget();
  assert.equal(initial.kind, 'pc');
  assert.equal(f.calls.length, 1);
  assert.equal(f.syncs(), 1);

  // Escritas dentro de validUntil (25s) não disparam nem /api/health nem sync
  now = 12000;
  for (let i = 0; i < 4; i++) {
    const lease = await f.connection.acquireTarget({ write: true });
    assert.equal(lease.kind, 'pc');
    lease.release();
  }
  assert.equal(f.calls.length, 1, 'menu saves dentro da janela não podem refazer /api/health');
  assert.equal(f.syncs(), 1, 'menu saves não podem bloquear em sync');

  // Mesmo após 70s (syncedUntil expirado), uma escrita no PC ativo faz health leve sem bloquear no sync periódico
  now = 70000;
  const writeLate = await f.connection.acquireTarget({ write: true });
  assert.equal(writeLate.kind, 'pc');
  writeLate.release();
  assert.equal(f.calls.length, 2, 'revalida /api/health após expirar validUntil');
  assert.equal(f.syncs(), 1, 'escrita no PC ativo nunca deve esperar sync periódico de cofre');
});

test('v5.0 Bloco 1: softInvalidate e resume durante escrita ativa não invalidam época nem abortam o save', async () => {
  let seq = 0;
  const jobs = new Map();
  const timers = {
    setTimeout: (fn, ms) => { jobs.set(++seq, { fn, ms }); return seq; },
    clearTimeout: (id) => jobs.delete(id),
  };
  const f = pcFixture({ timers });
  const win = new EventTarget();
  const doc = new EventTarget();
  doc.visibilityState = 'visible';
  const nav = { onLine: true, connection: new EventTarget() };

  const stop = f.connection.start({ window: win, document: doc, navigator: nav });
  const [firstId, firstJob] = [...jobs][0];
  jobs.delete(firstId);
  await firstJob.fn();
  assert.equal(f.connection.kind(), 'pc');

  const lease = await f.connection.acquireTarget({ write: true });
  const snapBefore = f.connection.snapshot();

  // Eventos de resume / online / softInvalidate não devem incrementar epoch enquanto há escrita ativa
  f.connection.softInvalidate();
  win.dispatchEvent(new Event('mc:resume'));
  win.dispatchEvent(new Event('online'));
  assert.equal(f.connection.snapshot(), snapBefore, 'resume/softInvalidate no PC ativo preserva epoch da escrita');

  lease.release();
  stop();
});

test('v5.0 Bloco 2: shouldStartPanelDrag não captura toques com micro-deslize em botões nem cliques de mouse no PC', () => {
  // Cliques de mouse em controles interativos nunca viram arrasto do painel
  assert.equal(shouldStartPanelDrag({ dx: 30, dy: 0, axis: 'x', pointerType: 'mouse', onInteractive: true }), false);
  assert.equal(shouldStartPanelDrag({ dx: 50, dy: 2, axis: 'y', pointerType: 'mouse', onInteractive: true }), false);

  // Micro-deslize do polegar (10-20px) ao tocar em "Salvar" ou switch não rouba o clique
  assert.equal(shouldStartPanelDrag({ dx: 12, dy: 2, axis: 'x', pointerType: 'touch', onInteractive: true }), false);
  assert.equal(shouldStartPanelDrag({ dx: 22, dy: 1, axis: 'x', pointerType: 'touch', onInteractive: true }), false);

  // Movimento para a esquerda em botão dentro da gaveta direita também não sequestra o toque
  assert.equal(shouldStartPanelDrag({ dx: -32, dy: 0, axis: 'x', pointerType: 'touch', onInteractive: true }), false);

  // Arrasto horizontal deliberado para a direita (>= 24px e bem horizontal) fecha a gaveta normalmente
  assert.equal(shouldStartPanelDrag({ dx: 32, dy: 4, axis: 'x', pointerType: 'touch', onInteractive: true }), true);

  // Em áreas neutras (fundo do painel), limiar padrão de 8px continua responsivo
  assert.equal(shouldStartPanelDrag({ dx: 12, dy: 2, axis: 'x', pointerType: 'touch', onInteractive: false }), true);
});

test('v5.0 Bloco 2 & 3: contratos estruturais do redesign Ameixa, escada leve, salvamento confiável e layout PC', async () => {
  const [homeDrawer, settingsDrawer, chatView, appSrc, drawerCss, glassCss] = await Promise.all([
    fs.readFile(new URL('../client/src/components/HomeDrawer.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/components/SettingsDrawer.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/App.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/drawer.css', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/glass.css', import.meta.url), 'utf8'),
  ]);

  // HomeDrawer libera Staircase ao navegar entre subpáginas (corrige itens travados)
  assert.match(homeDrawer, /motionRef\.current\?\.stagger\?\.release\(\);/);
  assert.match(homeDrawer, /mc-drawer-group/);

  // SettingsDrawer usa blocos agrupados + estado saving em ModelPage e PromptPage
  assert.match(settingsDrawer, /mc-drawer-group/);
  assert.match(settingsDrawer, /const \[saving, setSaving\] = useState\(false\);/);
  assert.match(settingsDrawer, /disabled=\{saving\}/);

  // drawer.css removeu o hack de relayout margin-inline: -100vw e pausa blur durante movimento
  assert.doesNotMatch(drawerCss, /margin-inline:\s*-100vw/);
  assert.match(drawerCss, /\.mc-drawer-panel\.mc-drawer-moving/);

  // ChatView: pílula verde mostra nome do chat, removeu badge de esforço na resposta, suporta desktopMode
  assert.match(chatView, /mc-bar-handle-label/);
  assert.doesNotMatch(chatView, /<UsageLine\s+usage=/, 'não deve exibir esforço de geração na caixa de resposta');
  assert.match(chatView, /desktopMode\s*=\s*false/);
  assert.match(chatView, /mc-desktop-header/);
  assert.match(chatView, /mc-assistant-card/);

  // App.jsx: suporta layout 2 colunas em desktop (>= 960px)
  assert.match(appSrc, /useIsDesktop/);
  assert.match(appSrc, /mc-desktop-shell/);

  // glass.css: degradê ameixa contínuo em todas as telas principais
  assert.match(glassCss, /\.mc-chat,\s*[\r\n]+\.mc-screen,\s*[\r\n]+\.mc-editor,\s*[\r\n]+\.mc-desktop-shell/);

  // ChatList.jsx: avatar 60px com padding justo (px-2.5 py-2) e contain-intrinsic-size compatível
  const [chatList, indexCss] = await Promise.all([
    fs.readFile(new URL('../client/src/components/ChatList.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/index.css', import.meta.url), 'utf8'),
  ]);
  assert.match(chatList, /<Avatar name=\{chat\.name\} avatar=\{chat\.avatar\} size=\{60\} \/>/);
  assert.match(chatList, /mc-list-row flex w-full items-center gap-3 px-2\.5 py-2 text-left/);
  assert.match(indexCss, /\.mc-list-row\s*\{\s*content-visibility:\s*auto;\s*contain-intrinsic-size:\s*auto 84px;\s*\}/);
});

test('v5.0 Memória (cérebro): não mostra aviso amarelo de modelo local quando conectado ao PC ou em modo deferred/standby', async () => {
  const src = await fs.readFile(new URL('../client/src/components/MemoryScreen.jsx', import.meta.url), 'utf8');
  const fnMatch = src.match(/export function shouldShowLocalMemoryWarning\(\{ hostKind, local \}\) \{[\s\S]*?\n\}/);
  assert.ok(fnMatch, 'MemoryScreen.jsx deve exportar shouldShowLocalMemoryWarning');
  const { shouldShowLocalMemoryWarning } = await import('data:text/javascript,' + encodeURIComponent(fnMatch[0]));

  const unavailableLocal = { chat: { ok: false, reason: 'runtime/GGUF indisponível' } };

  // Conectado ao PC ou navegador: memória é gerenciada pelo PC -> nunca mostrar alerta amarelo do celular
  assert.equal(shouldShowLocalMemoryWarning({ hostKind: 'pc', local: unavailableLocal }), false);
  assert.equal(shouldShowLocalMemoryWarning({ hostKind: 'browser', local: unavailableLocal }), false);

  // Host Android em modo deferred (delegado ao PC) ou standby (activated === false): não é erro
  assert.equal(shouldShowLocalMemoryWarning({ hostKind: 'local', local: { ...unavailableLocal, memoryPolicy: { mode: 'deferred' } } }), false);
  assert.equal(shouldShowLocalMemoryWarning({ hostKind: 'local', local: { ...unavailableLocal, activated: false } }), false);

  // Host Android ativo em modo local com modelo disponível: ok
  assert.equal(shouldShowLocalMemoryWarning({ hostKind: 'local', local: { chat: { ok: true }, memoryPolicy: { mode: 'local' } } }), false);

  // Host Android ativo em modo local e modelo realmente indisponível: aí sim mostra o aviso
  assert.equal(shouldShowLocalMemoryWarning({ hostKind: 'local', local: { ...unavailableLocal, memoryPolicy: { mode: 'local' }, activated: true } }), true);
});

test('v5.0 Desktop P0 regression: TopBarMotion, useTopBar e ChatView toleram modo desktop (sem refs da barra móvel) e resize', async () => {
  const originalRAF = globalThis.requestAnimationFrame;
  const originalCAF = globalThis.cancelAnimationFrame;
  const originalMatchMedia = globalThis.matchMedia;
  globalThis.requestAnimationFrame = () => 1;
  globalThis.cancelAnimationFrame = () => {};
  globalThis.matchMedia = () => ({ matches: true });

  const makeNode = () => {
    const listeners = new Map();
    return {
      style: {},
      dataset: {},
      addEventListener: (type, fn) => listeners.set(type, [...(listeners.get(type) || []), fn]),
      removeEventListener: (type, fn) => listeners.set(type, (listeners.get(type) || []).filter((f) => f !== fn)),
      listenerCount: (type) => (listeners.get(type) || []).length,
      getBoundingClientRect: () => ({ left: 10, top: 10, width: 40, height: 20 }),
      querySelectorAll: () => [],
      setPointerCapture: () => {},
      releasePointerCapture: () => {},
    };
  };

  try {
    // 1. Contrato estrutural em ChatView.jsx
    const chatView = await fs.readFile(new URL('../client/src/components/ChatView.jsx', import.meta.url), 'utf8');
    assert.match(chatView, /useTopBar\(!desktopMode(?:,\s*\{[^}]*\})?\)/, 'ChatView deve passar !desktopMode para useTopBar');
    assert.doesNotMatch(chatView, /useTopBar\(\s*\)/, 'ChatView não pode chamar useTopBar() incondicionalmente');

    // 2. TopBarMotion direto com refs nulas e parciais
    for (const refs of [
      { bar: null, handle: null, bubble: null, ring: null },
      { bar: makeNode(), handle: null, bubble: makeNode(), ring: null },
      { bar: null, handle: makeNode(), bubble: null, ring: makeNode() },
    ]) {
      const m = new TopBarMotion({ ...refs, onState: () => {} });
      assert.doesNotThrow(() => {
        m.measure();
        m.render();
        m.begin(100);
        m.move(180);
        m.end();
        m.open();
        m.close();
        m.destroy();
      });
    }

    // 3. Executa o código real de useTopBar/usePanelDrag em gestures.js com um harness mínimo de hooks
    const gesturesSrc = await fs.readFile(new URL('../client/src/gestures.js', import.meta.url), 'utf8');
    let created = 0;
    let destroyed = 0;
    const realMotions = [];
    class SpyTopBarMotion extends TopBarMotion {
      constructor(opts) {
        created++;
        super(opts);
        realMotions.push(this);
      }
      destroy() {
        destroyed++;
        super.destroy();
      }
    }

    const refs = [];
    const states = [];
    const layoutSlots = [];
    const effectSlots = [];
    let ri = 0, si = 0, li = 0, ei = 0;
    const depsChanged = (prev, next) => !prev || !next || prev.length !== next.length || next.some((d, i) => !Object.is(d, prev[i]));

    const hooks = {
      useRef: (init) => {
        const i = ri++;
        if (!(i in refs)) refs[i] = { current: init };
        return refs[i];
      },
      useState: (init) => {
        const i = si++;
        if (!(i in states)) states[i] = typeof init === 'function' ? init() : init;
        const set = (next) => {
          states[i] = typeof next === 'function' ? next(states[i]) : next;
        };
        return [states[i], set];
      },
      useCallback: (fn) => fn,
      useLayoutEffect: (fn, deps) => {
        const i = li++;
        const prev = layoutSlots[i];
        if (depsChanged(prev?.deps, deps)) {
          layoutSlots[i] = { fn, deps, run: true, cleanup: prev?.cleanup };
        }
      },
      useEffect: (fn, deps) => {
        const i = ei++;
        const prev = effectSlots[i];
        if (depsChanged(prev?.deps, deps)) {
          effectSlots[i] = { fn, deps, run: true, cleanup: prev?.cleanup };
        }
      },
    };
    const flushEffects = () => {
      for (const slot of layoutSlots) {
        if (slot?.run) {
          slot.cleanup?.();
          slot.cleanup = slot.fn();
          slot.run = false;
        }
      }
      for (const slot of effectSlots) {
        if (slot?.run) {
          slot.cleanup?.();
          slot.cleanup = slot.fn();
          slot.run = false;
        }
      }
    };

    const patched = gesturesSrc
      .replace(/import \{[^}]+\} from 'react';/, 'const { useCallback, useEffect, useLayoutEffect, useRef, useState } = globalThis.__mcHooks;')
      .replace(/import \{[^}]+\} from '\.\/drawer-motion\.js';/, 'const { EDGE_PX, pullEvent, resetPull, VelocityTracker } = globalThis.__mcDrawer;')
      .replace(/import \{ TopBarMotion \} from '\.\/top-bar-motion\.js';/, 'const { TopBarMotion } = globalThis.__mcTopBar;');

    globalThis.__mcHooks = hooks;
    globalThis.__mcDrawer = {
      EDGE_PX: 24,
      pullEvent: () => {},
      resetPull: () => {},
      VelocityTracker: class { reset() {} push() {} velocity() { return 0; } },
    };
    globalThis.__mcTopBar = { TopBarMotion: SpyTopBarMotion };

    const { useTopBar } = await import('data:text/javascript,' + encodeURIComponent(patched));
    const renderTopBar = (enabled, nodes = null) => {
      ri = si = li = ei = 0;
      const result = useTopBar(enabled);
      if (nodes) {
        result.barRef.current = nodes.bar;
        result.handleRef.current = nodes.handle;
        result.bubbleRef.current = nodes.bubble;
        result.ringRef.current = nodes.ring;
      }
      flushEffects();
      return result;
    };

    // Desktop (enabled = false, refs nulas): não cria TopBarMotion nem lança exceção
    let tb = renderTopBar(false);
    assert.equal(created, 0);
    assert.equal(tb.open, false);
    assert.equal(tb.settled, false);
    assert.doesNotThrow(() => {
      tb.show();
      tb.hide();
      tb.onHandleClick({ currentTarget: { dataset: {} } });
    });

    // enabled = true mas ainda sem refs montadas: ignora com segurança
    tb = renderTopBar(true, { bar: null, handle: null, bubble: null, ring: null });
    assert.equal(created, 0);
    assert.equal(tb.open, false);

    // Volta para false e sobe para true com refs montadas (como ocorre no resize Desktop -> Mobile)
    tb = renderTopBar(false);
    assert.equal(created, 0);

    // Resize Desktop -> Mobile (enabled = true com refs montadas): inicializa TopBarMotion e listeners
    const nodes = { bar: makeNode(), handle: makeNode(), bubble: makeNode(), ring: makeNode() };
    tb = renderTopBar(true, nodes);
    assert.equal(created, 1);
    assert.equal(nodes.handle.listenerCount('pointerdown'), 1);
    assert.equal(nodes.bar.listenerCount('pointerdown'), 1);

    // Abrir -> estado open, listeners de drag permanecem anexados ao entrar em 'dragging'
    tb.show();
    tb = renderTopBar(true, nodes);
    assert.equal(tb.open, true);
    assert.equal(tb.settled, true);
    realMotions.at(-1).setState('dragging');
    tb = renderTopBar(true, nodes);
    assert.equal(nodes.bar.listenerCount('pointerdown'), 1, 'mudança de state para dragging não pode desmontar listeners do usePanelDrag');

    // Resize Mobile -> Desktop (enabled = false, refs desmontadas): destrói motion, limpa listeners e fecha estado
    tb = renderTopBar(false, { bar: null, handle: null, bubble: null, ring: null });
    assert.equal(destroyed, 1);
    assert.equal(nodes.handle.listenerCount('pointerdown'), 0);
    assert.equal(nodes.bar.listenerCount('pointerdown'), 0);
    assert.equal(tb.open, false);
    assert.equal(tb.settled, false);

    // Resize Desktop -> Mobile novamente: reinicializa perfeitamente
    const nodes2 = { bar: makeNode(), handle: makeNode(), bubble: makeNode(), ring: makeNode() };
    tb = renderTopBar(true, nodes2);
    assert.equal(created, 2);
    assert.equal(nodes2.handle.listenerCount('pointerdown'), 1);
    assert.equal(nodes2.bar.listenerCount('pointerdown'), 1);
  } finally {
    delete globalThis.__mcHooks;
    delete globalThis.__mcDrawer;
    delete globalThis.__mcTopBar;
    globalThis.requestAnimationFrame = originalRAF;
    globalThis.cancelAnimationFrame = originalCAF;
    if (originalMatchMedia) {
      globalThis.matchMedia = originalMatchMedia;
    } else {
      delete globalThis.matchMedia;
    }
  }
});
