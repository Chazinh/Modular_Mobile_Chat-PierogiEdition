import React, { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  ChevronRight, ChevronLeft, Trash2, MessageSquarePlus, Upload, Download, Check, Users,
  SlidersHorizontal, Smartphone, Type, Eye, Sparkles, Languages, RotateCcw, Database, X
} from 'lucide-react';
import { useConfirm } from './ConfirmProvider.jsx';
import { tr, useLanguage, setLanguage, currentLanguage } from '../i18n.js';
import { api, config, isNative } from '../api.js';
import { useLayer } from '../nav.js';
import { PRESETS, applyEyeCare, loadEyeCare, saveEyeCare, colorsFor } from '../eyecare.js';
import { APP_ICONS, getSelectedAppIcon, applyAppIcon, initAppIcon } from '../app-icon.js';
import { PanelMotion, attachMotion, detachMotion } from '../drawer-motion.js';
import { usePanelDrag } from '../gestures.js';
import StyleForm from './StyleForm.jsx';
import ChoiceField from './ChoiceField.jsx';
import ColorField from './ColorField.jsx';
import PersonaManager from './PersonaManager.jsx';
import HostingPanel from './HostingPanel.jsx';
import TrashPanel from './TrashPanel.jsx';
import { loadPcHostMeta } from '../hosting-pairing.js';
import { StairList, GroupRow, Row, SubPage, Switch } from './SettingsDrawer.jsx';
import '../drawer.css';

const LocalHostSettings = lazy(() => import('./LocalHostSettings.jsx'));
const ModelManager = lazy(() => import('./ModelManager.jsx'));

export default function HomeDrawer({ hostStatus, fontSize, onFontSize, onClose, onCreate, onChanged, onResetServer }) {
  const confirm = useConfirm();
  const language = useLanguage();
  const [page, setPage] = useState(null); // null | style | reading | eye | lang | icon | pairing | backup | trash | models
  const [gs, setGs] = useState(() => api.peekGlobalSettings());
  const [eye, setEye] = useState(loadEyeCare);
  const [appIcon, setAppIcon] = useState(getSelectedAppIcon);
  const [iconMsg, setIconMsg] = useState('');
  const [personasOpen, setPersonasOpen] = useState(false);
  const [localHostOpen, setLocalHostOpen] = useState(false);
  const [trashDays, setTrashDays] = useState(30);
  const [msg, setMsg] = useState('');
  const fileRef = useRef(null);

  const rootRef = useRef(null);
  const panelRef = useRef(null);
  const scrimRef = useRef(null);
  const motionRef = useRef(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useLayoutEffect(() => {
    const panel = panelRef.current;
    const motion = new PanelMotion({
      panel,
      scrim: scrimRef.current,
      axis: 'x',
      closed: panel.offsetWidth + 24,
      onClosed: () => onCloseRef.current(),
      stagger: () => panel.querySelector('.mc-elastic-wrapper')?.children,
    });
    motionRef.current = motion;
    if (!attachMotion(motion)) motion.open();
    return () => {
      detachMotion(motion);
      motion.destroy();
      motionRef.current = null;
    };
  }, []);
  useLayoutEffect(() => {
    motionRef.current?.stagger?.release();
  }, [page]);

  const close = () => (motionRef.current ? motionRef.current.close() : onClose());
  usePanelDrag(rootRef, motionRef, { axis: 'x', enabled: !personasOpen && !localHostOpen });
  useLayer(page !== null, () => setPage(null));

  useEffect(() => {
    initAppIcon().then(setAppIcon).catch(() => {});
    if (!api.peekGlobalSettings()) {
      api.globalSettingsCached().then((r) => setGs(r.settings)).catch(() => {});
    }
  }, []);

  async function handleCreate() {
    if (!await confirm(tr("Deseja criar uma nova conversa?"))) return;
    close();
    onCreate();
  }

  function changeEye(patch) {
    const next = { ...eye, ...patch };
    setEye(next);
    saveEyeCare(next);
    applyEyeCare(next);
  }

  async function changeAppIcon(id) {
    setAppIcon(id);
    setIconMsg('');
    try {
      const r = await applyAppIcon(id);
      setAppIcon(r.id);
      if (r.pending) setIconMsg(tr("Pronto. O ícone da tela inicial muda assim que você sair do app (pode levar alguns segundos no lançador)."));
    } catch (e) {
      setIconMsg(tr("Não foi possível trocar o ícone: {0}", [e.message || e]));
    }
  }

  async function runAction(fn, ok) {
    setMsg('');
    try {
      const r = await fn();
      if (ok) setMsg(typeof ok === 'function' ? ok(r) : ok);
      onChanged?.();
      return r;
    } catch (e) {
      setMsg(e.message);
    }
  }

  async function exportAll() {
    const data = await api.exportAll();
    const blob = new Blob([JSON.stringify(data)], { type: 'application/json' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = 'modularchat-backup.json';
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 5000);
  }

  const eyePreview = colorsFor(eye);

  return (
    <div ref={rootRef} className="mc-drawer">
      <div ref={scrimRef} className="mc-scrim" onClick={close} />
      <div ref={panelRef} className="mc-drawer-panel">
        {page === null && (
          <div className="mc-drawer-main-scroller min-h-0 flex-1 overflow-y-auto">
            <StairList className="min-h-full">
              {/* Bloco 1: Cabeçalho compacto + Novo Chat */}
              <div className="mb-2 flex items-center gap-2">
                <button
                  onClick={handleCreate}
                  className="mc-bubble mc-glass-accent flex h-[46px] flex-1 items-center justify-center gap-2 overflow-hidden rounded-full text-[14.5px] font-semibold"
                >
                  <MessageSquarePlus size={18} />{tr(" Novo Chat")}
                </button>
                <button
                  type="button"
                  onClick={close}
                  aria-label={tr("Fechar")}
                  className="mc-bubble flex h-[46px] w-[46px] shrink-0 items-center justify-center rounded-full text-textMuted hover:text-white"
                >
                  <X size={18} />
                </button>
              </div>

              {/* Bloco 2: Estilo e Leitura */}
              <div className="mc-bubble mc-drawer-group">
                <GroupRow
                  lead={<SlidersHorizontal size={16} />}
                  label={tr("Estilo e limites (global)")}
                  value={gs ? tr('{0}% falas · {1} car.', [gs.dialoguePct, Number(gs.botChars).toLocaleString(currentLanguage())]) : '—'}
                  onClick={() => setPage('style')}
                />
                <GroupRow
                  lead={<Type size={16} />}
                  label={tr("Leitura")}
                  value={`${fontSize}px`}
                  onClick={() => setPage('reading')}
                />
                <GroupRow
                  lead={<Eye size={16} />}
                  label={tr("Proteção ocular")}
                  value={eye.preset === 'custom' ? tr('personalizada') : tr(PRESETS[eye.preset]?.label || 'neutro')}
                  onClick={() => setPage('eye')}
                />
                <GroupRow
                  lead={<Languages size={16} />}
                  label={tr("Idioma")}
                  value={language === 'pt-BR' ? 'Português' : 'English'}
                  onClick={() => setPage('lang')}
                />
                <GroupRow
                  lead={<Sparkles size={16} />}
                  label={tr("Ícone do aplicativo")}
                  value={APP_ICONS.find(i => i.id === appIcon)?.name || 'Pierogi'}
                  onClick={() => setPage('icon')}
                />
              </div>

              {/* Bloco 3: Perfis e Modelos */}
              <div className="mc-bubble mc-drawer-group">
                <GroupRow
                  lead={<Users size={16} />}
                  label={tr("Perfis de persona")}
                  value={tr("gerenciar")}
                  onClick={() => setPersonasOpen(true)}
                />
                {(isNative() || config.embeddedReady || config.kind === 'local' || import.meta.env.DEV) && (
                  <GroupRow
                    lead={<Download size={16} />}
                    label={tr("Modelos de IA")}
                    value={tr("opcional · Hugging Face")}
                    onClick={() => setPage('models')}
                  />
                )}
              </div>

              {/* Bloco 4: Conexão e Host */}
              <div className="mc-bubble mc-drawer-group">
                <GroupRow
                  lead={<Smartphone size={16} />}
                  label={tr("Hospedagem e Pareamento")}
                  value={config.kind === 'pc'
                    ? (loadPcHostMeta()?.name || tr('Conectado ao PC'))
                    : (config.connection.local || config.connection.remote ? tr('Modo offline') : tr('Configurar'))}
                  onClick={() => setPage('pairing')}
                />
                {isNative() && config.embeddedReady && (
                  <GroupRow
                    lead={<Smartphone size={16} />}
                    label={tr("Host Android")}
                    value={tr("provedores e memória")}
                    onClick={() => setLocalHostOpen(true)}
                  />
                )}
              </div>

              {/* Bloco 5: Backup e Lixeira */}
              <div className="mc-bubble mc-drawer-group">
                <GroupRow
                  lead={<Database size={16} />}
                  label={tr("Backup e exportação")}
                  value={tr("salvar ou importar")}
                  onClick={() => setPage('backup')}
                />
                <GroupRow
                  lead={<RotateCcw size={16} />}
                  label={tr("Lixeira")}
                  value={tr("recuperar conversas")}
                  onClick={() => setPage('trash')}
                />
              </div>

              {hostStatus && <div className="my-2">{hostStatus}</div>}
            </StairList>
          </div>
        )}

        {page === 'style' && (
          <SubPage title={tr("Estilo e limites (global)")} onBack={() => setPage(null)}>
            <StyleForm onChange={setGs} />
          </SubPage>
        )}

        {page === 'reading' && (
          <SubPage title={tr("Leitura")} onBack={() => setPage(null)}>
            <div className="mc-bubble space-y-4 rounded-[26px] p-4 text-sm">
              <div className="flex items-center justify-between">
                <span>{tr("Tamanho da letra")}</span>
                <span className="font-mono text-accentPurpleLight">{fontSize}px</span>
              </div>
              <input
                type="range" min="14" max="22" step="1"
                value={fontSize}
                onChange={(e) => onFontSize(Number(e.target.value))}
                className="w-full accent-accentPurple"
              />
              <p className="mc-read rounded-xl bg-composer p-3 text-sm">
                <em className="mc-action">{tr('*Sobre a porta, as letras escuras parecem arder.*')}</em><br />
                <span className="mc-name">Dante:</span> Lasciate ogne speranza, voi ch’intrate.
              </p>
            </div>
          </SubPage>
        )}

        {page === 'eye' && (
          <SubPage title={tr("Proteção ocular")} onBack={() => setPage(null)}>
            <div className="mc-bubble space-y-4 rounded-[26px] p-4 text-sm">
              <label className="block">
                <span className="flex items-center justify-between">
                  <span>{tr("Brilho das letras")}</span>
                  <span className="font-mono text-accentPurpleLight">{eye.brightness}%</span>
                </span>
                <input
                  type="range" min="50" max="100" step="1"
                  value={eye.brightness}
                  onChange={(e) => changeEye({ brightness: Number(e.target.value) })}
                  className="w-full accent-accentPurple"
                />
              </label>

              <div>
                <p className="mb-1.5 text-sm">{tr("Cor das letras")}</p>
                <div className="flex flex-wrap gap-2">
                  {Object.entries(PRESETS).map(([id, p]) => (
                    <button
                      key={id}
                      onClick={() => changeEye({ preset: id })}
                      aria-pressed={eye.preset === id}
                      className={`flex items-center gap-2 rounded-full px-3 py-1.5 text-sm ${eye.preset === id ? 'bg-accentPurple/30 ring-1 ring-accentPurpleLight' : 'bg-composer'}`}
                    >
                      <span className="h-3.5 w-3.5 rounded-full border border-white/20" style={{ background: p.text }} />
                      {tr(p.label)}
                    </button>
                  ))}
                  <ColorField value={eye.custom} active={eye.preset === 'custom'} onChange={custom => changeEye({ preset: 'custom', custom })} />
                </div>
              </div>

              <label className="block">
                <span className="flex items-center justify-between">
                  <span>{tr("Filtro de luz azul")}</span>
                  <span className="font-mono text-accentPurpleLight">{eye.blue}%</span>
                </span>
                <input
                  type="range" min="0" max="60" step="1"
                  value={eye.blue}
                  onChange={(e) => changeEye({ blue: Number(e.target.value) })}
                  className="w-full accent-accentPurple"
                />
              </label>

              <label className="block">
                <span className="flex items-center justify-between">
                  <span>{tr("Textura de papel")}</span>
                  <span className="font-mono text-accentPurpleLight">{eye.paper}%</span>
                </span>
                <input
                  type="range" min="0" max="100" step="1"
                  value={eye.paper}
                  onChange={(e) => changeEye({ paper: Number(e.target.value) })}
                  className="w-full accent-accentPurple"
                />
              </label>

              <p className="mc-read rounded-xl bg-composer p-3" style={{ color: eyePreview.text }}>
                <em style={{ color: eyePreview.action }}>{tr('*Sobre a porta, as letras escuras parecem arder.*')}</em><br />
                <span style={{ color: eyePreview.name, fontWeight: 600 }}>Dante:</span> Lasciate ogne speranza, voi ch’intrate.
              </p>

              <button
                onClick={() => changeEye({ preset: 'neutro', custom: '#e7e7ea', brightness: 100, blue: 0, paper: 0 })}
                className="rounded-full bg-composer px-4 py-2 text-sm"
              >
                {tr("Restaurar padrão")}
              </button>
            </div>
          </SubPage>
        )}

        {page === 'lang' && (
          <SubPage title={tr("Idioma")} onBack={() => setPage(null)}>
            <div className="mc-bubble space-y-3 rounded-[26px] p-4 text-sm">
              <ChoiceField
                variant="dropdown"
                label={tr('Idioma da interface')}
                value={language}
                onChange={setLanguage}
                options={[{ value: 'pt-BR', label: 'Português (Brasil)', lang: 'pt-BR' }, { value: 'en', label: 'English', lang: 'en' }]}
              />
              <p className="text-xs text-textMuted">{tr('A escolha fica salva neste aparelho ou navegador. Não muda o idioma das conversas nem das respostas do modelo.')}</p>
            </div>
          </SubPage>
        )}

        {page === 'icon' && (
          <SubPage title={tr("Ícone do aplicativo")} onBack={() => setPage(null)}>
            <div className="mc-bubble rounded-[26px] p-4">
              <div className="grid grid-cols-2 gap-3 pt-1">
                {APP_ICONS.map((ic) => {
                  const active = appIcon === ic.id;
                  return (
                    <button
                      key={ic.id}
                      type="button"
                      onClick={() => changeAppIcon(ic.id)}
                      aria-pressed={active}
                      className="mc-bubble flex flex-col items-center gap-2.5 rounded-[26px] px-3 pb-3 pt-4 text-center"
                    >
                      <img src={ic.tile} alt="" className="h-[76px] w-[76px] drop-shadow-[0_8px_14px_rgba(4,3,20,.65)]" />
                      <span className="min-w-0 w-full">
                        <span className="block truncate text-[13px] font-semibold">{ic.name}</span>
                        <span className="block truncate text-[11px] text-textMuted">{active ? tr("Em uso") : tr(ic.subtitle)}</span>
                      </span>
                    </button>
                  );
                })}
              </div>
              {iconMsg && <p className="mt-3 text-xs text-textMuted">{tr(iconMsg)}</p>}
            </div>
          </SubPage>
        )}

        {page === 'pairing' && (
          <SubPage title={tr("Hospedagem e Pareamento")} onBack={() => setPage(null)}>
            <div className="mc-bubble space-y-3 rounded-[26px] p-4 text-sm">
              <HostingPanel
                onResetServer={onResetServer}
                onChanged={onChanged}
                onCloseParent={close}
              />
            </div>
          </SubPage>
        )}

        {page === 'backup' && (
          <SubPage title={tr("Backup e exportação")} onBack={() => setPage(null)}>
            <div className="mc-bubble space-y-3 rounded-[26px] p-4 text-sm">
              <div className="flex flex-wrap gap-2">
                <button onClick={() => runAction(api.backup, (r) => tr("Cópia do banco salva no servidor ativo: {0}", [r.file]))} className="flex items-center gap-2 rounded-full bg-composer px-4 py-2.5 text-sm"><Database size={16} />{tr("Backup no servidor ativo")}</button>
                <button onClick={() => runAction(exportAll, tr("Exportação baixada."))} className="flex items-center gap-2 rounded-full bg-composer px-4 py-2.5 text-sm"><Download size={16} />{tr(" Exportar tudo")}</button>
                <button onClick={() => fileRef.current?.click()} className="flex items-center gap-2 rounded-full bg-composer px-4 py-2.5 text-sm"><Upload size={16} />{tr(" Importar")}</button>
                <input
                  ref={fileRef} type="file" accept="application/json,.json" className="hidden"
                  onChange={(e) => {
                    const f = e.target.files?.[0];
                    e.target.value = '';
                    if (f) runAction(async () => api.importData(JSON.parse(await f.text())), (r) => tr("{0} conversa(s) importada(s){1}.", [r.imported.length, r.errors.length ? tr(", {0} com erro", [r.errors.length]) : '']));
                  }}
                />
              </div>
              {msg && <p className="text-xs text-accentPurpleLight">{msg}</p>}
            </div>
          </SubPage>
        )}

        {page === 'trash' && (
          <SubPage
            title={tr("Lixeira ({0} dias)", [trashDays])}
            onBack={() => setPage(null)}
          >
            <TrashPanel
              onChanged={onChanged}
              onDaysChange={setTrashDays}
              onGoToMain={close}
            />
          </SubPage>
        )}

        {page === 'models' && (
          <SubPage title={tr("Modelos de IA")} onBack={() => setPage(null)}>
            <Suspense fallback={<div className="p-4 text-center text-xs text-textMuted">{tr("Carregando modelos…")}</div>}>
              <ModelManager onClose={() => setPage(null)} />
            </Suspense>
          </SubPage>
        )}

        {personasOpen && (
          <PersonaManager
            onClose={() => setPersonasOpen(false)}
            onChosen={() => setPersonasOpen(false)}
          />
        )}

        {localHostOpen && (
          <Suspense fallback={null}>
            <LocalHostSettings onClose={() => setLocalHostOpen(false)} />
          </Suspense>
        )}
      </div>
    </div>
  );
}
