import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';

test('v5.0.2 Fix 1 (Eye Care): applyEyeCare pula setProperty redundante e scheduleEyeCare coalesca via rAF', async () => {
  const writes = [];
  const vars = {};
  const registry = {};
  const docEl = {
    style: {
      setProperty(k, v) {
        writes.push([k, v]);
        vars[k] = v;
      },
    },
  };
  const origDoc = globalThis.document;
  const origWin = globalThis.window;
  const origLS = globalThis.localStorage;
  const origRAF = globalThis.requestAnimationFrame;
  const origCAF = globalThis.cancelAnimationFrame;

  const rafQueue = [];
  let rafId = 1;
  globalThis.requestAnimationFrame = (cb) => {
    const id = rafId++;
    rafQueue.push({ id, cb });
    return id;
  };
  globalThis.cancelAnimationFrame = (id) => {
    const idx = rafQueue.findIndex((entry) => entry.id === id);
    if (idx >= 0) rafQueue.splice(idx, 1);
  };
  globalThis.document = {
    readyState: 'complete',
    documentElement: docEl,
    getElementById: (id) => registry[id] || null,
    createElement: () => {
      const el = { style: {}, setAttribute() {}, remove() { delete registry[this.id]; } };
      return new Proxy(el, { set(t, k, v) { t[k] = v; if (k === 'id') registry[v] = t; return true; } });
    },
    body: { appendChild: () => {} },
    addEventListener() {},
  };
  globalThis.localStorage = { getItem: () => null, setItem: () => {} };
  globalThis.window = {};

  try {
    const mod = await import('../client/src/eyecare.js?v502test=' + Date.now());
    const { applyEyeCare, scheduleEyeCare, flushEyeCare, resetEyeCareCache } = mod;
    resetEyeCareCache();
    writes.length = 0;

    // Primeira aplicação grava todas as variáveis CSS
    applyEyeCare({ preset: 'neutro', brightness: 100, blue: 0, paper: 0 });
    assert.equal(writes.length, 11);

    // Alterar apenas textura de papel não deve tocar em nenhuma variável :root
    writes.length = 0;
    applyEyeCare({ preset: 'neutro', brightness: 100, blue: 0, paper: 40 });
    assert.equal(writes.length, 0, 'paper drag não pode invalidar variáveis :root');
    assert.equal(registry['mc-paper'].style.display, 'block');

    // Alterar apenas brilho não deve reescrever tint factors (--mc-tr/tg/tb, --mc-white-rgb)
    writes.length = 0;
    applyEyeCare({ preset: 'neutro', brightness: 80, blue: 0, paper: 40 });
    const touchedKeys = writes.map(([k]) => k);
    assert.ok(!touchedKeys.includes('--mc-tr'));
    assert.ok(!touchedKeys.includes('--mc-tg'));
    assert.ok(!touchedKeys.includes('--mc-tb'));
    assert.ok(!touchedKeys.includes('--mc-white-rgb'));
    assert.ok(touchedKeys.includes('--mc-text'));

    // scheduleEyeCare coalesca múltiplos eventos no mesmo frame para 1 único applyEyeCare
    writes.length = 0;
    scheduleEyeCare({ preset: 'neutro', brightness: 75, blue: 10, paper: 40 });
    scheduleEyeCare({ preset: 'neutro', brightness: 70, blue: 20, paper: 40 });
    scheduleEyeCare({ preset: 'neutro', brightness: 65, blue: 30, paper: 40 });
    assert.equal(rafQueue.length, 1, 'múltiplos arrastos no mesmo frame devem agendar 1 único rAF');
    assert.equal(writes.length, 0, 'nada deve ser aplicado síncrono antes do rAF');

    const frame = rafQueue.shift();
    frame.cb(16);
    assert.equal(vars['--mc-tb'], String(mod.blueTint(30).b), 'deve aplicar o último valor do frame');

    // flushEyeCare aplica imediatamente ao soltar o slider
    scheduleEyeCare({ preset: 'neutro', brightness: 90, blue: 0, paper: 0 });
    assert.equal(rafQueue.length, 1);
    flushEyeCare();
    assert.equal(rafQueue.length, 0);
    assert.equal(vars['--mc-tb'], '1');
    assert.equal(registry['mc-paper'].style.display, 'none');

    // HomeDrawer e GlobalSettings usam EyeCareControls isolado (sem setEye/saveEyeCare por pixel no pai)
    const [homeSrc, globalSrc] = await Promise.all([
      fs.readFile(new URL('../client/src/components/HomeDrawer.jsx', import.meta.url), 'utf8'),
      fs.readFile(new URL('../client/src/components/GlobalSettings.jsx', import.meta.url), 'utf8'),
    ]);
    assert.match(homeSrc, /export function EyeCareControls/);
    assert.match(homeSrc, /scheduleEyeCare\(next\)/);
    assert.match(globalSrc, /<EyeCareControls\s+initial=\{eye\}\s+onCommit=\{setEye\}\s+showHints\s*\/>/);
    assert.doesNotMatch(globalSrc, /function changeEye\(/);
  } finally {
    globalThis.document = origDoc;
    globalThis.window = origWin;
    globalThis.localStorage = origLS;
    globalThis.requestAnimationFrame = origRAF;
    globalThis.cancelAnimationFrame = origCAF;
  }
});

test('v5.0.2 Fix 2 (Chat open): nav.js ignora popstate atrasado após abrir novo chat e press-feedback evita NaN/calc()', async () => {
  const listeners = [];
  const delayed = [];
  const fake = {
    entries: [{ state: null }],
    index: 0,
    get state() { return this.entries[this.index].state; },
    pushState(state) {
      this.entries.splice(this.index + 1);
      this.entries.push({ state });
      this.index++;
    },
    replaceState(state) { this.entries[this.index].state = state; },
    go(n) {
      const target = this.index + n;
      delayed.push(() => {
        if (target < 0 || target >= this.entries.length) return;
        this.index = target;
        for (const fn of listeners) fn({ state: this.state });
      });
    },
  };
  const origWin = globalThis.window;
  const origHist = globalThis.history;
  globalThis.window = { addEventListener: (type, fn) => type === 'popstate' && listeners.push(fn) };
  globalThis.history = fake;

  try {
    const { openLayer, closeTopLayer, layerCount } = await import('../client/src/nav.js?v502nav=' + Date.now());
    const log = [];
    // Abre Chat A, fecha (dispara go(-1) assíncrono), e abre Chat B antes do popstate atrasado chegar
    openLayer(() => log.push('chatA-closed'));
    assert.equal(layerCount(), 1);
    closeTopLayer();
    assert.deepEqual(log, ['chatA-closed']);
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(delayed.length, 1, 'history.go(-1) está em voo');

    // Usuário toca no Chat B antes do WebView entregar o popstate antigo
    openLayer(() => log.push('chatB-closed'));
    assert.equal(layerCount(), 1);

    // popstate antigo chega atrasado com target 0 — NÃO pode fechar o Chat B!
    delayed.shift()();
    assert.equal(layerCount(), 1, 'popstate atrasado não deve fechar o Chat B recém-aberto');
    assert.deepEqual(log, ['chatA-closed']);
    assert.equal(fake.index, 1, 'histórico deve continuar sincronizado com o Chat B aberto');

    // Voltar subsequente fecha o Chat B normalmente e aguarda o timer de goBack antes de restaurar globalThis.history
    closeTopLayer();
    assert.deepEqual(log, ['chatA-closed', 'chatB-closed']);
    assert.equal(layerCount(), 0);
    await new Promise((r) => setTimeout(r, 15));
  } finally {
    globalThis.window = origWin;
    globalThis.history = origHist;
  }

  // press-feedback: computeExpandFrames nunca produz NaN/Infinity nem usa calc(var(--mc-*)) por keyframe
  const { computeExpandFrames } = await import('../client/src/press-feedback.js');
  const frames = computeExpandFrames({ left: 10, top: 62, width: 0, height: 0 }, { width: 390, height: 844 }, 20, { r: 1, g: 0.85, b: 0.7 });
  assert.ok(frames.length > 10);
  for (const f of frames) {
    assert.doesNotMatch(f.transform, /NaN|Infinity/);
    assert.doesNotMatch(f.borderRadius, /NaN|Infinity/);
    assert.doesNotMatch(f.boxShadow, /calc\(|var\(--mc-/);
  }
  assert.match(frames[0].transform, /^translate3d\(/);
});

test('v5.0.2 Fix 3 (Fullscreen QR Scanner): helpers de zoom/recorte e contrato de câmera em tela cheia', async () => {
  const src = await fs.readFile(new URL('../client/src/components/QrScannerModal.jsx', import.meta.url), 'utf8');
  assert.match(src, /fixed inset-0 z-\[90\] flex flex-col bg-black/);
  assert.match(src, /import\s*\{\s*createPortal\s*\}\s*from\s*'react-dom'/);
  assert.match(src, /createPortal\(modal,\s*document\.body\)/);
  assert.match(src, /object-cover/);
  assert.match(src, /width:\s*\{\s*ideal:\s*1920\s*\}/);
  assert.match(src, /height:\s*\{\s*ideal:\s*1080\s*\}/);
  assert.match(src, /focusMode/);
  assert.match(src, /getCapabilities/);
  assert.match(src, /applyConstraints/);
  assert.match(src, /detectCroppedReticle/);
  assert.match(src, /track\.stop\(\)/);
  assert.match(src, /pagehide/);
  assert.match(src, /visibilitychange/);

  // Extrai e executa os helpers puros de zoom e recorte do retículo
  const helperCode = src
    .slice(src.indexOf('const PREFERRED_ZOOMS'), src.indexOf('export default function QrScannerModal'))
    .replaceAll('export function', 'function');
  const mod = await import('data:text/javascript,' + encodeURIComponent(`${helperCode}\nexport { chooseDefaultZoom, computeZoomOptions, computeReticleCrop };`));

  assert.equal(mod.chooseDefaultZoom(null), 1);
  assert.equal(mod.chooseDefaultZoom({ min: 1, max: 1 }), 1);
  assert.equal(mod.chooseDefaultZoom({ min: 1, max: 4 }), 1.8);
  assert.equal(mod.chooseDefaultZoom({ min: 1, max: 1.5 }), 1.5);
  assert.equal(mod.chooseDefaultZoom({ min: 2, max: 5 }), 2);

  assert.deepEqual(mod.computeZoomOptions(null), [1, 1.8, 2.5]);
  assert.deepEqual(mod.computeZoomOptions({ min: 1, max: 2 }), [1, 1.8, 2]);

  const crop1 = mod.computeReticleCrop(1920, 1080, 1, 390, 844, 250);
  const crop2 = mod.computeReticleCrop(1920, 1080, 2, 390, 844, 250);
  assert.ok(crop2.sw < crop1.sw && crop2.sh < crop1.sh, 'zoom digital maior deve recortar uma área menor e mais próxima');
  assert.ok(crop2.sx > crop1.sx && crop2.sy > crop1.sy, 'recorte deve permanecer centralizado');
  assert.ok(crop2.dw >= 256 && crop2.dw <= 640);
});

test('v5.0.2 Fix 4 (Persona menu): sem espaço vazio gigante (sem full) e sem backdrop-filter durante teclado', async () => {
  const [personaSrc, drawerCss] = await Promise.all([
    fs.readFile(new URL('../client/src/components/PersonaManager.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/drawer.css', import.meta.url), 'utf8'),
  ]);
  assert.doesNotMatch(personaSrc, /<Sheet[^>]*\bfull\b/, 'EditPersona não pode forçar height: 92% deixando espaço vazio gigante');
  assert.match(personaSrc, /mc-control-sheet mc-persona-sheet/);
  assert.match(personaSrc, /rows=\{10\}/);
  assert.match(personaSrc, /min-h-\[220px\]/);
  assert.match(drawerCss, /\.mc-sheet\.mc-persona-sheet[\s\S]*backdrop-filter:\s*none/);
  assert.match(drawerCss, /\.mc-sheet:focus-within[\s\S]*backdrop-filter:\s*none/);
});

test('v5.0.2 #72 (Plum Wine polish) & version bump 5.0.2', async () => {
  const [lossModal, modelMgr, rootPkg, clientPkg] = await Promise.all([
    fs.readFile(new URL('../client/src/components/ConnectionLossModal.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/src/components/ModelManager.jsx', import.meta.url), 'utf8'),
    fs.readFile(new URL('../package.json', import.meta.url), 'utf8'),
    fs.readFile(new URL('../client/package.json', import.meta.url), 'utf8'),
  ]);
  assert.doesNotMatch(lossModal, /purple-|violet-|indigo-|#7c3aed|#9061f9|124,\s*58,\s*237|167,\s*139,\s*250/i);
  assert.doesNotMatch(modelMgr, /purple-|violet-|indigo-|#7c3aed|#9061f9|124,\s*58,\s*237|167,\s*139,\s*250/i);
  const rootVer = JSON.parse(rootPkg).version;
  const clientVer = JSON.parse(clientPkg).version;
  assert.match(rootVer, /^5\.0\.\d+$/);
  assert.equal(clientVer, rootVer);
});
