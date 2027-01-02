import { useConfirm } from './ConfirmProvider.jsx';
import { tr, useLanguage, currentLanguage } from '../i18n.js';
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronRight, ChevronLeft, Trash2, MessageSquarePlus, Upload, Check, Users, Camera, Copy, Cpu, UserRound, Pencil, FileText, Layers, SlidersHorizontal, History, Sparkles, X } from 'lucide-react';
import { api, publicPresets, mergeWithDefaults } from '../api.js';
import { DEFAULT_PRESETS } from '../default-presets.js';
import { notifyProviderCatalog } from '../provider-catalog.js';
import { useLayer } from '../nav.js';
import { Avatar } from '../ui.jsx';
import { clampPreferredPairs, createDebouncedSaver } from '../ui-helpers.js';
import {
  hasValidGlobalSettings,
  loadGlobalSettingsSummary,
  peekDisplayGlobalSettings,
  subscribeGlobalSettings,
} from '../style-settings.js';
import AvatarCropModal from './AvatarCropModal.jsx';
import FullscreenNotepadModal from './FullscreenNotepadModal.jsx';
import StyleForm from './StyleForm.jsx';
import PersonaManager from './PersonaManager.jsx';
import { usePanelDrag } from '../gestures.js';
import { PanelMotion, attachMotion, detachMotion } from '../drawer-motion.js';
import '../drawer.css';

// The menu items arrive in a staircase (drawer-motion.js): the chain writes transform/opacity on each item every
// frame. Written on the glass bubbles themselves, every write re-resolved the heavy styles of the bubble AND of its
// ::before/::after (gradients and shadows full of var()/calc(): ~70 us per element, ~70 elements per frame = ~4 ms of
// style recalculation on every frame of the animation). Each item sits in a plain box instead, so the per-frame
// writes land on elements with a trivial style and the bubbles are never restyled while they slide.
function stairItems(children, prefix = '') {
  const out = [];
  React.Children.toArray(children).forEach((child) => {
    if (React.isValidElement(child) && child.type === React.Fragment) out.push(...stairItems(child.props.children, `${prefix}${child.key}/`));
    else out.push(<div key={`${prefix}${child?.key ?? out.length}`} className="mc-stair">{child}</div>);
  });
  return out;
}
export function StairList({ className = '', children }) {
  return <div className={`mc-elastic-wrapper ${className}`}>{stairItems(children)}</div>;
}

export function isReasoningModel(preset) {
  if (!preset) return false;
  if (preset.id === 'mobile-local' || preset.id === 'generic' || preset.family === 'local') return false;
  return Boolean((Array.isArray(preset.efforts) && preset.efforts.length > 0) || (preset.thinking && preset.thinking !== 'none'));
}

export function showEffortSelector(preset) {
  return Array.isArray(preset?.efforts) && preset.efforts.length > 1;
}

// Side drawer with the conversation settings.
export default function SettingsDrawer({ chat, presets, busy, onClose, onSaved, onHistoryCleared, onOpenCast, onCreate, onOpenChat, onDeleted }) {
  const confirm = useConfirm();
  useLanguage();
  const [page, setPage] = useState(null); // null | model | name | persona | prompt | history | context | style
  const [gs, setGs] = useState(() => peekDisplayGlobalSettings()); // global settings (summary on the "Style and limits" row)
  const [temp, setTemp] = useState(chat.temperature ?? 0.8);
  const [pairs, setPairs] = useState(() => chat.settings?.context?.preferredPairs ?? 15);
  const [error, setError] = useState('');
  const [thinkingSaving, setThinkingSaving] = useState(false);
  const [personaOpen, setPersonaOpen] = useState(false);
  const [cropFile, setCropFile] = useState(null);
  const fileRef = useRef(null);
  const chatRef = useRef(chat);
  chatRef.current = chat;
  const saveRef = useRef(null);
  const tempSaverRef = useRef(null);
  if (!tempSaverRef.current) {
    tempSaverRef.current = createDebouncedSaver((value) => {
      saveRef.current?.({ temperature: value });
    }, 400);
  }
  const pairsSaverRef = useRef(null);
  if (!pairsSaverRef.current) {
    pairsSaverRef.current = createDebouncedSaver((value) => {
      const c = chatRef.current;
      saveRef.current?.({ settings: { context: { ...(c.settings?.context || {}), preferredPairs: value } } });
    }, 400);
  }
  const rootRef = useRef(null);
  const panelRef = useRef(null);
  const scrimRef = useRef(null);
  const motionRef = useRef(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  // The panel is moved directly in the DOM (spring, rubber band, deformation): see drawer-motion.js.
  useLayoutEffect(() => {
    const panel = panelRef.current;
    // stagger: the bubbles of the current page arrive in a staircase, top to bottom, following the panel's progress
    const motion = new PanelMotion({
      panel,
      scrim: scrimRef.current,
      axis: 'x',
      closed: panel.offsetWidth + 24,
      onClosed: () => onCloseRef.current(),
      stagger: () => panel.querySelector('.mc-elastic-wrapper')?.children,
    });
    motionRef.current = motion;
    // if the finger was already pulling from the edge, the panel takes over the drag; otherwise it springs open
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

  const close = () => {
    flushPendingSaves();
    if (motionRef.current) motionRef.current.close();
    else onClose();
  };
  usePanelDrag(rootRef, motionRef, { axis: 'x', enabled: !personaOpen && !cropFile });

  useLayer(page !== null, () => {
    flushPendingSaves();
    setPage(null);
  });

  const effectivePresets = presets?.presets?.length ? presets : mergeWithDefaults(publicPresets(presets)) || publicPresets(DEFAULT_PRESETS);
  const preset = effectivePresets?.presets?.find((p) => p.id === chat.presetId)
    || effectivePresets?.presets?.find((p) => p.groupRoute && p.groupRoute === chat.routeId)
    || effectivePresets?.presets?.find((p) => p.routes?.some((r) => r.id === chat.routeId));
  const thinkingOn = chat.thinkingEnabled ?? chat.settings?.thinkingEnabled !== false;

  async function save(patch) {
    setError('');
    try {
      const updated = await api.updateChat(chatRef.current.id, patch);
      onSaved(updated);
      return updated;
    } catch (e) {
      setError(e.message);
      return null;
    }
  }
  saveRef.current = save;

  function flushPairs() {
    pairsSaverRef.current.flush();
  }

  function flushPendingSaves() {
    pairsSaverRef.current.flush();
    tempSaverRef.current.flush();
  }

  function changeTemp(v) {
    setTemp(v);
    tempSaverRef.current.schedule(v);
  }

  function changePairs(v) {
    const next = clampPreferredPairs(v);
    setPairs(next);
    pairsSaverRef.current.schedule(next);
  }

  useEffect(() => {
    if (!pairsSaverRef.current.isDirty()) setPairs(chat.settings?.context?.preferredPairs ?? 15);
  }, [chat.id, chat.settings?.context?.preferredPairs]);

  useEffect(() => {
    if (!tempSaverRef.current.isDirty()) setTemp(chat.temperature ?? 0.8);
  }, [chat.id, chat.temperature]);

  useEffect(() => () => flushPendingSaves(), []);

  async function clearHistory() {
    if (!await confirm(tr("Apagar TODO o histórico desta conversa? Fica na lixeira por 30 dias e a memória derivada é invalidada."))) return;
    try {
      await api.clearHistory(chat.id);
      onHistoryCleared();
    } catch (e) {
      setError(e.message);
    }
  }

  async function handleCreate() {
    if (!await confirm(tr("Deseja criar uma nova conversa?"))) return;
    onClose();
    onCreate();
  }

  async function deleteChat() {
    if (!await confirm(tr("Excluir \"{0}\"? Ela fica na lixeira por 30 dias.", [chat.name]))) return;
    try {
      await api.deleteChat(chat.id);
      onDeleted(chat.id);
    } catch (e) {
      setError(e.message);
    }
  }

  async function confirmCroppedAvatar(dataUrl) {
    const updated = await save({ avatar: dataUrl });
    if (updated) setCropFile(null);
  }

  useEffect(() => {
    let alive = true;
    const unsub = subscribeGlobalSettings((next) => {
      if (alive && hasValidGlobalSettings(next)) setGs(next);
    });
    const syncSummary = () => {
      const cached = peekDisplayGlobalSettings();
      if (alive && hasValidGlobalSettings(cached)) setGs(cached);
      if (api.peekGlobalSettings()) return;
      loadGlobalSettingsSummary().then((next) => {
        if (alive && hasValidGlobalSettings(next)) setGs(next);
      }).catch(() => {});
    };
    syncSummary();
    const onConn = () => syncSummary();
    const onEvent = (e) => {
      const type = e.detail?.type;
      if (type === 'connection' || type === 'global_settings') syncSummary();
    };
    window.addEventListener('mc:connection-change', onConn);
    window.addEventListener('mc:event', onEvent);
    return () => {
      alive = false;
      unsub();
      window.removeEventListener('mc:connection-change', onConn);
      window.removeEventListener('mc:event', onEvent);
    };
  }, [page]);

  const ctxPairs = pairs;

  return (
    <div ref={rootRef} className="mc-drawer">
      <div ref={scrimRef} className="mc-scrim" onClick={close} />
      <div ref={panelRef} className="mc-drawer-panel">
        {page === null && (
          <>
            <div className="mc-drawer-main-scroller min-h-0 flex-1 overflow-y-auto">
              <StairList className="min-h-full">
                {/* Bloco 1: Identidade */}
                <div className="mc-bubble mc-drawer-group flex items-center gap-2.5 px-3 py-2.5">
                  <button onClick={() => fileRef.current?.click()} className="relative shrink-0" aria-label={tr("Trocar avatar")}>
                    <GlassAvatar name={chat.name} avatar={chat.avatar} />
                    <span className="mc-tile-mini absolute -bottom-1 -right-1">
                      <Camera size={11} />
                    </span>
                  </button>
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-[14.5px] font-semibold">{chat.name}</p>
                    <p className="truncate text-[11.5px] text-textMuted">{tr("Avatar guardado neste aparelho e no servidor de origem")}</p>
                  </div>
                  <button type="button" onClick={close} aria-label={tr("Fechar")} className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full text-textMuted hover:bg-white/5 hover:text-white">
                    <X size={15} />
                  </button>
                  <input
                    ref={fileRef}
                    type="file"
                    accept="image/*"
                    className="hidden"
                    onChange={(e) => {
                      const f = e.target.files?.[0];
                      e.target.value = '';
                      if (f) setCropFile(f);
                    }}
                  />
                </div>

                {/* Bloco 2: Modelo e raciocínio */}
                <div className="mc-bubble mc-drawer-group">
                  <GroupRow lead={<Cpu size={16} />} label={tr("Modelo e esforço")} value={`${preset?.label || chat.routeId}${chat.effort ? ` · ${chat.effort}` : ''}`} valueAccent onClick={() => setPage('model')} />
                  {isReasoningModel(preset) && preset?.thinkingCanDisable === true && (
                    <button
                      type="button"
                      role="switch"
                      aria-label={tr("Modo pensamento profundo")}
                      aria-checked={thinkingOn}
                      disabled={busy || thinkingSaving}
                      onClick={async () => { setThinkingSaving(true); try { await save({ settings: { thinkingEnabled: !thinkingOn } }); } finally { setThinkingSaving(false); } }}
                      className="mc-group-item disabled:opacity-50"
                    >
                      <span className="mc-tile"><Sparkles size={16} /></span>
                      <span className="min-w-0 flex-1 leading-tight">
                        <span className="block truncate text-[14px] font-medium">{tr("Modo pensamento profundo")}</span>
                        <span className="mt-0.5 block truncate text-[12px] text-textMuted">{thinkingSaving ? tr("Salvando…") : thinkingOn ? tr("Ligado") : tr("Desligado")}{tr(" · nesta conversa")}</span>
                      </span>
                      <Switch on={thinkingOn} />
                    </button>
                  )}
                </div>

                {/* Bloco 3: Narrativa e contexto */}
                <div className="mc-bubble mc-drawer-group">
                  <GroupRow lead={<UserRound size={16} />} label={tr("Persona")} value={chat.persona || '—'} onClick={() => setPersonaOpen(true)} />
                  <GroupRow lead={<FileText size={16} />} label={tr("Personalização")} value={chat.prompt?.trim() ? tr("definida") : tr("vazia")} onClick={() => setPage('prompt')} />
                  <GroupRow lead={<Users size={16} />} label={tr("Elenco")} value={tr("conferir e corrigir")} onClick={onOpenCast} />
                  <GroupRow lead={<Layers size={16} />} label={tr("Contexto")} value={tr("{0} pares (~{1} msgs)", [ctxPairs, ctxPairs * 2])} onClick={() => setPage('context')} />
                </div>

                {/* Bloco 4: Ajustes e registro */}
                <div className="mc-bubble mc-drawer-group">
                  <GroupRow lead={<SlidersHorizontal size={16} />} label={tr("Estilo e limites (global)")} value={hasValidGlobalSettings(gs) ? tr('{0}% falas · {1} car.', [gs.dialoguePct, Number(gs.botChars).toLocaleString(currentLanguage())]) : '—'} onClick={() => setPage('style')} />
                  <GroupRow lead={<History size={16} />} label={tr("Histórico")} value={tr("{0} msgs", [chat.history?.length || 0])} onClick={() => setPage('history')} />
                  {preset?.sampling === 'temperature' && (
                    <div className="border-t border-borderDark px-3.5 py-3">
                      <SamplingInfo preset={preset} chat={chat} temp={temp} thinkingOn={thinkingOn} onTemp={changeTemp} />
                    </div>
                  )}
                </div>

                {error && <p role="alert" className="mb-2 rounded-2xl border border-red-400/25 bg-red-500/15 px-3 py-2 text-xs text-red-200">{tr(error)}</p>}

                {/* Bloco 5: CTA principal */}
                <button onClick={handleCreate} className="mc-new-chat-button mc-bubble mc-glass-accent flex h-[46px] items-center justify-center gap-2 overflow-hidden rounded-full text-[14.5px] font-semibold">
                  <MessageSquarePlus size={18} />{tr(" Novo Chat")}</button>
              </StairList>
            </div>
          </>
        )}

        {page === 'model' && (
          <ModelPage chat={chat} presets={presets} error={error} onBack={() => setPage(null)} onPick={async (patch) => (await save(patch)) && setPage(null)} />
        )}
        {personaOpen && (
          <PersonaManager
            chat={chat}
            onClose={() => setPersonaOpen(false)}
            onChosen={(updated) => {
              onSaved(updated);
              setPersonaOpen(false);
            }}
          />
        )}
        {page === 'persona' && (
          <TextPage title="Persona (seu nome na conversa)" initial={chat.persona || ''} placeholder="Ex.: Alex" onBack={() => setPage(null)} onSave={async (v) => (await save({ persona: v })) && setPage(null)} />
        )}
        {page === 'prompt' && <PromptPage chat={chat} onBack={() => setPage(null)} onSaved={onSaved} onClosePage={() => setPage(null)} />}
        {page === 'context' && (
          <SubPage title={tr("Contexto enviado ao modelo")} onBack={() => { flushPairs(); setPage(null); }}>
            <div className="mc-bubble space-y-3 rounded-[26px] px-4 py-4 text-sm text-textMuted">
              <p>{tr("\n                A conversa inteira fica guardada no servidor de origem (PC ou aparelho). A cada resposta o modelo recebe: regras, personalização, persona, cena atual, quem sabe o quê, threads, até 8 memórias relevantes e os últimos ")}<b className="text-white">{ctxPairs}</b>{tr(" pares completos (~{0} msgs).\n              ", [ctxPairs * 2])}</p>
              <label className="block">
                <span className="mb-1 flex justify-between">
                  <span>{tr("Pares recentes preferidos")}</span>
                  <span className="font-mono text-accentPurpleLight">{ctxPairs}</span>
                </span>
                <input
                  type="range" min="8" max="50" step="1" value={ctxPairs}
                  onChange={(e) => changePairs(e.target.value)}
                  className="w-full accent-accentPurple"
                />
              </label>
              <label className="flex items-center justify-between gap-3 rounded-[20px] bg-composer px-3.5 py-3 text-white">
                <span>{tr("\n                  Enviar regras na primeira mensagem\n                  ")}<span className="block text-xs text-textMuted">{tr("Ligado: inclui as regras do app na primeira mensagem enviada ao modelo, antes da conversa. Desligado: o app escolhe o formato compatível com a rota. Suas mensagens salvas não são alteradas.")}</span>
                </span>
                <input
                  type="checkbox"
                  checked={chat.settings?.rulesPlacement === 'first_turn'}
                  onChange={(e) => save({ settings: { rulesPlacement: e.target.checked ? 'first_turn' : null } })}
                />
              </label>
              <p>{tr("Orçamento orientativo: padrão de 15 pares (~30 msgs), alvo de ~24 mil tokens, redução gradual a partir de ~27 mil e referência de 32 mil. Primeiro condenso a linha do tempo e reduzo pares recentes (mínimo 8) preservando as memórias recuperadas; turnos muito antigos ainda não processados além do limite não são reinjetados na íntegra.")}</p>
            </div>
          </SubPage>
        )}
        {page === 'style' && (
          <SubPage title={tr("Estilo e limites (global)")} onBack={() => setPage(null)}>
            <StyleForm onChange={setGs} />
          </SubPage>
        )}
        {page === 'history' && (
          <SubPage title={tr("Histórico")} onBack={() => setPage(null)}>
            <div className="mc-bubble space-y-2 rounded-[26px] px-4 py-3.5 text-sm text-textMuted">
              <p>{chat.history?.length || 0}{tr(" mensagens no caminho ativo, salvas no servidor de origem (PC ou aparelho) e em cache neste aparelho.")}</p>
              <p>{tr("Apagar e excluir vão para a lixeira por 30 dias (configurações do app → Lixeira).")}</p>
            </div>
            <div className="mt-[10px] space-y-[10px] px-[10px]">
              <button disabled={busy} onClick={clearHistory} className="mc-bubble flex w-full items-center justify-center gap-2 rounded-full px-5 py-3.5 text-[14px] font-medium text-red-400 disabled:opacity-40">
                <Trash2 size={16} className="shrink-0" />
                <span className="truncate">{tr("Apagar histórico")}</span>
              </button>
              <button
                disabled={busy}
                onClick={async () => {
                  try {
                    // Open the copy: staying here kept writing messages, card and memory into the original chat.
                    const copy = await api.duplicateChat(chat.id);
                    onClose();
                    onOpenChat(copy);
                  } catch (e) {
                    setError(e.message);
                  }
                }}
                className="mc-bubble flex w-full items-center justify-center gap-2 rounded-full px-5 py-3.5 text-[14px] font-medium disabled:opacity-40"
              >
                <Copy size={16} className="shrink-0" />
                <span className="truncate">{tr("Duplicar sem histórico")}</span>
              </button>
              <button disabled={busy} onClick={deleteChat} className="mc-bubble flex w-full items-center justify-center gap-2 rounded-full px-5 py-3.5 text-[14px] font-medium text-gray-300 disabled:opacity-40">
                <span className="truncate">{tr("Excluir conversa")}</span>
              </button>
            </div>
            {error && <p className="mx-4 mt-3 text-sm text-red-400">{tr(error)}</p>}
          </SubPage>
        )}
      </div>
      <AvatarCropModal
        file={cropFile}
        title={tr("Ajustar foto")}
        onCancel={() => setCropFile(null)}
        onConfirm={confirmCroppedAvatar}
      />
    </div>
  );
}

function ModelPage({ chat, presets, error, onBack, onPick }) {
  useLanguage();
  const effectivePresets = presets?.presets?.length ? presets : mergeWithDefaults(publicPresets(presets)) || publicPresets(DEFAULT_PRESETS);
  const rawList = (effectivePresets?.presets || [])
    .filter(p => p.selectable !== false)
    .filter(p => p.id !== 'mobile-local' && p.id !== 'mobile-api');
  const list = [...rawList].sort((a, b) => {
    if (a.id === 'generic') return 1;
    if (b.id === 'generic') return -1;
    return 0;
  });
  const savedThinking = chat.thinkingEnabled ?? chat.settings?.thinkingEnabled !== false;
  const [sel, setSel] = useState({ presetId: chat.presetId, routeId: chat.routeId, effort: chat.effort, thinkingEnabled: savedThinking });
  const [saving, setSaving] = useState(false);
  const cur = list.find((p) => p.id === sel.presetId);
  const curCanDisable = isReasoningModel(cur) && cur?.thinkingCanDisable === true;
  const dirty = sel.presetId !== chat.presetId || sel.routeId !== chat.routeId || sel.effort !== chat.effort || (curCanDisable && sel.thinkingEnabled !== savedThinking);
  const selectedPatch = () => ({ presetId: sel.presetId, routeId: sel.routeId, effort: sel.effort, ...(curCanDisable ? { settings: { thinkingEnabled: sel.thinkingEnabled } } : {}) });

  async function submitPick() {
    if (saving) return;
    setSaving(true);
    try {
      await onPick(selectedPatch());
    } finally {
      setSaving(false);
    }
  }

  function choosePreset(p) {
    const route = (p.groupRoute && p.routes.find((r) => r.id === p.groupRoute))
      || p.routes.find((r) => r.id === sel.routeId)
      || p.routes.find((r) => p.preferredRoutes?.includes(r.id))
      || p.routes[0];
    if (!route) return;
    // presets with their own default (GLM 5.2 without thinking) start at that default; leaving them turns thinking back on
    const prev = list.find((x) => x.id === sel.presetId);
    const thinkingEnabled = p.id === sel.presetId ? sel.thinkingEnabled : p.thinkingDefault === false ? false : prev?.thinkingDefault === false ? true : sel.thinkingEnabled;
    setSel({ presetId: p.id, routeId: route.id, effort: p.effortByRoute?.[route.id] ?? p.defaultEffort, thinkingEnabled });
  }

  return (
    <SubPage
      title={tr("Modelo e esforço")}
      onBack={onBack}
      action={
        <button
          type="button"
          disabled={saving}
          onClick={submitPick}
          className="rounded-full bg-accentPurpleLight/15 px-3 py-1 text-[13px] font-semibold text-accentPurpleLight disabled:opacity-50"
        >
          {saving ? tr("Salvando…") : tr("Salvar")}
        </button>
      }
      footer={(dirty || error) ? (
        <div className="space-y-2">
          {error && <p role="alert" className="rounded-2xl border border-red-400/25 bg-red-500/15 px-3 py-2 text-xs text-red-200">{tr(error)}</p>}
          {dirty && (
            <button type="button" disabled={saving} onClick={submitPick} className="mc-bubble mc-glass-accent w-full rounded-full px-4 py-3 font-semibold disabled:opacity-50">
              {saving ? tr("Salvando…") : `${tr("Usar ")}${cur?.label || ''}`}
            </button>
          )}
        </div>
      ) : null}
    >
      {list.length === 0 && <p className="px-5 text-sm text-textMuted">{tr("Carregando presets do servidor ativo…")}</p>}
      {error && <p role="alert" className="mx-5 mb-3 text-sm text-red-400">{tr(error)}</p>}
      {list.map((p) => {
        const usable = p.available !== false && p.routes.length > 0;
        const hasToggle = isReasoningModel(p) && p.thinkingCanDisable === true;
        const hasEfforts = showEffortSelector(p);
        const showControls = sel.presetId === p.id && (hasToggle || hasEfforts);
        return (
          <React.Fragment key={p.id}>
            <div className={`mc-bubble mb-[10px] rounded-[22px] ${sel.presetId === p.id ? 'mc-selected' : ''}`}>
              <button disabled={!usable} onClick={() => choosePreset(p)} className="flex w-full items-center justify-between px-4 py-3 text-left disabled:opacity-50">
                <span>
                  <span className="block text-[14px] font-medium">{p.label}</span>
                  {!usable && <span className="block text-xs text-textMuted">{tr('Indisponível')}</span>}
                </span>
                {sel.presetId === p.id && <Check size={18} className="text-accentPurpleLight" />}
              </button>
              {showControls && (
                <div className="border-t border-borderDark px-4 pb-3 pt-2.5">
                  {hasToggle && (
                    <button role="switch" aria-label={tr("Modo pensamento profundo")} aria-checked={sel.thinkingEnabled} onClick={() => setSel(s => ({ ...s, thinkingEnabled: !s.thinkingEnabled }))} className={`${showEffortSelector(p) ? 'mb-3 ' : ''}flex w-full items-center justify-between gap-3 rounded-full bg-composer px-3.5 py-2 text-left text-[14px]`}>
                      <span>{tr("Modo pensamento profundo")}</span><Switch on={sel.thinkingEnabled} />
                    </button>
                  )}
                  {showEffortSelector(p) && (
                    <>
                      <p className="mb-1.5 text-xs text-textMuted">{tr("Nível de esforço")}</p>
                      <div className="flex flex-wrap gap-2">
                        {p.efforts.map((e) => {
                          const isGroup = p.groupRoute && sel.routeId === p.groupRoute;
                          const targetSubroute = p.effortByRoute ? p.routes.find((r) => p.effortByRoute[r.id] === e) : null;
                          const hasGroupRoute = p.groupRoute && p.routes.some((r) => r.id === p.groupRoute);
                          const canSelect = !p.effortByRoute || isGroup || targetSubroute || hasGroupRoute;
                          const on = sel.effort === e;

                          const handleEffortClick = () => {
                            if (!p.effortByRoute || isGroup) {
                              setSel((s) => ({ ...s, effort: e }));
                            } else if (targetSubroute) {
                              setSel((s) => ({ ...s, routeId: targetSubroute.id, effort: e }));
                            } else if (hasGroupRoute) {
                              setSel((s) => ({ ...s, routeId: p.groupRoute, effort: e }));
                            }
                          };

                          return (
                            <button
                              key={e}
                              disabled={!canSelect}
                              aria-pressed={on}
                              title={targetSubroute ? targetSubroute.id : isGroup ? p.groupRoute : e}
                              onClick={handleEffortClick}
                              className={`rounded-full px-3 py-1.5 text-sm text-white disabled:opacity-40 ${on ? 'mc-bubble mc-glass-accent' : 'bg-composer'}`}
                            >
                              {e}
                            </button>
                          );
                        })}
                      </div>
                    </>
                  )}
                </div>
              )}
            </div>
            {p.id === 'gemma-4' && <RemoteColabConfig />}
          </React.Fragment>
        );
      })}
      {!list.some((p) => p.id === 'gemma-4') && <RemoteColabConfig />}
    </SubPage>
  );
}

function RemoteColabConfig() {
  useLanguage();
  const [open, setOpen] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [baseUrl, setBaseUrl] = useState('');
  const [apiKey, setApiKey] = useState('');
  const [hasApiKey, setHasApiKey] = useState(false);
  const [clearKey, setClearKey] = useState(false);
  const [model, setModel] = useState('gemma-4-31b');
  const [health, setHealth] = useState(null);
  const [statusMsg, setStatusMsg] = useState('');
  const [errorMsg, setErrorMsg] = useState('');

  useEffect(() => {
    if (!open || loaded) return;
    let alive = true;
    setLoading(true);
    setErrorMsg('');
    api.remoteLlm()
      .then((res) => {
        if (!alive) return;
        const cfg = res?.remoteLlm ?? res ?? {};
        setBaseUrl(cfg.baseUrl ?? cfg.base_url ?? '');
        setModel(cfg.model || 'gemma-4-31b');
        setHasApiKey(Boolean(cfg.hasApiKey ?? cfg.has_api_key));
        setClearKey(false);
        setLoaded(true);
      })
      .catch((e) => {
        if (!alive) return;
        setErrorMsg(e?.message || tr('Não foi possível carregar a configuração do Colab.'));
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => { alive = false; };
  }, [open, loaded]);

  async function testHealth() {
    setTesting(true);
    setErrorMsg('');
    setHealth(null);
    try {
      const res = await api.remoteLlmHealth();
      setHealth(res);
    } catch (e) {
      setHealth({ ok: false, error: e?.message });
    } finally {
      setTesting(false);
    }
  }

  async function saveConfig(e) {
    e.preventDefault();
    setSaving(true);
    setErrorMsg('');
    setStatusMsg('');
    try {
      const trimmedUrl = baseUrl.trim();
      const trimmedModel = model.trim() || 'gemma-4-31b';
      const payload = trimmedUrl
        ? {
            enabled: true,
            baseUrl: trimmedUrl,
            model: trimmedModel,
            ...(apiKey.trim() ? { apiKey: apiKey.trim() } : {}),
            ...(clearKey ? { clearKey: true } : {}),
          }
        : { enabled: false, baseUrl: '', model: trimmedModel };
      const saved = await api.saveRemoteLlm(payload);
      const cfg = saved?.remoteLlm ?? saved ?? {};
      setBaseUrl(cfg.baseUrl ?? cfg.base_url ?? trimmedUrl);
      setModel(cfg.model || trimmedModel);
      setHasApiKey(Boolean(cfg.hasApiKey ?? cfg.has_api_key ?? (trimmedUrl && !clearKey && (Boolean(apiKey.trim()) || hasApiKey))));
      setApiKey('');
      setClearKey(false);
      setStatusMsg(tr('Configuração do Colab salva.'));
      notifyProviderCatalog();
    } catch (err) {
      setErrorMsg(err?.message || tr('Não foi possível salvar a configuração do Colab.'));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="mc-bubble mb-[10px] rounded-[22px]">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center justify-between px-4 py-2.5 text-left text-xs font-medium text-accentPurpleLight"
      >
        <span>{tr('Configurar URL do Colab')}</span>
        <ChevronRight size={15} className={`transition-transform ${open ? 'rotate-90' : ''}`} />
      </button>
      {open && (
        <form onSubmit={saveConfig} className="space-y-2.5 border-t border-borderDark px-4 pb-3.5 pt-2.5 text-xs">
          {loading && <p className="text-textMuted">{tr('Carregando…')}</p>}
          <label className="block">
            <span className="mb-1 block text-textMuted">{tr('URL base (LLM_BASE_URL)')}</span>
            <input
              type="text"
              inputMode="url"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              value={baseUrl}
              onChange={(e) => setBaseUrl(e.target.value)}
              placeholder="https://gemma-colab.example.workers.dev/v1"
              className="w-full rounded-xl bg-composer px-3 py-2 text-[14px] text-white outline-none"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-textMuted">
              {tr('Chave de API (em branco mantém a atual)')}
              {hasApiKey ? ` · ${tr('Chave salva (oculta)')}` : ''}
            </span>
            <input
              type="password"
              value={apiKey}
              onChange={(e) => { setApiKey(e.target.value); if (e.target.value) setClearKey(false); }}
              placeholder={hasApiKey ? tr('Em branco mantém a chave salva') : tr('Opcional ou conforme o worker')}
              className="w-full rounded-xl bg-composer px-3 py-2 text-[14px] text-white outline-none"
            />
          </label>
          {hasApiKey && (
            <label className="flex items-center gap-2 text-textMuted">
              <input
                type="checkbox"
                checked={clearKey}
                onChange={(e) => { setClearKey(e.target.checked); if (e.target.checked) setApiKey(''); }}
              />
              <span>{tr('Remover chave salva')}</span>
            </label>
          )}
          <label className="block">
            <span className="mb-1 block text-textMuted">{tr('Modelo')}</span>
            <input
              type="text"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              value={model}
              onChange={(e) => setModel(e.target.value)}
              placeholder="gemma-4-31b"
              className="w-full rounded-xl bg-composer px-3 py-2 text-[14px] text-white outline-none"
            />
          </label>
          <div className="flex flex-wrap items-center gap-2 pt-1">
            <button
              type="button"
              disabled={testing || saving}
              onClick={testHealth}
              className="rounded-full bg-composer px-3.5 py-1.5 font-medium text-white disabled:opacity-40"
            >
              {testing ? tr('Testando…') : tr('Testar /health')}
            </button>
            <button
              type="submit"
              disabled={saving || loading}
              className="mc-bubble mc-glass-accent rounded-full px-4 py-1.5 font-semibold text-white disabled:opacity-40"
            >
              {saving ? tr('Salvando…') : tr('Salvar')}
            </button>
          </div>
          {health && (
            <p role="status" className={health.ok ? 'text-emerald-400' : 'text-amber-300'}>
              {health.ok
                ? tr('Online ({0} ms)', [health.latencyMs ?? 0])
                : `${health.latencyMs != null ? tr('Offline ({0} ms)', [health.latencyMs]) : tr('Offline')}${health.error ? ` · ${health.error}` : ''}`}
            </p>
          )}
          {statusMsg && <p role="status" className="text-emerald-400">{statusMsg}</p>}
          {errorMsg && <p role="alert" className="text-red-400">{tr(errorMsg)}</p>}
        </form>
      )}
    </div>
  );
}

// Compact grouped item inside a smoked-plum acrylic drawer block (1px hairline dividers, 32px clean icon).
export function GroupRow({ lead, label, value, valueAccent = false, onClick }) {
  useLanguage();
  return (
    <button type="button" onClick={onClick} className="mc-group-item">
      <span className="mc-tile">{lead}</span>
      <span className="min-w-0 flex-1 leading-tight">
        <span className="block truncate text-[14px] font-medium">{label}</span>
        {value && <span className={`mt-0.5 block truncate text-[12px] ${valueAccent ? 'text-accentPurpleLight' : 'text-textMuted'}`}>{value}</span>}
      </span>
      <ChevronRight size={16} className="shrink-0 text-textMuted" />
    </button>
  );
}

// Standalone glass row (kept for compatibility with callers outside grouped blocks).
export function Row({ lead, label, value, onClick }) {
  useLanguage();
  return (
    <button type="button" onClick={onClick} className="mc-row">
      <span className="mc-tile">{lead}</span>
      <span className="min-w-0 flex-1 leading-tight">
        <span className="block truncate text-[14.5px] font-medium">{label}</span>
        {value && <span className="mt-0.5 block truncate text-[12px] text-textMuted">{value}</span>}
      </span>
      <ChevronRight size={16} className="shrink-0 text-textMuted" />
    </button>
  );
}

export function Switch({ on }) {
  useLanguage();
  return (
    <span className={`mc-switch ${on ? 'mc-switch-on' : ''}`} aria-hidden="true">
      <span />
    </span>
  );
}

// Generative bubble: measures its content on every change (ResizeObserver) and animates its own height to it,
// growing or shrinking in real time; the content fades slightly while it changes.
function AutoBubble({ className = '', children }) {
  useLanguage();
  const outer = useRef(null);
  const inner = useRef(null);
  useLayoutEffect(() => {
    const box = outer.current;
    const content = inner.current;
    let timer = 0;
    box.style.height = `${content.offsetHeight}px`;
    const fit = () => {
      const h = `${content.offsetHeight}px`;
      if (box.style.height === h) return;
      box.style.height = h;
      box.classList.add('mc-changing');
      clearTimeout(timer);
      timer = setTimeout(() => box.classList.remove('mc-changing'), 200);
    };
    const ro = new ResizeObserver(fit);
    ro.observe(content);
    return () => {
      ro.disconnect();
      clearTimeout(timer);
    };
  }, []);
  return (
    <div ref={outer} className={`mc-bubble mc-auto-bubble ${className}`}>
      <div ref={inner} className="mc-auto-inner">{children}</div>
    </div>
  );
}

// Content of the generative bubble: what applies to the next request (model, thinking/effort, sampling) and,
// when the preset accepts it, the temperature. Changing the model, thinking or temperature resizes the bubble.
function SamplingInfo({ preset, chat, temp, thinkingOn, onTemp }) {
  useLanguage();
  const usesTemp = preset?.sampling === 'temperature';
  const facts = [
    preset?.label || chat.routeId,
    isReasoningModel(preset) && preset?.thinkingCanDisable && !thinkingOn ? tr('sem pensamento') : chat.effort ? tr('esforço {0}', [chat.effort]) : null,
    usesTemp ? tr('temperatura {0}', [Number(temp).toLocaleString(currentLanguage(), { minimumFractionDigits: 2, maximumFractionDigits: 2 })]) : tr('amostragem da rota'),
  ].filter(Boolean);
  return (
    <div className="px-[18px] py-4">
      <div className="flex flex-wrap gap-1.5">
        {facts.map((f) => (
          <span key={f} className="rounded-full bg-composer px-2.5 py-0.5 text-[11.5px] text-gray-300">{f}</span>
        ))}
      </div>
      {usesTemp && (
        <div className="mt-3">
          <div className="mb-2 flex items-center justify-between">
            <span className="font-medium">{tr("Temperatura")}</span>
            <span className="rounded-full bg-composer px-2.5 py-0.5 font-mono text-sm text-accentPurpleLight">{Number(temp).toLocaleString(currentLanguage(), { minimumFractionDigits: 2, maximumFractionDigits: 2 })}</span>
          </div>
          <input type="range" min="0" max="2" step="0.05" value={temp} onChange={(e) => onTemp(Number(e.target.value))} className="w-full accent-accentPurple" aria-label={tr("Temperatura")} />
        </div>
      )}
    </div>
  );
}

// Glass avatar: photo with a glass rim, or the initial in a plum-tinted tile.
function GlassAvatar({ name, avatar }) {
  useLanguage();
  if (avatar) return <Avatar name={name} avatar={avatar} size={46} />;
  const initial = [...(name || '?').trim()][0]?.toUpperCase() || '?';
  return <span className="mc-tile mc-tile-lg text-[18px] font-semibold">{initial}</span>;
}

export function SubPage({ title, onBack, children, action, footer }) {
  useLanguage();
  return (
    <div className="mc-drawer-main-scroller min-h-0 flex-1 overflow-y-auto">
      <StairList className="min-h-full">
        <div className="sticky top-0 z-20 pb-2.5 pt-0.5">
          <div className="mc-bubble flex h-11 items-center gap-2 rounded-full px-2.5">
            <button type="button" onClick={onBack} className="flex h-8 w-8 items-center justify-center rounded-full hover:bg-white/5" aria-label={tr("Voltar")}><ChevronLeft size={20} /></button>
            <h2 className="flex-1 truncate text-[14.5px] font-semibold">{title}</h2>
            {action}
          </div>
        </div>
        {children}
        {footer && <div className="mc-subfooter">{footer}</div>}
      </StairList>
    </div>
  );
}

function TextPage({ title, initial, placeholder, onBack, onSave }) {
  useLanguage();
  const [v, setV] = useState(initial);
  const [saving, setSaving] = useState(false);
  async function submit() {
    if (saving) return;
    setSaving(true);
    try { await onSave(v); } finally { setSaving(false); }
  }
  return (
    <SubPage title={title} onBack={onBack} action={<button type="button" disabled={saving} onClick={submit} className="rounded-full bg-accentPurpleLight/15 px-3 py-1 text-[13px] font-semibold text-accentPurpleLight disabled:opacity-50">{saving ? tr("Salvando…") : tr("Salvar")}</button>}>
      <div className="mc-bubble rounded-[22px] p-2">
        <input
          autoFocus
          value={v}
          placeholder={placeholder}
          spellCheck={true}

          autoCorrect="on"
          autoCapitalize="sentences"
          onChange={(e) => setV(e.target.value)}
          className="w-full rounded-full bg-composer px-4 py-3 text-[16px] outline-none"
        />
      </div>
    </SubPage>
  );
}

function PromptPage({ chat, onBack, onSaved, onClosePage }) {
  useLanguage();
  const [v, setV] = useState(chat.prompt || '');
  const [conflict, setConflict] = useState(null);
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);
  const [notepadOpen, setNotepadOpen] = useState(false);
  const fileRef = useRef(null);

  async function submit(force = false) {
    if (saving) return;
    setError('');
    setSaving(true);
    try {
      const updated = await api.updateChat(chat.id, { prompt: v, baseCharacterRev: force ? undefined : chat.characterRev });
      onSaved(updated);
      onClosePage();
    } catch (e) {
      if (e.code === 'CHARACTER_CONFLICT') setConflict(e.data.current);
      else setError(e.message);
    } finally {
      setSaving(false);
    }
  }

  return (
    <SubPage
      title={tr("Personalização")}
      onBack={onBack}
      action={<button type="button" disabled={saving} onClick={() => submit(false)} className="rounded-full bg-accentPurpleLight/15 px-3 py-1 text-[13px] font-semibold text-accentPurpleLight disabled:opacity-50">{saving ? tr("Salvando…") : tr("Salvar")}</button>}
    >
      {error && <p role="alert" className="mb-2.5 rounded-2xl border border-red-400/25 bg-red-500/15 px-3 py-2 text-xs text-red-200">{tr(error)}</p>}
      <div className="mc-bubble mb-2 flex h-full flex-col rounded-[22px] px-3 pb-3 pt-3">
        <p className="mb-2 text-xs text-textMuted">{tr("\n          Características, regras de mundo e personalidade. A ficha fica criptografada no servidor de origem (PC ou aparelho). Para editá-la por fora, importe um arquivo .txt; cada alteração cria uma nova revisão.\n        ")}</p>
        {conflict && (
          <div className="mb-2 rounded-xl bg-yellow-500/10 p-3 text-sm text-yellow-200">{tr("\n            O texto foi alterado em outro lugar (revisão ")}{conflict.characterRev}).
            <div className="mt-2 flex gap-2">
              <button className="rounded-full bg-composer px-3 py-1.5" onClick={() => { setV(conflict.prompt); setConflict(null); }}>{tr("Carregar a versão do servidor ativo")}</button>
              <button className="rounded-full bg-composer px-3 py-1.5" onClick={() => submit(true)}>{tr("Sobrescrever")}</button>
            </div>
          </div>
        )}
        <textarea
          value={v}
          readOnly
          onClick={() => setNotepadOpen(true)}
          onFocus={() => setNotepadOpen(true)}
          onChange={(e) => setV(e.target.value)}
          placeholder={'Ex.:\nVocê é Mira, estudante da Academia de Magia...\nPersonalidade: ...\nCenário: ...'}
          spellCheck={true}

          autoCorrect="on"
          autoCapitalize="sentences"
          className="h-[50dvh] min-h-[180px] w-full shrink-0 cursor-text resize-none overflow-y-auto rounded-[20px] bg-composer p-3 text-[16px] leading-relaxed outline-none"
        />
        <input ref={fileRef} type="file" accept=".txt,text/plain" className="hidden" onChange={async (e) => { const f = e.target.files?.[0]; if (f) setV(await f.text()); e.target.value = ''; }} />
        <button onClick={() => fileRef.current?.click()} className="mt-3 flex items-center justify-center gap-2 rounded-full bg-composer py-3 text-sm text-gray-300">
          <Upload size={16} />{tr(" Importar arquivo .txt\n        ")}</button>
      </div>
      <FullscreenNotepadModal
        open={notepadOpen}
        title={tr("Personalização")}
        value={v}
        onChange={setV}
        placeholder={'Ex.:\nVocê é Mira, estudante da Academia de Magia...\nPersonalidade: ...\nCenário: ...'}
        maxLength={200000}
        onDone={() => setNotepadOpen(false)}
      />
    </SubPage>
  );
}
