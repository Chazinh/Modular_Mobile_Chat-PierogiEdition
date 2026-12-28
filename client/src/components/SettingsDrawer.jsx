import { useConfirm } from './ConfirmProvider.jsx';
import { tr, useLanguage, currentLanguage } from '../i18n.js';
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronRight, ChevronLeft, Trash2, MessageSquarePlus, Upload, Check, Users, Camera, Copy, Cpu, UserRound, Pencil, FileText, Layers, SlidersHorizontal, History } from 'lucide-react';
import { api, publicPresets, mergeWithDefaults } from '../api.js';
import { DEFAULT_PRESETS } from '../default-presets.js';
import { notifyProviderCatalog } from '../provider-catalog.js';
import { useLayer } from '../nav.js';
import { Avatar, fileToAvatar } from '../ui.jsx';
import { clampPreferredPairs, createDebouncedSaver } from '../ui-helpers.js';
import { VerdictDot } from './ChatView.jsx';
import StyleForm from './StyleForm.jsx';
import PersonaManager from './PersonaManager.jsx';
import { usePanelDrag } from '../gestures.js';
import { PanelMotion, attachMotion, detachMotion } from '../drawer-motion.js';
import '../drawer.css';

const VERDICT_TEXT = {
  forwarded: 'Esforço fixo deste preset, conferido no pedido enviado ao modelo. Cada resposta é conferida de novo.',
  not_forwarded: 'O provedor recebeu um esforço diferente do preset nesta rota. Não use esta combinação.',
  unverified: 'Não deu para conferir no registro do provedor; o esforço é enviado, mas sem confirmação.',
  confirmed: 'Esforço confirmado nesta rota',
  sent_unconfirmed: 'Esforço enviado, mas a rota não expõe como confirmar. Não é um preset validado.',
  ignored: 'A rota aceita o parâmetro (HTTP 200), mas os testes reais não mostraram efeito mensurável no raciocínio. O esforço é enviado, porém não confirmado: não é um preset validado.',
  not_validated: 'Rota ainda não validada (rode scripts/validate-routes.mjs).',
  error: 'A validação desta rota falhou.',
};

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

// Side drawer with the conversation settings.
export default function SettingsDrawer({ hostStatus, chat, presets, busy, onClose, onSaved, onHistoryCleared, onOpenCast, onCreate, onOpenChat, onDeleted }) {
  const confirm = useConfirm();
  useLanguage();
  const [page, setPage] = useState(null); // null | model | name | persona | prompt | history | context | style
  const [gs, setGs] = useState(() => api.peekGlobalSettings()); // global settings (summary on the "Style and limits" row)
  const [temp, setTemp] = useState(chat.temperature ?? 0.8);
  const [pairs, setPairs] = useState(() => chat.settings?.context?.preferredPairs ?? 15);
  const [error, setError] = useState('');
  const [thinkingSaving, setThinkingSaving] = useState(false);
  const [personaOpen, setPersonaOpen] = useState(false);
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
  usePanelDrag(rootRef, motionRef, { axis: 'x', enabled: !personaOpen });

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

  async function pickAvatar(file) {
    try {
      await save({ avatar: await fileToAvatar(file) });
    } catch (e) {
      setError(e.message);
    }
  }

  useEffect(() => {
    // already known and fresh: no request and no re-render while the panel is still sliding in
    if (api.peekGlobalSettings()) return;
    api.globalSettingsCached().then((r) => setGs(r.settings)).catch(() => {});
  }, []);

  const ctxPairs = pairs;

  return (
    <div ref={rootRef} className="mc-drawer">
      <div ref={scrimRef} className="mc-scrim" onClick={close} />
      <div ref={panelRef} className="mc-drawer-panel">
        {page === null && (
          <>
            <div className="mc-drawer-main-scroller min-h-0 flex-1 overflow-y-auto">
              <StairList className="min-h-full">
                <div className="mc-bubble mx-[10px] mb-[10px] mt-1 flex items-center gap-3 rounded-[30px] py-3 pl-3 pr-[18px]">
                  <button onClick={() => fileRef.current?.click()} className="relative shrink-0" aria-label={tr("Trocar avatar")}>
                    <GlassAvatar name={chat.name} avatar={chat.avatar} />
                    <span className="mc-tile-mini absolute -bottom-1 -right-1">
                      <Camera size={12} />
                    </span>
                  </button>
                  <div className="min-w-0">
                    <p className="truncate font-semibold">{chat.name}</p>
                    <p className="text-xs text-textMuted">{tr("Avatar guardado neste aparelho e no servidor de origem")}</p>
                  </div>
                  <input ref={fileRef} type="file" accept="image/*" className="hidden" onChange={(e) => e.target.files?.[0] && pickAvatar(e.target.files[0])} />
                </div>
                <Row lead={<Cpu size={20} />} label={tr("Modelo e esforço")} value={`${preset?.label || chat.routeId}${chat.effort ? ` · ${chat.effort}` : ''}`} onClick={() => setPage('model')} />
                {isReasoningModel(preset) && preset?.thinkingCanDisable === true && (
                  <div className="mc-bubble mx-[10px] mb-[10px] rounded-[26px] px-[18px] py-3.5">
                    <button role="switch" aria-label={tr("Modo pensamento profundo")} aria-checked={thinkingOn} disabled={busy || thinkingSaving} onClick={async () => { setThinkingSaving(true); try { await save({ settings: { thinkingEnabled: !thinkingOn } }); } finally { setThinkingSaving(false); } }} className="flex w-full items-center justify-between gap-3 text-left disabled:opacity-50">
                      <span><span className="block font-medium">{tr("Modo pensamento profundo")}</span><span className="block text-xs text-textMuted">{thinkingSaving ? tr("Salvando…") : thinkingOn ? tr("Ligado") : tr("Desligado")}{tr(" · nesta conversa")}</span></span>
                      <Switch on={thinkingOn} />
                    </button>
                    <p className="mt-2 text-xs text-textMuted">{tr("Vale na próxima resposta. O esforço escolhido fica guardado para quando você ligar novamente.")}</p>
                  </div>
                )}
                {error && <p role="alert" className="mx-4 text-xs text-red-400">{tr(error)}</p>}
                <Row lead={<UserRound size={20} />} label={tr("Persona")} value={chat.persona || '—'} onClick={() => setPersonaOpen(true)} />
                <Row lead={<FileText size={20} />} label={tr("Personalização (.txt)")} value={chat.prompt?.trim() ? tr("definida") : tr("vazia")} onClick={() => setPage('prompt')} />
                <Row lead={<Users size={20} />} label={tr("Elenco")} value={tr("conferir e corrigir")} onClick={onOpenCast} />
                <Row lead={<Layers size={20} />} label={tr("Contexto")} value={tr("{0} pares (~{1} msgs)", [ctxPairs, ctxPairs * 2])} onClick={() => setPage('context')} />
                <Row lead={<SlidersHorizontal size={20} />} label={tr("Estilo e limites (global)")} value={gs ? tr('{0}% falas · {1} car.', [gs.dialoguePct, Number(gs.botChars).toLocaleString(currentLanguage())]) : '—'} onClick={() => setPage('style')} />
                <Row lead={<History size={20} />} label={tr("Histórico")} value={tr("{0} msgs", [chat.history?.length || 0])} onClick={() => setPage('history')} />

                <AutoBubble className="mx-[10px] mb-[10px] rounded-[26px]">
                  <SamplingInfo preset={preset} chat={chat} temp={temp} thinkingOn={thinkingOn} onTemp={changeTemp} />
                </AutoBubble>
                {error && <p className="mx-4 mt-3 text-sm text-red-400">{tr(error)}</p>}
                <button onClick={handleCreate} className="mc-new-chat-button mc-bubble mc-glass-accent mx-[10px] mt-1 flex items-center justify-center gap-2 overflow-hidden rounded-full py-[18px] font-semibold">
                  <MessageSquarePlus size={20} />{tr(" Novo Chat")}</button>
                {hostStatus && <div className="my-2">{hostStatus}</div>}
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
            <div className="mc-bubble mx-[10px] space-y-3 rounded-[26px] px-4 py-4 text-sm text-textMuted">
              <p>{tr("\n                A conversa inteira fica guardada no servidor de origem (PC ou aparelho). A cada resposta o modelo recebe: regras, personalização, persona, cena atual, quem sabe o quê, threads, até 8 memórias relevantes e os últimos ")}<b className="text-white">{ctxPairs}</b>{tr(" pares completos (~{0} msgs).\n              ", [ctxPairs * 2])}</p>
              <label className="block">
                <span className="mb-1 flex justify-between">
                  <span>{tr("Pares recentes preferidos")}</span>
                  <span className="font-mono text-accentPurpleLight">{ctxPairs}</span>
                </span>
                <input
                  type="range" min="8" max="50" step="1" value={ctxPairs}
                  onChange={(e) => changePairs(e.target.value)}
                  className="w-full accent-[#7c3aed]"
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
            <div className="mc-bubble mx-[10px] space-y-2 rounded-[26px] px-4 py-3.5 text-sm text-textMuted">
              <p>{chat.history?.length || 0}{tr(" mensagens no caminho ativo, salvas no servidor de origem (PC ou aparelho) e em cache neste aparelho.")}</p>
              <p>{tr("Apagar e excluir vão para a lixeira por 30 dias (configurações do app → Lixeira).")}</p>
            </div>
            <div className="mt-[10px] space-y-[10px] px-[10px]">
              <button disabled={busy} onClick={clearHistory} className="mc-bubble flex w-full items-center justify-center gap-2 rounded-full py-4 font-semibold text-red-400 disabled:opacity-40">
                <Trash2 size={18} />{tr(" Apagar histórico desta conversa\n              ")}</button>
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
                className="mc-bubble flex w-full items-center justify-center gap-2 rounded-full py-4 text-sm disabled:opacity-40"
              >
                <Copy size={16} />{tr(" Duplicar personagem em conversa limpa\n              ")}</button>
              <button disabled={busy} onClick={deleteChat} className="mc-bubble flex w-full items-center justify-center gap-2 rounded-full py-4 text-sm text-gray-300 disabled:opacity-40">{tr("\n                Excluir chat inteiro\n              ")}</button>
            </div>
            {error && <p className="mx-4 mt-3 text-sm text-red-400">{tr(error)}</p>}
          </SubPage>
        )}
      </div>
    </div>
  );
}

// How thinking is enabled for each preset (the server's "thinking" field).
const THINKING_TEXT = {
  enabled: 'pensamento ativado',
  adaptive: 'pensamento adaptativo ativado',
  level: 'pensamento ativado',
  always: 'pensamento sempre ativo',
  none: 'sem seleção de pensamento (o provedor usa o mínimo)',
};
const thinkingText = (p) => isReasoningModel(p) && p.thinkingCanDisable ? 'pensamento: você pode ligar ou desligar' : isReasoningModel(p) && THINKING_TEXT[p.thinking] ? THINKING_TEXT[p.thinking] : 'sem modo de pensamento';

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
  const cur = list.find((p) => p.id === sel.presetId);
  const curCanDisable = isReasoningModel(cur) && cur?.thinkingCanDisable === true;
  const dirty = sel.presetId !== chat.presetId || sel.routeId !== chat.routeId || sel.effort !== chat.effort || (curCanDisable && sel.thinkingEnabled !== savedThinking);
  const selectedPatch = () => ({ presetId: sel.presetId, routeId: sel.routeId, effort: sel.effort, ...(curCanDisable ? { settings: { thinkingEnabled: sel.thinkingEnabled } } : {}) });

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

  const routeVal = cur?.routes.find((r) => r.id === sel.routeId)?.validation;
  const verdict = sel.effort ? routeVal?.efforts?.[sel.effort]?.verdict || routeVal?.control || 'not_validated' : null;

  return (
    <SubPage
      title={tr("Modelo e esforço")}
      onBack={onBack}
      action={<button onClick={() => onPick(selectedPatch())} className="px-3 py-1 font-semibold text-accentPurpleLight">{tr("Salvar")}</button>}
      footer={dirty ? <button onClick={() => onPick(selectedPatch())} className="mc-bubble mc-glass-accent w-full rounded-full px-4 py-3.5 font-semibold">{tr("Usar ")}{cur?.label}</button> : null}
    >
      {list.length === 0 && <p className="px-5 text-sm text-textMuted">{tr("Carregando presets do servidor ativo…")}</p>}
      <p className="mc-bubble mx-[10px] mb-[10px] rounded-[22px] px-4 py-2.5 text-xs text-textMuted">{tr("Em uso: ")}{(list.find(p => p.id === chat.presetId) || list.find(p => p.groupRoute && p.groupRoute === chat.routeId) || list.find(p => p.routes?.some(r => r.id === chat.routeId)))?.label || chat.routeId}{tr(". Selecione abaixo e salve para aplicar às próximas respostas.")}</p>
      {error && <p role="alert" className="mx-5 mb-3 text-sm text-red-400">{tr(error)}</p>}
      {list.map((p) => {
        const usable = p.available !== false && p.routes.length > 0;
        return (
          <React.Fragment key={p.id}>
            <div className={`mc-bubble mx-[10px] mb-[10px] rounded-[26px] ${sel.presetId === p.id ? 'mc-selected' : ''}`}>
              <button disabled={!usable} onClick={() => choosePreset(p)} className="flex w-full items-center justify-between px-4 py-3 text-left disabled:opacity-50">
                <span>
                  <span className="block font-medium">{p.label}</span>
                  <span className="block text-xs text-textMuted">
                    {usable ? `${p.efforts.length ? tr("esforço padrão: {0}", [p.defaultEffort]) : tr("sem controle de esforço")} · ${tr(thinkingText(p))}${p.thinkingDefault === false ? tr(" (começa desligado)") : ''}` : tr('rota não exposta pelos provedores')}
                  </span>
                </span>
                {sel.presetId === p.id && <Check size={18} className="text-accentPurpleLight" />}
              </button>
              {sel.presetId === p.id && (
                <div className="border-t border-borderDark px-4 pb-3 pt-2">
                  {isReasoningModel(p) && p.thinkingCanDisable === true ? (
                    <button role="switch" aria-label={tr("Modo pensamento profundo")} aria-checked={sel.thinkingEnabled} onClick={() => setSel(s => ({ ...s, thinkingEnabled: !s.thinkingEnabled }))} className="mb-3 flex w-full items-center justify-between gap-3 rounded-full bg-composer px-3.5 py-2 text-left">
                      <span>{tr("Modo pensamento profundo")}</span><Switch on={sel.thinkingEnabled} />
                    </button>
                  ) : isReasoningModel(p) ? (
                    <p className="mb-3 text-xs text-textMuted">{p.thinking === 'none' ? tr("Esta rota usa o menor pensamento disponível e não permite desligá-lo.") : tr("Pensamento sempre ativo neste modelo.")}</p>
                  ) : null}
                  {p.efforts.length > 0 && (
                    <>
                      <p className="mb-1 mt-1 text-xs text-textMuted">{curCanDisable && !sel.thinkingEnabled ? tr("Esforço guardado para quando o pensamento estiver ligado") : tr("Nível de esforço")}</p>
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
                      {verdict && (
                        <p className="mt-2 flex items-start gap-2 text-xs text-textMuted">
                          <span className="mt-1"><VerdictDot verdict={verdict} /></span>
                          <span>{tr(VERDICT_TEXT[verdict] || verdict)}</span>
                        </p>
                      )}
                    </>
                  )}
                </div>
              )}
            </div>
            {p.id === 'gemini-helium' && <AntigravityCliConfig />}
            {p.id === 'gemma-4' && <RemoteColabConfig />}
          </React.Fragment>
        );
      })}
      {!list.some((p) => p.id === 'gemini-helium') && <AntigravityCliConfig />}
      {!list.some((p) => p.id === 'gemma-4') && <RemoteColabConfig />}
    </SubPage>
  );
}

function AntigravityCliConfig() {
  useLanguage();
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [loggingIn, setLoggingIn] = useState(false);
  const [status, setStatus] = useState(null);
  const [message, setMessage] = useState('');
  const [errorMsg, setErrorMsg] = useState('');

  async function refreshStatus() {
    setLoading(true);
    setErrorMsg('');
    try {
      const res = await api.antigravityStatus();
      setStatus(res);
      if (res?.authenticated) notifyProviderCatalog();
    } catch (e) {
      setErrorMsg(e?.message || tr('Não foi possível consultar o Antigravity CLI.'));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    if (!open || status !== null) return;
    refreshStatus();
  }, [open, status]);

  async function startLogin() {
    setLoggingIn(true);
    setErrorMsg('');
    setMessage('');
    try {
      const res = await api.antigravityLogin();
      setMessage(res?.message || tr('Login iniciado no navegador do PC.'));
      await refreshStatus();
    } catch (e) {
      setErrorMsg(e?.message || tr('Não foi possível iniciar o login no Antigravity CLI.'));
    } finally {
      setLoggingIn(false);
    }
  }

  return (
    <div className="mc-bubble mx-[10px] mb-[10px] rounded-[22px]">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center justify-between px-4 py-2.5 text-left text-xs font-medium text-accentPurpleLight"
      >
        <span>{tr('Conexão Antigravity CLI (Helium)')}</span>
        <ChevronRight size={15} className={`transition-transform ${open ? 'rotate-90' : ''}`} />
      </button>
      {open && (
        <div className="space-y-2.5 border-t border-borderDark px-4 pb-3.5 pt-2.5 text-xs">
          {loading && !status && <p className="text-textMuted">{tr('Carregando…')}</p>}
          {status && (
            <p role="status" className={status.authenticated ? 'text-emerald-400' : 'text-amber-300'}>
              {!status.available
                ? tr('Antigravity CLI (agy) não encontrado no servidor do PC.')
                : status.authenticated
                  ? tr('Conectado via CLI (agy{0})', [status.version ? ` ${status.version}` : ''])
                  : status.loginInProgress
                    ? tr('Aguardando confirmação do login Google no navegador do PC…')
                    : tr('CLI pronto, mas falta conectar sua conta Google no PC.')}
            </p>
          )}
          <div className="flex flex-wrap items-center gap-2 pt-1">
            <button
              type="button"
              disabled={loading || loggingIn}
              onClick={refreshStatus}
              className="rounded-full bg-composer px-3.5 py-1.5 font-medium text-white disabled:opacity-40"
            >
              {loading ? tr('Atualizando…') : tr('Atualizar status')}
            </button>
            <button
              type="button"
              disabled={loggingIn || (status && !status.available)}
              onClick={startLogin}
              className="mc-bubble mc-glass-accent rounded-full px-4 py-1.5 font-semibold text-white disabled:opacity-40"
            >
              {loggingIn ? tr('Abrindo login…') : tr('Conectar conta Google (CLI)')}
            </button>
          </div>
          {status?.authUrl && (
            <p className="break-all text-[11px] text-textMuted">{status.authUrl}</p>
          )}
          {message && <p role="status" className="text-emerald-400">{tr(message)}</p>}
          {(errorMsg || status?.error) && (
            <p role="alert" className="text-red-400">{tr(errorMsg || status?.error)}</p>
          )}
        </div>
      )}
    </div>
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
    <div className="mc-bubble mx-[10px] mb-[10px] rounded-[22px]">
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

// Glass bubble with the icon in a glass drop; label on top and the current value below (no line wrap).
export function Row({ lead, label, value, onClick }) {
  useLanguage();
  return (
    <button onClick={onClick} className="mc-row">
      <span className="mc-tile">{lead}</span>
      <span className="min-w-0 flex-1 leading-tight">
        <span className="block truncate text-[15.5px]">{label}</span>
        {value && <span className="mt-0.5 block truncate text-[12.5px] text-textMuted">{value}</span>}
      </span>
      <ChevronRight size={18} className="shrink-0 text-textMuted" />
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
      {usesTemp ? (
        <div className="mt-3">
          <div className="mb-2 flex items-center justify-between">
            <span className="font-medium">{tr("Temperatura")}</span>
            <span className="rounded-full bg-composer px-2.5 py-0.5 font-mono text-sm text-accentPurpleLight">{Number(temp).toLocaleString(currentLanguage(), { minimumFractionDigits: 2, maximumFractionDigits: 2 })}</span>
          </div>
          <input type="range" min="0" max="2" step="0.05" value={temp} onChange={(e) => onTemp(Number(e.target.value))} className="w-full accent-[#7c3aed]" aria-label={tr("Temperatura")} />
        </div>
      ) : (
        <p className="mt-2 text-xs leading-relaxed text-textMuted">{tr("\n          Este preset usa a amostragem padrão da rota; a temperatura anterior\n          ")}{chat.temperature != null ? ` (${Number(chat.temperature).toFixed(2)})` : ''}{tr(" fica guardada, mas não é enviada.\n        ")}</p>
      )}
    </div>
  );
}

// Glass avatar: photo with a glass rim, or the initial in a translucent tile (no colorful gradient).
function GlassAvatar({ name, avatar }) {
  useLanguage();
  if (avatar) return <Avatar name={name} avatar={avatar} size={56} />;
  const initial = [...(name || '?').trim()][0]?.toUpperCase() || '?';
  return <span className="mc-tile mc-tile-lg text-[22px] font-semibold">{initial}</span>;
}

export function SubPage({ title, onBack, children, action, footer }) {
  useLanguage();
  return (
    <div className="mc-drawer-main-scroller min-h-0 flex-1 overflow-y-auto">
      <StairList className="min-h-full">
        <div className="sticky top-0 z-20 px-[10px] pb-[10px] pt-1">
          <div className="mc-bubble flex h-11 items-center gap-2 rounded-full px-3">
            <button onClick={onBack} className="p-1" aria-label={tr("Voltar")}><ChevronLeft size={22} /></button>
            <h2 className="flex-1 truncate text-[15px] font-semibold">{title}</h2>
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
  return (
    <SubPage title={title} onBack={onBack} action={<button onClick={() => onSave(v)} className="px-3 py-1 font-semibold text-accentPurpleLight">{tr("Salvar")}</button>}>
      <div className="mc-bubble mx-[10px] rounded-[30px] p-2">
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
  const fileRef = useRef(null);

  async function submit(force = false) {
    setError('');
    try {
      const updated = await api.updateChat(chat.id, { prompt: v, baseCharacterRev: force ? undefined : chat.characterRev });
      onSaved(updated);
      onClosePage();
    } catch (e) {
      if (e.code === 'CHARACTER_CONFLICT') setConflict(e.data.current);
      else setError(e.message);
    }
  }

  return (
    <SubPage title={tr("Personalização")} onBack={onBack} action={<button onClick={() => submit(false)} className="px-3 py-1 font-semibold text-accentPurpleLight">{tr("Salvar")}</button>}>
      {error && <p role="alert" className="mx-4 mb-3 text-sm text-red-300">{tr(error)}</p>}
      <div className="mc-bubble mx-[10px] mb-2 flex h-full flex-col rounded-[26px] px-3 pb-3 pt-3">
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
          onChange={(e) => setV(e.target.value)}
          placeholder={'Ex.:\nVocê é Mira, estudante da Academia de Magia...\nPersonalidade: ...\nCenário: ...'}
          spellCheck={true}

          autoCorrect="on"
          autoCapitalize="sentences"
          className="h-[50dvh] min-h-[180px] w-full shrink-0 resize-none overflow-y-auto rounded-[20px] bg-composer p-3 text-[16px] leading-relaxed outline-none"
        />
        <input ref={fileRef} type="file" accept=".txt,text/plain" className="hidden" onChange={async (e) => { const f = e.target.files?.[0]; if (f) setV(await f.text()); e.target.value = ''; }} />
        <button onClick={() => fileRef.current?.click()} className="mt-3 flex items-center justify-center gap-2 rounded-full bg-composer py-3 text-sm text-gray-300">
          <Upload size={16} />{tr(" Importar arquivo .txt\n        ")}</button>
      </div>
    </SubPage>
  );
}
