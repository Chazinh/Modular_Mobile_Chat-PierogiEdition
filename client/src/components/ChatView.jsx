import { useConfirm } from './ConfirmProvider.jsx';
import { tr, useLanguage } from '../i18n.js';
import React, { forwardRef, memo, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import {
  ChevronLeft, ChevronRight, ChevronDown, MoreHorizontal, FastForward, RotateCcw, SendHorizontal, Square, Copy, Pencil, Trash2,
  ArrowDown, Keyboard, Layers, Info, WifiOff, Check, AlertTriangle, Image as ImageIcon, ImagePlus, Loader2,
} from 'lucide-react';
import { api, config, uuid, isNative, staleReceiptError, publicPresets } from '../api.js';
import { DEFAULT_PRESETS } from '../default-presets.js';
import { connectionSnapshot } from '../server-connection.js';
import { watchProviderCatalog } from '../provider-catalog.js';
import { useLayer } from '../nav.js';
import { Avatar, SceneText, UserText, useLongPress, copyText, useEvent } from '../ui.jsx';
import { plainText } from '../format.js';
import { canOpenMessageMenu, composerHoldsSent, isPcConnectedKind, keepsKeyboard, pickAdjacentVersion } from '../ui-helpers.js';
import { Sheet, SheetButton } from './Sheet.jsx';
import SettingsDrawer from './SettingsDrawer.jsx';
import CastScreen from './CastScreen.jsx';
import MemoryScreen from './MemoryScreen.jsx';
import BrainIcon from './BrainIcon.jsx';
import { flushStyleSettings } from '../style-settings.js';
import { useResume } from '../lifecycle.js';
import { useReadingGesture, useDrawerGesture, useTopBar } from '../gestures.js';
import AvatarViewerModal from './AvatarViewerModal.jsx';
import SceneImageModal from './SceneImageModal.jsx';
import RenameModal from './RenameModal.jsx';
import { resetPull } from '../drawer-motion.js';
import { isTransitionActive, whenTransitionIdle } from '../press-feedback.js';
import PcConnectionButton from './PcConnectionButton.jsx';

const STATUS_NOTE = {
  interrupted: 'Interrompida. O trecho recebido foi salvo.',
  length: 'Atingiu o limite de tamanho. Use Continuar para seguir.',
  error: 'A geração falhou depois de começar. O trecho recebido foi salvo.',
};

// Only a reply the provider really truncated (token limit) gets a notice; the server's own character ceiling
// already ends the text at its last complete sentence, so no warning is shown for it.
export const SCROLL_BOTTOM_THRESHOLD = 16;

export function isAtBottom(scrollHeight, clientHeight, scrollTop, threshold = SCROLL_BOTTOM_THRESHOLD) {
  if (scrollHeight == null || clientHeight == null || scrollTop == null) return true;
  return (scrollHeight - clientHeight - scrollTop) <= threshold;
}

function lengthNotice(m) {
  const finish = m.usage?.finish;
  if (finish === 'length' || finish === 'max_tokens') return tr("O provedor encerrou a resposta pelo limite de tokens. Toque em Continuar para completá-la.");
  return null;
}


const sameJson = (a, b) => a === b || JSON.stringify(a) === JSON.stringify(b);
const withoutHistory = (c) => ({ ...c, history: undefined });

// Reuses message objects that did not change (and the chat itself when nothing changed): messages are
// memoized by identity, so an identical reload does not re-render the history.
function mergeChat(prev, next) {
  if (!prev) return { chat: next, historyChanged: true };
  const old = new Map(prev.history.map((m) => [m.id, m]));
  let same = prev.history.length === next.history.length;
  const history = next.history.map((m, i) => {
    const p = old.get(m.id);
    const keep = p && sameJson(p, m) ? p : m;
    if (keep !== prev.history[i]) same = false;
    return keep;
  });
  if (same && sameJson(withoutHistory(prev), withoutHistory(next))) return { chat: prev, historyChanged: false };
  return { chat: { ...next, history: same ? prev.history : history }, historyChanged: !same };
}

export default function ChatView({ hostStatus, chatId, initialChat = null, openSettingsInitially, status, onBack, onChanged, onCreate, onOpenChat, onDeleted, desktopMode = false, chatZoom = 1, onResetChatZoom = null }) {
  const confirm = useConfirm();
  useLanguage();
  const [chat, setChat] = useState(() => initialChat || null);
  const [offline, setOffline] = useState(false);
  const [stream, setStream] = useState(null); // Presentation: phase/ack only. The SSE buffer lives in ctxRef.
  const [error, setError] = useState('');
  const [drawer, setDrawer] = useState(!!openSettingsInitially);
  const [castOpen, setCastOpen] = useState(false);
  const [memoryOpen, setMemoryOpen] = useState(false);
  const [menuMsg, setMenuMsg] = useState(null);
  const [editMsg, setEditMsg] = useState(null);
  const [versionsFor, setVersionsFor] = useState(null);
  const [detailFor, setDetailFor] = useState(null);
  const [toast, setToast] = useState('');
  const [stuck, setStuck] = useState(true);
  const [newContent, setNewContent] = useState(false);
  const [presets, setPresets] = useState(() => publicPresets(DEFAULT_PRESETS));
  const [cast, setCast] = useState([]);
  const [modelOnline, setModelOnline] = useState(null);
  const [viewerAvatar, setViewerAvatar] = useState(null);
  const [sceneImageMsgId, setSceneImageMsgId] = useState(null);
  const [generatingImages, setGeneratingImages] = useState(() => new Set());
  const [freshImages, setFreshImages] = useState(() => ({})); // { [msgId]: pulseSeq }
  const [renameOpen, setRenameOpen] = useState(false);

  const chatRef = useRef(null);
  const streamRef = useRef(null);
  const scrollRef = useRef(null);
  const viewportRef = scrollRef;
  const composerRef = useRef(null);
  const listRef = useRef(null);
  const readingRef = useRef(null);
  const followingRef = useRef(true);
  const scrollMetricsRef = useRef(null);
  const scrollFrameRef = useRef(0);
  const openedRef = useRef(false);
  const abortRef = useRef(null);
  const busyRef = useRef(false);
  const gidRef = useRef(null);
  const reloadTimer = useRef(null);
  const silentRetryTimer = useRef(null);
  const transientRetryRef = useRef(false);
  const recoveringRef = useRef(false);
  const cacheSaveTimer = useRef(null);
  const mountedRef = useRef(true);
  const versionSwitchingRef = useRef(false);
  const branchSwitchingRef = useRef(false);
  chatRef.current = chat;
  streamRef.current = stream;
  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);
  useEffect(() => setModelOnline(null), [chat?.routeId, chat?.effort]);

  const busy = !!stream;
  const flash = (t) => {
    setToast(t);
    setTimeout(() => setToast(''), 1800);
  };

  useLayer(drawer, () => setDrawer(false));
  // The bar is not part of the layer stack (nav.js): collapsing an older layer would close the menu opened from it.
  const topBar = useTopBar(!desktopMode, { scrollRef });
  // opening a panel from the bar also collapses it
  const { hide: hideBar } = topBar;
  useEffect(() => {
    if (drawer || memoryOpen || renameOpen || viewerAvatar || sceneImageMsgId) hideBar();
  }, [drawer, memoryOpen, renameOpen, viewerAvatar, sceneImageMsgId, hideBar]);

  // ---------- loading / sync ----------
  const load = useCallback(async (pending, { manual = false } = {}) => {
    try {
      const c = await api.getChat(chatId, pending?.originKind ? { origin: { server: pending.originServer, kind: pending.originKind } } : undefined);
      // Partial snapshots persisted for recovery are not finished messages.
      c.history = c.history.filter(m => m.status !== 'generating');
      // Avoid committing a heavy message-list render mid-open-transition while the GPU scales .mc-chat.
      if (isTransitionActive()) await whenTransitionIdle();
      if (!mountedRef.current) return null;
      const base = chatRef.current;
      const merged = mergeChat(base, c);
      if (openedRef.current && merged.historyChanged) setNewContent(true);
      setChat((cur) => (cur === base ? merged.chat : mergeChat(cur, c).chat)); // no content change keeps the reference: nothing re-renders
      transientRetryRef.current = false;
      clearTimeout(silentRetryTimer.current);
      setOffline(false);
      return c;
    } catch (e) {
      if (e.code === 'STALE_CONNECTION' || !mountedRef.current) return null;
      if (!e.status && chatRef.current && config.kind === 'pc' && !manual && !transientRetryRef.current) {
        transientRetryRef.current = true;
        clearTimeout(silentRetryTimer.current);
        silentRetryTimer.current = setTimeout(() => { load(pending, { manual: true }); }, 1500);
        return null;
      }
      transientRetryRef.current = false;
      setOffline(true);
      if (e.status && e.status !== 0) setError(e.message);
      return null;
    }
  }, [chatId]);

  useEffect(() => {
    if (status === 'online') {
      transientRetryRef.current = false;
      clearTimeout(silentRetryTimer.current);
      setOffline(false);
    }
  }, [status]);

  useEffect(() => {
    let alive = true;
    api.cachedChat(chatId).then(async (c) => {
      if (!alive || !c || chatRef.current) return;
      if (isTransitionActive()) await whenTransitionIdle();
      if (alive && !chatRef.current) setChat({ ...c, history: c.history.filter(m => m.status !== 'generating') });
    });
    const pending = api.getPending(chatId);
    load(pending).then((c) => {
      if (!alive || !c || busyRef.current) return;
      if (pending) recoverPending(pending, c);
      else if (c.generation) attach(c.generation);
    });
    return () => {
      alive = false;
      if (ctxRef.current) ctxRef.current.cancelled = true;
      abortRef.current?.abort();
      clearTimeout(reloadTimer.current);
      clearTimeout(silentRetryTimer.current);
      resetPull();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chatId]);

  useEffect(() => {
    let alive = true;
    let stop = null;
    const start = () => {
      if (!alive) return;
      stop = watchProviderCatalog({
        window,
        snapshot: connectionSnapshot,
        getCached: api.cachedPresets,
        getPresets: api.presets,
        onPresets: setPresets,
      });
    };
    if (isTransitionActive()) whenTransitionIdle().then(start);
    else start();
    return () => { alive = false; stop?.(); };
  }, []);

  // Debounce writes of the encrypted cache (WebCrypto + IndexedDB) to avoid
  // repeated CPU/I/O cycles on every quick state change.
  useEffect(() => {
    if (!chat) return;
    clearTimeout(cacheSaveTimer.current);
    cacheSaveTimer.current = setTimeout(() => {
      api.saveChatCache(chat);
    }, 800);
  }, [chat]);

  useEffect(() => {
    return () => {
      clearTimeout(cacheSaveTimer.current);
      if (chatRef.current) api.saveChatCache(chatRef.current);
    };
  }, []);

  // other devices / later processing (memory, review) -> reload when the revision advances
  useEffect(() => {
    const on = (e) => {
      const ev = e.detail;
      if (!ev) return;
      if (ev.type !== 'disconnect' && ev.type !== 'connection_lost') {
        setOffline(false);
      }
      if (ev.type === 'message_image_status' && ev.convId === chatId && ev.messageId) {
        setGeneratingImages((prev) => {
          const next = new Set(prev);
          if (ev.status === 'generating') next.add(ev.messageId);
          else next.delete(ev.messageId);
          return next;
        });
        if (ev.status === 'error' && ev.error) flash(ev.error);
        return;
      }
      if (ev.type === 'message_image' && ev.convId === chatId && ev.messageId) {
        setGeneratingImages((prev) => {
          if (!prev.has(ev.messageId)) return prev;
          const next = new Set(prev);
          next.delete(ev.messageId);
          return next;
        });
        if (Array.isArray(ev.images)) {
          setChat((cur) => {
            if (!cur?.history) return cur;
            return {
              ...cur,
              history: cur.history.map((x) => (x.id === ev.messageId ? { ...x, images: ev.images } : x)),
            };
          });
          if (!ev.removedId && ev.images.length > 0) {
            setFreshImages((prev) => ({ ...prev, [ev.messageId]: (prev[ev.messageId] || 0) + 1 }));
            flash(tr('Imagem da cena pronta.'));
          } else if (ev.images.length === 0) {
            setFreshImages((prev) => {
              if (!prev[ev.messageId]) return prev;
              const next = { ...prev };
              delete next[ev.messageId];
              return next;
            });
          }
        }
        return;
      }
      if ((ev.convId !== chatId && ev.type !== 'connection') || busyRef.current) return;
      const cur = chatRef.current;
      if (ev.revision != null && cur && ev.revision <= cur.revision && ev.type !== 'flags') return;
      clearTimeout(reloadTimer.current);
      reloadTimer.current = setTimeout(load, 350);
    };
    window.addEventListener('mc:event', on);
    return () => {
      window.removeEventListener('mc:event', on);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chatId, load]);
  const resume = useCallback(async (opts = {}) => {
    if (busyRef.current && gidRef.current) return reattachNow();
    if (recoveringRef.current) return;
    recoveringRef.current = true;
    try {
      {
        if (busyRef.current) {
          if (ctxRef.current) ctxRef.current.cancelled = true;
          abortRef.current?.abort();
          busyRef.current = false;
        }
        const pending = api.getPending(chatId);
        const c = await load(pending, { manual: opts?.manual === true });
        if (c && pending) await recoverPending(pending, c);
        else if (c?.generation) await attach(c.generation);
      }
    } finally { recoveringRef.current = false; }
  }, [chatId, load]);
  useResume(resume);

  // ---------- history scrolling and paging ----------
  const history = chat?.history || [];
  const visibleHistory = stream?.mode === 'regenerate' && stream?.partId
    ? history.filter(m => m.id !== stream.partId) : history;
  const [renderedCount, setRenderedCount] = useState(16);
  const prevLenRef = useRef(visibleHistory.length);
  useEffect(() => {
    if (visibleHistory.length > prevLenRef.current) {
      setRenderedCount((c) => c + (visibleHistory.length - prevLenRef.current));
    }
    prevLenRef.current = visibleHistory.length;
  }, [visibleHistory.length]);
  useEffect(() => {
    if (renderedCount >= 40 || visibleHistory.length <= renderedCount) return undefined;
    let alive = true;
    let timer = 0;
    const widen = () => {
      if (!alive) return;
      timer = setTimeout(() => {
        if (alive) setRenderedCount((c) => Math.max(c, 40));
      }, 140);
    };
    if (isTransitionActive()) whenTransitionIdle().then(widen);
    else widen();
    return () => { alive = false; clearTimeout(timer); };
  }, [renderedCount, visibleHistory.length]);
  const hasMore = visibleHistory.length > renderedCount;
  const displayedHistory = hasMore ? visibleHistory.slice(visibleHistory.length - renderedCount) : visibleHistory;
  useReadingGesture(scrollRef, !desktopMode && !drawer && !editMsg && !menuMsg);
  const openDrawer = () => { resetPull(); setDrawer(true); };
  const drawerGesture = useDrawerGesture(() => setDrawer(true), !desktopMode && !drawer && !editMsg && !menuMsg && !castOpen && !memoryOpen && !versionsFor && !detailFor && !renameOpen && !viewerAvatar && !sceneImageMsgId);
  // Reading anchor: first message whose bottom is below the visible top. Binary search over the list's
  // children (ordered by layout): ~9 geometry reads instead of one per message.
  const rememberReading = useEvent(() => {
    const el = scrollRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const top = rect.top, scaleY = el.offsetHeight ? rect.height / el.offsetHeight || 1 : 1;
    const ey = Number(el.dataset.elasticY) || 0; // elastic stretch in progress (content translateY)
    const kids = listRef.current?.children;
    let anchor = null;
    if (kids?.length) {
      let lo = 0, hi = kids.length;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if ((kids[mid].getBoundingClientRect().bottom - top) / scaleY - ey > 0) hi = mid; else lo = mid + 1;
      }
      while (lo < kids.length && !kids[lo].dataset.messageId) lo++; // skip notices/cards without an id
      anchor = kids[lo] || null;
    }
    readingRef.current = { top: el.scrollTop, id: anchor?.dataset.messageId, offset: anchor ? (anchor.getBoundingClientRect().top - top) / scaleY - ey : 0 };
  });
  const restoreReading = useEvent(() => {
    const el = scrollRef.current;
    if (!el || !chatRef.current) return;
    const end = Math.max(0, el.scrollHeight - el.clientHeight);
    let target = el.scrollTop;
    if (!openedRef.current || followingRef.current) {
      openedRef.current = true;
      target = end; // Opening and explicitly following the end share one scroll owner.
    } else if (readingRef.current) {
      const r = readingRef.current;
      const anchor = r.id ? el.querySelector(`[data-message-id="${CSS.escape(r.id)}"]`) : null;
      const rect = el.getBoundingClientRect(), scaleY = el.offsetHeight ? rect.height / el.offsetHeight || 1 : 1;
      target = anchor ? el.scrollTop + (anchor.getBoundingClientRect().top - rect.top) / scaleY - (Number(el.dataset.elasticY) || 0) - r.offset : r.top;
    }
    target = Math.max(0, Math.min(end, target));
    if (el.scrollTop !== target) el.scrollTop = target;
    scrollMetricsRef.current = { top: el.scrollTop, height: el.scrollHeight, client: el.clientHeight };
    // Keep the intended anchor through a temporary shrink or a hidden regeneration target.
    // A programmatic scroll/clamp must not replace it or opt the reader into following.
    if (followingRef.current) rememberReading();
  });
  const scheduleReading = useEvent(() => {
    if (scrollFrameRef.current) return;
    scrollFrameRef.current = requestAnimationFrame(() => {
      scrollFrameRef.current = 0;
      restoreReading();
    });
  });
  useLayoutEffect(() => {
    restoreReading();
  }, [chat, stream, error, offline, renderedCount, chatZoom, restoreReading]);
  useLayoutEffect(() => {
    const observer = new ResizeObserver(scheduleReading);
    if (scrollRef.current) observer.observe(scrollRef.current);
    if (listRef.current) observer.observe(listRef.current);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(scrollFrameRef.current);
      scrollFrameRef.current = 0;
    };
  }, [scheduleReading]);

  function onScroll() {
    const el = scrollRef.current;
    if (!el) return;
    const current = { top: el.scrollTop, height: el.scrollHeight, client: el.clientHeight };
    const previous = scrollMetricsRef.current;
    if (previous && (previous.height !== current.height || previous.client !== current.client)) {
      scheduleReading(); // Layout changed; this is not evidence of an intent to follow.
      return;
    }
    if (previous?.top === current.top) return; // Our restoration already owns this position.
    // scrollTop can be fractional whereas scrollHeight/clientHeight are rounded integers.
    const atEnd = current.height - current.client - current.top <= 16;
    followingRef.current = atEnd;
    setStuck(atEnd);
    if (atEnd) {
      setNewContent(false);
    }
    rememberReading();
    scrollMetricsRef.current = current;
  }
  const toBottom = () => {
    followingRef.current = true;
    setStuck(true);
    setNewContent(false);
    restoreReading();
    if (viewportRef.current) {
      try {
        if (typeof viewportRef.current.scrollTo === 'function') {
          viewportRef.current.scrollTo({
            top: viewportRef.current.scrollHeight,
            behavior: 'smooth'
          });
        } else {
          viewportRef.current.scrollTop = viewportRef.current.scrollHeight;
        }
      } catch {
        viewportRef.current.scrollTop = viewportRef.current.scrollHeight;
      }
    }
  };

  const updateChat = (fn) =>
    setChat((prev) => (prev ? fn(prev) : prev));

  // ---------- generation ----------
  function makeHandler(ctx) {
    return (ev) => {
      if (ctxRef.current !== ctx || ctx.cancelled) return;
      if (ev.ack) {
        ctx.acked = true;
        gidRef.current = ev.ack.generationId;
        ctx.mode = ev.ack.mode;
        ctx.partId = ev.ack.partId;
        api.setPending(chatId, { ...ctx.payload, ...api.getPending(chatId), generationId: ev.ack.generationId, mode: ctx.mode, partId: ctx.partId }).catch(()=>setError(tr("Falha ao proteger a confirmação no cache; a resposta continua salva no servidor de origem.")));
        setOffline(false);
        if (ev.ack.userMessage && (ev.ack.mode === 'send' || ev.ack.mode === 'edit')) {
          updateChat((c) => {
            const exists = c.history.some((m) => m.id === ev.ack.userMessage.id);
            if (exists) return c;
            if (ev.ack.mode === 'edit') {
              const idx = c.history.findIndex((m) => m.interactionId === ctx.targetInteraction && m.role === 'user');
              return { ...c, revision: ev.ack.revision, history: [...(idx >= 0 ? c.history.slice(0, idx) : c.history), ev.ack.userMessage] };
            }
            return { ...c, revision: ev.ack.revision, history: [...c.history, ev.ack.userMessage] };
          });
          // the server received the message: the draft can go now
          if (ctx.fromComposer) {
            composerRef.current?.clear(ctx.payload.content);
          }
        }
        if (ev.ack.mode === 'edit') setEditMsg(null);
        setNewContent(true);
        setStream((s) => ({ ...(s || {}), mode: ctx.mode, partId: ctx.partId, phase: 'waiting', ack: ev.ack }));
      }
      if (ev.context) setStream((s) => (s?.ack ? { ...s, ack: { ...s.ack, context: ev.context } } : s));
      if (ev.delta) {
        ctx.text += ev.delta; // on reconnect the server resends only what was missing
      }
      if (ev.done) {
        ctx.done = ev;
        if (ev.message) setModelOnline(!ev.error && ev.message.status !== 'error');
        else if (ev.error) setModelOnline(false);
        setNewContent(true);
        if (ev.message) {
          updateChat((c) => {
            const has = c.history.some((m) => m.id === ev.message.id);
            const history2 = has ? c.history.map((m) => (m.id === ev.message.id ? ev.message : m)) : [...c.history, ev.message];
            return { ...c, revision: ev.revision ?? c.revision, history: history2 };
          });
        }
        if (ev.error) setError(ev.error);
      }
      if (ev.error && !ev.done) { setError(ev.error); setModelOnline(false); }
    };
  }

  async function finishRun(ctx) {
    if (ctxRef.current !== ctx || ctx.cancelled || ctx.finishing) return;
    ctx.finishing = true;
    // Reconcile before re-enabling the buttons and removing the waiting card.
    const reconciled = await load(api.getPending(chatId));
    if (ctxRef.current !== ctx || ctx.cancelled) return;
    if (!reconciled) { ctx.finishing = false; return; }
    // The reply is already reconciled from the server. A failure to drop the local receipt must not leave
    // the chat "busy" forever (finishing stayed true and blocked every later finish): unlock and report it.
    // The leftover receipt is reconciled again by recoverPending on the next send.
    await api.setPending(chatId, null).catch(() => setError(tr("Não foi possível limpar o recibo do envio no cache; ele será conferido no próximo envio.")));
    setStream(null);
    busyRef.current = false;
    gidRef.current = null;
    abortRef.current = null;
    // reconcile with the server (branches, versions, flags)
    onChanged();
  }

  async function reattach(ctx, tries = 0) {
    const gid = gidRef.current;
    if (!gid || ctx.cancelled || ctx.done || ctxRef.current !== ctx) return 'superseded';
    const epoch = (ctx.epoch || 0) + 1;
    ctx.epoch = epoch;
    abortRef.current?.abort();
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    try {
      await api.attachGeneration(chatId, gid, ctx.text.length, ev => {
        if (ctx.epoch === epoch) makeHandler(ctx)(ev);
      }, ctrl.signal);
    } catch (e) {
      if (ctrl.signal.aborted || ctx.epoch !== epoch || ctx.cancelled) return 'superseded';
      if (e.status > 0 || e.code) { ctx.recoveryError = e.message; ctx.recoveryStatus = e.status; ctx.recoveryCode = e.code; setError(e.message); return 'failed'; }
      if (tries < 6 && !ctx.done) {
        await new Promise((r) => setTimeout(r, Math.min(8000, 1000 * 2 ** tries)));
        if (!ctx.done && busyRef.current && ctx.epoch === epoch && !ctx.cancelled) return reattach(ctx, tries + 1);
      }
    }
    if(ctx.cancelled || ctx.epoch !== epoch)return 'superseded';
    return ctx.done ? 'done' : 'failed';
  }

  const ctxRef = useRef(null);
  // A receipt whose origin can no longer be reached (or whose generation no longer
  // exists) is stale: it must not fake an offline state nor block the composer forever.
  const staleReceipt = ctx => staleReceiptError({ status: ctx.recoveryStatus, code: ctx.recoveryCode });
  async function discardStaleReceipt() {
    await api.setPending(chatId, null).catch(() => {});
    setStream(null);
    busyRef.current = false;
    gidRef.current = null;
    abortRef.current = null;
    setError('');
    setOffline(false);
  }
  async function reattachNow() {
    const ctx = ctxRef.current;
    if (!ctx || ctx.cancelled) return;
    if (ctx.done) return finishRun(ctx);
    setError('');
    const result=await reattach(ctx);
    if (result==='done') await finishRun(ctx);
    else if (result==='failed') {
      if (staleReceipt(ctx)) { await discardStaleReceipt(); await load(); return; }
      setOffline(true);
      setError(ctx.recoveryError || tr("A resposta continua salva no servidor de origem. Reconecte para recebê-la."));
    }
  }

  async function attach(gen) {
    busyRef.current = true;
    gidRef.current = gen.id;
    const payload = { ...api.getPending(chatId), ...(gen.originKind ? { originServer: gen.originServer, originKind: gen.originKind } : {}),
      generationId: gen.id, mode: gen.mode, partId: gen.partId };
    const ctx = { text: '', acked: true, done: null, mode: gen.mode, partId: gen.partId, payload };
    ctxRef.current = ctx;
    setStream({ phase: 'waiting', mode: gen.mode, partId: gen.partId });
    try { await api.setPending(chatId, payload); }
    catch (e) { busyRef.current = false; setStream(null); setError(e.message); return; }
    if (ctx.cancelled) return;
    const result=await reattach(ctx);
    if (result==='done') await finishRun(ctx);
    else if (result==='failed') {
      if (staleReceipt(ctx)) { await discardStaleReceipt(); await load(); return; }
      setOffline(true);
      setError(ctx.recoveryError || tr("Conexão interrompida. A resposta permanece no servidor de origem; aguarde a recuperação."));
    }
  }

  async function recoverPending(pending, loadedChat = chatRef.current) {
    try {
      const generation = await api.queryOperation(chatId, pending);
      if (generation.completed || (!generation.id && generation.status === 'completed')) {
        await load(pending);
        await api.setPending(chatId, null);
        return true;
      }
      return attach(generation);
    } catch (e) {
      if (staleReceipt({ recoveryStatus: e.status, recoveryCode: e.code })) {
        // The active chat proves whether a generation is still running. Dropping the
        // receipt also drops the false "offline"/"reconfigure the origin PC" banner.
        await discardStaleReceipt();
        if (loadedChat?.generation) return attach(loadedChat.generation);
        return false;
      }
      setError(e.message);
      if (!e.status && (!e.code || e.code === 'ORIGIN_UNAVAILABLE' || e.data?.offline)) setOffline(true);
      return false;
    }
  }

  async function run(payload, { fromComposer = false, recovery = false } = {}) {
    if (busyRef.current || (offline && !recovery)) return false;
    if (config.kind === 'pc') {
      const targetPreset = chatRef.current?.presetId;
      const targetRoute = chatRef.current?.routeId;
      if (targetPreset === 'mobile-local' || targetPreset === 'mobile-api' || targetRoute === 'mobile-local' || targetRoute?.startsWith('mobile-api:')) {
        setError(tr('Modelos locais do Android não podem ser executados no servidor do PC. Escolha outro modelo nas opções do chat.'));
        return false;
      }
    }
    const pending = api.getPending(chatId);
    if (pending) {
      // Reconcile first: a receipt whose origin disappeared must not block new messages.
      await recoverPending(pending, chatRef.current);
      if (busyRef.current) return false;
      if (api.getPending(chatId)) {
        setError(tr('Há um envio pendente de confirmação no servidor de origem. Recupere-o antes de enviar novamente.'));
        return false;
      }
    }
    busyRef.current = true;
    setError('');
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    payload = { ...payload, opId: payload.opId || uuid() };
    const target = payload.mode === 'regenerate' ? [...(chatRef.current?.history || [])].reverse().find(m => m.role === 'assistant') : null;
    const ctx = { text: '', acked: false, done: null, fromComposer: fromComposer || (recovery && payload.mode === 'send'),
      targetInteraction: payload.messageId, payload, mode: payload.mode, partId: target?.id, epoch: 0 };
    ctxRef.current = ctx;
    setStream({ phase: 'sending', mode: payload.mode, partId: target?.id });
    try { await flushStyleSettings(); } catch (e) {
      if (ctx.cancelled) return false;
      busyRef.current = false;
      setStream(null);
      setError('Não foi possível salvar o estilo antes de gerar. ' + e.message);
      return false;
    }
    if (ctx.cancelled || ctrl.signal.aborted) return false;
    try {
      await api.sendMessage(chatId, payload, ev => { if (ctx.epoch === 0) makeHandler(ctx)(ev); }, ctrl.signal);
    } catch (e) {
      if (ctx.cancelled || ctx.stopRequested) return false;
      if (e.status === 499 || e.code === 'GENERATION_CANCELLED') {
        await api.setPending(chatId, null).catch(() => {});
        setStream(null);
        busyRef.current = false;
        gidRef.current = null;
        abortRef.current = null;
        return false;
      }
      if (e.name === 'AbortError' && ctx.acked && !ctx.done) {
        /* manual reconnection in progress */
      } else if (!ctx.acked) {
        // Without ack, receipt is uncertain. Keep the draft and the origin for read-only recovery.
        setError(e.status === 422 ? e.message : e.message);
        if (e.status > 0 && !['AMBIGUOUS_WRITE', 'UNKNOWN_ORIGIN', 'OPERATION_MISMATCH'].includes(e.code)) await api.setPending(chatId, null);
        else setOffline(true);
        setStream(null);
        busyRef.current = false;
        abortRef.current = null;
        return false;
      }
    }
    if (ctx.cancelled || ctx.stopRequested) return false;
    if (ctx.epoch > 0 && !ctx.done) return ctx.acked;
    if (ctx.acked && !ctx.done && ctx.epoch === 0) {
      const result=await reattach(ctx);
      if(result==='superseded')return ctx.acked;
    }
    if (ctx.cancelled || ctx.stopRequested) return false;
    if (ctx.epoch > 1 && !ctx.done) return ctx.acked;
    if (ctx.done) await finishRun(ctx);
    else { setOffline(true); setError(tr("Conexão interrompida. A resposta permanece no servidor de origem; aguarde a recuperação.")); }
    return ctx.acked;
  }

  async function interruptActiveGeneration({ silent = false } = {}) {
    const ctx = ctxRef.current;
    const gid = gidRef.current;
    const pending = api.getPending(chatId);
    const opId = ctx?.payload?.opId || pending?.opId;
    if (!ctx && !busyRef.current && !gid) return true;
    if (ctx) ctx.stopRequested = true;
    setStream((s) => (s ? { ...s, stopping: true } : s));
    const body = opId ? { opId } : undefined;
    if (!gid) {
      if (ctx) ctx.cancelled = true;
      abortRef.current?.abort();
      await api.setPending(chatId, null).catch(() => {});
      setStream(null);
      busyRef.current = false;
      gidRef.current = null;
      abortRef.current = null;
      await api.stopGeneration(chatId, 'active', body).catch(() => {});
      if (!silent) {
        await load();
        onChanged();
      }
      return true;
    }
    try {
      await api.stopGeneration(chatId, gid, body);
    } catch (e) {
      if (e?.status !== 404) {
        if (ctx) ctx.stopRequested = false;
        setStream((s) => (s ? { ...s, stopping: false } : s));
        throw e;
      }
    }
    if (silent) {
      if (ctx) ctx.cancelled = true;
      abortRef.current?.abort();
      await api.setPending(chatId, null).catch(() => {});
      setStream(null);
      busyRef.current = false;
      gidRef.current = null;
      abortRef.current = null;
      return true;
    }
    await new Promise((r) => setTimeout(r, 150));
    if (ctxRef.current === ctx && !ctx.finishing && !ctx.cancelled) {
      abortRef.current?.abort();
      await finishRun(ctx);
    }
    return true;
  }

  async function stop() {
    try {
      await interruptActiveGeneration({ silent: false });
    } catch (e) {
      setError(e.message);
    }
  }

  function send(text) {
    const content = text.trim();
    if (!content || busy) return;
    const maxChars = chat?.presetId === 'muse-spark-13' ? 64000 : 6000;
    if (text.length > maxChars) return setError(tr(maxChars === 64000 ? "Sua mensagem pode ter no máximo 64.000 caracteres." : "Sua mensagem pode ter no máximo 6.000 caracteres."));
    run({ mode: 'send', content }, { fromComposer: true });
  }

  let lastAsst = null;
  for (let i = history.length - 1; i >= 0; i--) if (history[i].role === 'assistant') { lastAsst = history[i]; break; }
  // Stable callbacks: messages are memoized and only render when their own content changes.
  const openMenu = useEvent((m) => { if (canOpenMessageMenu(m, busy)) setMenuMsg(m); });
  const onBranch = useEvent((m, d) => switchBranch(m, d));
  const onVersions = useEvent((m) => setVersionsFor(m));
  const onVersionStep = useEvent((m, d) => switchVersion(m, d));
  const onContinue = useEvent(() => {
    run({ mode: 'continue' });
  });
  const onRegenerate = useEvent(() => {
    run({ mode: 'regenerate' });
  });
  const onStop = useEvent(() => stop());
  const lastIsAssistant = history.length > 0 && history[history.length - 1].role === 'assistant';

  async function copyMsg(m) {
    setMenuMsg(null);
    flash((await copyText(m.content)) ? tr("Copiado") : tr("Não foi possível copiar"));
  }

  async function deleteMsg(m) {
    setMenuMsg(null);
    if (!await confirm(m.role === 'user' ? tr("Apagar esta mensagem e as respostas dela? (fica na lixeira por 30 dias)") : tr("Apagar esta resposta? (fica na lixeira por 30 dias)"))) return;
    try {
      if (busyRef.current) await interruptActiveGeneration({ silent: true });
      await api.deleteMessage(chatId, m.id);
      await load();
      onChanged();
    } catch (e) {
      setError(e.message);
    }
  }

  async function saveEdit(m, content) {
    const text = content.trim();
    if (!text || text === m.content) { setEditMsg(null); return; }
    if (m.role === 'user') {
      if (busyRef.current) {
        await interruptActiveGeneration({ silent: true });
      }
      const targetId = m.interactionId || m.id;
      const accepted = await run({ mode: 'edit', messageId: targetId, content: text });
      if (!accepted && !ctxRef.current?.stopRequested) {
        throw new Error(tr("A correção não foi enviada. Confira a conexão e tente novamente."));
      }
      return;
    }
    try {
      const saved = await api.editMessage(chatId, m.id, text);
      updateChat((c) => ({ ...c, revision: saved.revision, history: c.history.map((x) => (x.id === m.id ? { ...saved } : x)) }));
      onChanged();
      setEditMsg(null);
    } catch (e) {
      throw e;
    }
  }

  async function switchBranch(m, delta) {
    const b = m.branch;
    if (!b || busyRef.current || offline || branchSwitchingRef.current) return;
    branchSwitchingRef.current = true;
    const target = b.ids[(b.index - 1 + delta + b.count) % b.count];
    try {
      const c = await api.activateBranch(chatId, target);
      setChat(c);
      onChanged();
    } catch (e) {
      setError(e.message);
    } finally {
      branchSwitchingRef.current = false;
    }
  }

  async function switchVersion(m, delta) {
    if (!m || (m.versionCount || 0) < 2 || busyRef.current || offline || versionSwitchingRef.current) return;
    versionSwitchingRef.current = true;
    try {
      const res = await api.versions(chatId, m.id);
      const next = pickAdjacentVersion(res?.versions, m.versionId, delta);
      if (!next || next.id === m.versionId) return;
      const saved = await api.selectVersion(chatId, m.id, next.id);
      updateChat((c) => ({
        ...c,
        revision: saved.revision ?? c.revision,
        history: c.history.map((x) => (x.id === saved.id ? saved : x)),
      }));
      onChanged();
    } catch (e) {
      setError(e.message);
    } finally {
      versionSwitchingRef.current = false;
    }
  }

  const loadCast = useCallback(() => api.cast(chatId).then((r) => setCast((prev) => (sameJson(prev, r.cast) ? prev : r.cast))).catch(() => {}), [chatId]);
  useEffect(() => {
    if (!isTransitionActive()) {
      loadCast();
      return undefined;
    }
    let alive = true;
    whenTransitionIdle().then(() => { if (alive) loadCast(); });
    return () => { alive = false; };
  }, [loadCast, chat?.characterRev]);
  useEffect(() => {
    const on = (e) => e.detail.convId === chatId && ['cast', 'memory', 'character'].includes(e.detail.type) && loadCast();
    window.addEventListener('mc:event', on);
    return () => window.removeEventListener('mc:event', on);
  }, [chatId, loadCast]);

  const presetInfo = presets?.presets?.find((p) => p.id === chat?.presetId)
    || presets?.presets?.find((p) => p.groupRoute && p.groupRoute === chat?.routeId)
    || presets?.presets?.find((p) => p.routes?.some((r) => r.id === chat?.routeId));
  const recentReply = history.at(-1);
  const recoveredOnline = recentReply?.role === 'assistant' && recentReply.status !== 'error'
    && (!recentReply.model || recentReply.model === chat?.routeId)
    && (recentReply.effort == null || recentReply.effort === chat?.effort);
  const connected = !offline && (modelOnline ?? recoveredOnline);
  const isPc = isPcConnectedKind(config.kind);
  const serverOnline = !offline && (status ? status === 'online' : true);
  const isChecking = status === 'checking';
  const handleTitle = serverOnline
    ? (isPc ? tr("Conectado ao PC · toque ou puxe para baixo") : tr("Host local (AutoHost) · toque ou puxe para baixo"))
    : isChecking
      ? tr("Verificando conexão · toque ou puxe para baixo")
      : tr("Sem conexão com o servidor ativo · toque ou puxe para baixo");
  const showHostStatus = hostStatus && !drawer;
  const onGenerateSceneImage = useEvent(async (msg) => {
    if (!msg?.id || offline) return;
    setGeneratingImages((prev) => {
      if (prev.has(msg.id)) return prev;
      const next = new Set(prev);
      next.add(msg.id);
      return next;
    });
    try {
      const res = await api.generateMessageImage(chatId, msg.id);
      if (Array.isArray(res?.images)) {
        setChat((cur) => {
          if (!cur?.history) return cur;
          return {
            ...cur,
            history: cur.history.map((x) => (x.id === msg.id ? { ...x, images: res.images } : x)),
          };
        });
        if (res.images.length > 0) {
          setFreshImages((prev) => ({ ...prev, [msg.id]: (prev[msg.id] || 0) + 1 }));
        }
        flash(tr('Imagem da cena pronta.'));
      }
    } catch (err) {
      flash(err?.message || tr('Não foi possível gerar a imagem da cena.'));
    } finally {
      setGeneratingImages((prev) => {
        if (!prev.has(msg.id)) return prev;
        const next = new Set(prev);
        next.delete(msg.id);
        return next;
      });
    }
  });
  const onOpenSceneImage = useEvent((msg) => {
    if (!msg?.id) return;
    setFreshImages((prev) => {
      if (!prev[msg.id]) return prev;
      const next = { ...prev };
      delete next[msg.id];
      return next;
    });
    setSceneImageMsgId(msg.id);
  });
  const onDeleteSceneImage = useEvent(async (msg, imageId) => {
    if (!msg?.id || !imageId) return;
    const res = await api.deleteMessageImage(chatId, imageId);
    const remaining = Array.isArray(res?.images)
      ? res.images
      : (Array.isArray(msg.images) ? msg.images.filter((img) => img.id !== imageId) : []);
    setChat((cur) => {
      if (!cur?.history) return cur;
      return {
        ...cur,
        history: cur.history.map((x) => (x.id === msg.id ? { ...x, images: remaining } : x)),
      };
    });
    if (remaining.length === 0) {
      setSceneImageMsgId(null);
      setFreshImages((prev) => {
        if (!prev[msg.id]) return prev;
        const next = { ...prev };
        delete next[msg.id];
        return next;
      });
    }
  });
  const activeSceneImageMsg = sceneImageMsgId ? history.find((m) => m.id === sceneImageMsgId) : null;

  return (
    <div {...(desktopMode ? {} : drawerGesture)} className={desktopMode ? 'mc-chat mc-desktop-chat flex flex-col' : 'mc-chat fixed inset-0 z-[35] flex flex-col bg-bgDark'}>
      {desktopMode ? (
        <header className="mc-desktop-header">
          <div className="mc-col flex items-center justify-between gap-3">
            <div className="flex min-w-0 flex-1 items-center gap-2.5">
              <button
                onClick={() => setViewerAvatar({ name: chat?.name, avatar: chat?.avatar })}
                className="shrink-0 active:scale-95 transition-transform"
                aria-label={tr("Ver avatar")}
              >
                <Avatar name={chat?.name} avatar={chat?.avatar} size={36} round />
              </button>
              <div className="min-w-0 leading-tight">
                <button
                  onClick={() => setRenameOpen(true)}
                  className="flex max-w-full items-center gap-1.5 text-left active:opacity-80"
                  aria-label={tr("Renomear conversa")}
                >
                  <span className="truncate text-[15px] font-semibold">{chat?.name || '...'}</span>
                  <Pencil size={12} className="shrink-0 text-textMuted opacity-70" />
                </button>
                <button
                  onClick={openDrawer}
                  className="flex max-w-full items-center gap-1.5 text-left text-[12px] text-textMuted hover:text-white"
                  aria-label={tr("Opções do modelo")}
                >
                  <span className="truncate">{presetInfo?.label || chat?.routeId?.split('/').pop()}</span>
                  <span
                    title={connected ? tr("Modelo conectado: resposta recebida") : tr("Conexão do modelo ainda não confirmada")}
                    aria-label={connected ? tr("Modelo conectado") : tr("Modelo sem conexão confirmada")}
                    className={`inline-block h-2 w-2 shrink-0 rounded-full ${connected ? 'bg-emerald-400' : 'bg-gray-500'}`}
                  />
                </button>
              </div>
            </div>
            <div className="flex shrink-0 items-center gap-2">
              {chatZoom !== 1 && (
                <button
                  type="button"
                  onClick={() => onResetChatZoom?.()}
                  className="mc-glass-pill flex h-8 items-center justify-center rounded-full px-2.5 text-[11px] font-semibold tabular-nums text-accentPurpleLight shadow-lg active:scale-95"
                  aria-label={tr("Redefinir zoom do chat (Ctrl+0)")}
                  title={tr("Redefinir zoom do chat (Ctrl+0)")}
                >
                  {Math.round(chatZoom * 100)}%
                </button>
              )}
              <button
                onClick={() => setMemoryOpen(true)}
                className="mc-glass-pill relative flex h-10 w-10 items-center justify-center rounded-full shadow-lg active:scale-90 transition-transform"
                aria-label={tr("Memória")}
                title={tr("Memória")}
              >
                <BrainIcon size={20} />
                {chat?.memorySummary?.pending > 0 && <span className="absolute right-1.5 top-1.5 h-2 w-2 rounded-full bg-accentPurpleLight ring-2 ring-black/40" />}
              </button>
              <button
                onClick={openDrawer}
                className="mc-glass-pill flex h-10 w-10 items-center justify-center rounded-full shadow-lg active:scale-90 transition-transform"
                aria-label={tr("Opções")}
                title={tr("Opções da conversa")}
              >
                <MoreHorizontal size={22} />
              </button>
            </div>
          </div>
        </header>
      ) : (
        <>
          {/* Invisible top-edge pull strip: 1st pull-down reveals the pill ('peek'), 2nd bursts the bubble ('open') */}
          <div
            ref={topBar.revealZoneRef}
            aria-hidden="true"
            className={`mc-bar-reveal-zone ${topBar.open ? 'mc-bar-reveal-inactive' : ''}`}
          />
          {/* Stealth pill wrapper: hidden at rest while reading, slides down on 1st pull-down */}
          <div
            className={`mc-bar-peek-shell ${topBar.peek ? 'mc-bar-peek-visible' : ''} ${topBar.open ? 'mc-bar-open' : ''}`}
            style={{ top: 'calc(var(--sat) + 6px)' }}
          >
            <button
              ref={topBar.handleRef}
              onClick={topBar.onHandleClick}
              className={`mc-bar-handle mc-glass-pill ${topBar.open ? 'mc-bar-open' : ''}`}
              aria-label={tr("Mostrar barra superior")}
              aria-expanded={topBar.open}
              aria-hidden={topBar.stage === 'hidden'}
              tabIndex={topBar.stage === 'hidden' ? -1 : 0}
              title={handleTitle}
            >
              <span className={`mc-bar-dot ${serverOnline ? (isPc ? 'mc-on' : 'mc-local') : ''} ${isChecking ? 'mc-dot-checking' : ''}`} />
              <span className="mc-bar-handle-label">{chat?.name || '...'}</span>
            </button>
          </div>
          {/* the bubble that swells from the dot and the pop ring (moved by top-bar-motion.js) */}
          <span ref={topBar.bubbleRef} aria-hidden="true" className="mc-bar-bubble" style={{ top: 'calc(var(--sat) + 21px)' }}><span className="mc-glass-pill mc-bar-bubble-face absolute inset-0" /></span>
          <span ref={topBar.ringRef} aria-hidden="true" className="mc-bar-ring" style={{ top: 'calc(var(--sat) + 21px)' }}><span className="mc-bar-ring-face" /></span>
          {/* Detached floating header with 4 separated smoked-plum acrylic islands */}
          <header ref={topBar.barRef} className={`${topBar.settled ? 'pointer-events-auto' : 'pointer-events-none mc-bar-animating'} fixed inset-x-0 top-0 z-30 px-3`} style={{ paddingTop: 'calc(var(--sat) + 8px)' }}>
            <div className="mc-col flex items-center justify-between gap-2">
              {/* Left side: round back button + capsule with avatar and name */}
              <div className="flex items-center gap-2 min-w-0 flex-1">
                <div data-bar-item className="shrink-0">
                  <button
                    onClick={onBack}
                    className="mc-glass-pill pointer-events-auto flex h-11 w-11 items-center justify-center rounded-full shadow-lg active:scale-90 transition-transform"
                    aria-label={tr("Voltar")}
                  >
                    <ChevronLeft size={24} />
                  </button>
                </div>
                <div data-bar-item className="flex min-w-0"><div className="mc-glass-pill mc-identity-pill pointer-events-auto flex min-w-0 items-center gap-2 h-11 rounded-full pl-1 pr-3.5 shadow-lg">
                  <button
                    onClick={() => setViewerAvatar({ name: chat?.name, avatar: chat?.avatar })}
                    className="shrink-0 active:scale-95 transition-transform"
                    aria-label={tr("Ver avatar")}
                  >
                    <Avatar name={chat?.name} avatar={chat?.avatar} size={32} round />
                  </button>
                  <div className="min-w-0 leading-tight">
                    <button
                      onClick={() => setRenameOpen(true)}
                      className="flex items-center gap-1.5 text-left max-w-full active:opacity-80"
                      aria-label={tr("Renomear conversa")}
                    >
                      <span className="truncate text-[14px] font-semibold">{chat?.name || '...'}</span>
                      <Pencil size={12} className="shrink-0 text-textMuted opacity-70" />
                    </button>
                    <button
                      onClick={openDrawer}
                      className="flex max-w-full items-center gap-1.5 text-[11px] text-textMuted text-left"
                      aria-label={tr("Opções do modelo")}
                    >
                      <span className="truncate">{presetInfo?.label || chat?.routeId?.split('/').pop()}</span>
                      <span
                        title={connected ? tr("Modelo conectado: resposta recebida") : tr("Conexão do modelo ainda não confirmada")}
                        aria-label={connected ? tr("Modelo conectado") : tr("Modelo sem conexão confirmada")}
                        className={`inline-block h-2 w-2 shrink-0 rounded-full ${connected ? 'bg-emerald-400' : 'bg-gray-500'}`}
                      />
                    </button>
                  </div>
                </div></div>
              </div>

              {/* Right side: independent round memory and options buttons */}
              <div className="flex items-center gap-2 shrink-0">
                <div data-bar-item>
                  <button
                    onClick={() => setMemoryOpen(true)}
                    className="mc-glass-pill pointer-events-auto relative flex h-11 w-11 items-center justify-center rounded-full shadow-lg active:scale-90 transition-transform"
                    aria-label={tr("Memória")}
                  >
                    <BrainIcon size={22} />
                    {chat?.memorySummary?.pending > 0 && <span className="absolute right-1.5 top-1.5 h-2 w-2 rounded-full bg-accentPurpleLight ring-2 ring-black/40" />}
                  </button>
                </div>
                <div data-bar-item>
                  <button
                    onClick={openDrawer}
                    className="mc-glass-pill pointer-events-auto flex h-11 w-11 items-center justify-center rounded-full shadow-lg active:scale-90 transition-transform"
                    aria-label={tr("Opções")}
                  >
                    <MoreHorizontal size={24} />
                  </button>
                </div>
              </div>
            </div>
          </header>
        </>
      )}

      <div
        ref={scrollRef}
        data-keep-keyboard=""
        onScroll={onScroll}
        onPointerDown={!desktopMode ? (topBar.open ? topBar.hide : (topBar.stage === 'peek' ? topBar.onBodyPointerDown : undefined)) : undefined}
        className={`mc-scroll relative min-h-0 flex-1 overflow-y-auto ${desktopMode ? 'px-5' : 'px-3.5'}`}
        style={desktopMode ? { paddingTop: '20px', paddingBottom: '20px' } : {
          paddingTop: 'calc(var(--sat) + 20px)',
          paddingBottom: 'calc(var(--sab) + 72px)',
        }}
      >
        <div ref={listRef} className="mc-col space-y-3 mc-read" style={desktopMode && chatZoom !== 1 ? { zoom: chatZoom } : undefined}>
          {showHostStatus && <div className="mb-2">{showHostStatus}</div>}
          {offline && (
            <div className="flex items-center gap-2 rounded-xl bg-yellow-500/10 px-3 py-2 text-xs text-yellow-300 mb-2">
              <WifiOff size={14} />{tr("Sem conexão com o servidor ativo (PC ou aparelho). Você pode ler e escrever rascunhos; o envio precisa de um host disponível.")}<button className="ml-auto underline" onClick={() => resume({ manual: true })}>{tr("Tentar de novo")}</button>
            </div>
          )}
          {chat && history.length === 0 && !busy && (
            <p className="pt-16 text-center text-sm text-textMuted">{tr("\n              Comece a conversa. Personalize o personagem em ")}<b>{tr("⋯ → Personalização")}</b>.
            </p>
          )}
          {hasMore && (
            <div className="py-2 text-center">
              <button
                type="button"
                onClick={() => setRenderedCount((c) => Math.min(visibleHistory.length, c + 40))}
                className="rounded-full bg-surface px-4 py-1.5 text-xs font-medium text-textMuted ring-1 ring-white/10 active:opacity-80"
              >{tr("\n                Carregar mensagens anteriores (")}{visibleHistory.length - displayedHistory.length})
              </button>
            </div>
          )}
          {displayedHistory.map((m) => {
            if (m.role === 'user') return <UserBubble key={m.id} m={m} busy={!!m.branch && busy} offline={!!m.branch && offline} onLongPress={openMenu} onBranch={onBranch} />;
            const isLast = m.id === lastAsst?.id && history[history.length - 1]?.id === m.id;
            const hasVersions = (m.versionCount || 0) > 1;
            return (
              <AssistantCard
                key={m.id}
                m={m}
                isLast={isLast}
                busy={(isLast || hasVersions) && busy}
                offline={offline}
                imageGenerating={generatingImages.has(m.id)}
                imageFreshSeq={freshImages[m.id] || 0}
                onLongPress={openMenu}
                onVersions={onVersions}
                onVersionStep={onVersionStep}
                onContinue={onContinue}
                onRegenerate={onRegenerate}
                onGenerateImage={onGenerateSceneImage}
                onOpenImage={onOpenSceneImage}
              />
            );
          })}
          {busy && <StreamCard onStop={onStop} idle={offline} stopping={!!stream?.stopping} />}
          {error && (
            <div className="rounded-xl bg-red-500/10 px-3 py-2 text-sm text-red-300">
              <div className="flex items-start gap-2">
                <span className="flex-1 break-words">{tr(error)}</span>
                <button onClick={() => setError('')} className="shrink-0 text-xs underline">{tr("fechar")}</button>
              </div>
              <PcConnectionButton />
              {isNative() && (String(error).includes('compacto') || String(error).includes('standby') || String(error).includes('LOCAL_')) && (
                <button
                  type="button"
                  onClick={async () => {
                    try {
                      await api.localActivate();
                      setError(tr('Download/ativação do modelo iniciada. Acompanhe a barra de progresso no topo.'));
                    } catch (e) {
                      setError(e.message);
                    }
                  }}
                  className="mt-2 block rounded-full bg-accentPurple px-4 py-1.5 text-xs font-semibold text-white active:scale-95"
                >
                  {tr('Baixar e ativar modelo compacto (~1.1 GB)')}
                </button>
              )}
              {config.kind === 'pc' && (chat?.presetId === 'mobile-local' || String(error).includes('Modelos locais')) && (
                <button
                  type="button"
                  onClick={async () => {
                    try {
                      const updated = await api.updateChat(chatId, { presetId: 'gemini-helium', routeId: 'antigravity:gemini-helium', effort: 'low' });
                      onSaved?.(updated);
                      setError('');
                    } catch (e) {
                      setError(e.message);
                    }
                  }}
                  className="mt-2 block rounded-full bg-accentPurple px-4 py-1.5 text-xs font-semibold text-white active:scale-95"
                >
                  {tr('Mudar para modelo do PC/nuvem (Gemini Helium)')}
                </button>
              )}
            </div>
          )}
          {!busy && history.length > 0 && !lastIsAssistant && (
            <div className="mc-assistant">
              <ChatActions offline={offline} retry onRegenerate={onRegenerate} />
            </div>
          )}
        </div>
        {!stuck && (
          <button
            onClick={toBottom}
            className={`mc-glass-pill ${desktopMode ? 'sticky bottom-4 float-right mr-1' : 'fixed bottom-[calc(var(--sab)+74px)] right-4'} z-20 flex h-10 w-10 items-center justify-center rounded-full active:scale-90`}
            aria-label={tr("Ir para o fim")}
          >
            <ArrowDown size={20} />
          </button>
        )}
      </div>

      <Composer ref={composerRef} desktopMode={desktopMode} chatId={chatId} busy={busy} offline={offline} onSend={send} onStorageError={setError} maxChars={chat?.presetId === 'muse-spark-13' ? 64000 : 6000} />
      {drawer && chat && (
        <SettingsDrawer
          chat={chat}
          presets={presets}
          busy={busy}
          onClose={() => setDrawer(false)}
          onSaved={(patch) => {
            updateChat((c) => ({ ...c, ...patch }));
            onChanged();
          }}
          onHistoryCleared={() => {
            load();
            loadCast();
            onChanged();
          }}
          onOpenCast={() => setCastOpen(true)}
          onCreate={onCreate}
          onOpenChat={onOpenChat}
          onDeleted={onDeleted}
        />
      )}
      {castOpen && <CastScreen chatId={chatId} persona={chat?.persona} onClose={() => setCastOpen(false)} onChanged={loadCast} />}
      {memoryOpen && <MemoryScreen chatId={chatId} onClose={() => setMemoryOpen(false)} />}

      {menuMsg && (
        <Sheet onClose={() => setMenuMsg(null)} title={plainText(menuMsg.content).slice(0, 120)}>
          <SheetButton icon={<Copy size={20} />} label={tr("Copiar")} onClick={() => copyMsg(menuMsg)} />
          <SheetButton
            icon={<Pencil size={20} />}
            label={menuMsg.role === 'user' ? tr("Editar e reenviar (novo ramo)") : tr("Editar")}
            onClick={() => {
              setEditMsg(menuMsg);
              setMenuMsg(null);
            }}
          />
          {menuMsg.role === 'assistant' && menuMsg.versionCount > 1 && (
            <SheetButton icon={<Layers size={20} />} label={tr("Alternativas ({0})", [menuMsg.versionCount])} onClick={() => { setVersionsFor(menuMsg); setMenuMsg(null); }} />
          )}
          {menuMsg.role === 'assistant' && (
            <SheetButton icon={<Info size={20} />} label={tr("Detalhes")} onClick={() => { setDetailFor(menuMsg); setMenuMsg(null); }} />
          )}
          <SheetButton icon={<Trash2 size={20} />} label={tr("Apagar")} danger onClick={() => deleteMsg(menuMsg)} />
        </Sheet>
      )}

      {editMsg && <EditSheet msg={editMsg} onCancel={() => setEditMsg(null)} onSave={(t) => saveEdit(editMsg, t)} maxChars={chat?.presetId === 'muse-spark-13' ? 64000 : 6000} />}
      {versionsFor && (
        <VersionsSheet
          chatId={chatId}
          msg={versionsFor}
          onClose={() => setVersionsFor(null)}
          onSelected={(saved) => {
            updateChat((c) => ({ ...c, revision: saved.revision, history: c.history.map((x) => (x.id === saved.id ? saved : x)) }));
            setVersionsFor(null);
            onChanged();
          }}
        />
      )}
      {detailFor && <DetailSheet msg={detailFor} chat={chat} onClose={() => setDetailFor(null)} />}

      {toast && (
        <div className="pointer-events-none fixed inset-x-0 bottom-28 z-[105] flex justify-center">
          <span className="rounded-full bg-white/90 px-4 py-2 text-sm font-medium text-black">{tr(toast)}</span>
        </div>
      )}

      {viewerAvatar && (
        <AvatarViewerModal item={viewerAvatar} onClose={() => setViewerAvatar(null)} />
      )}

      {activeSceneImageMsg && (
        <SceneImageModal
          chatId={chatId}
          chatName={chat?.name}
          images={activeSceneImageMsg.images || []}
          generating={generatingImages.has(activeSceneImageMsg.id)}
          onGenerate={() => onGenerateSceneImage(activeSceneImageMsg)}
          onDelete={(imageId) => onDeleteSceneImage(activeSceneImageMsg, imageId)}
          onClose={() => setSceneImageMsgId(null)}
          onNotice={flash}
        />
      )}

      {renameOpen && (
        <RenameModal
          initial={chat?.name || ''}
          onClose={() => setRenameOpen(false)}
          onSave={async (newName) => {
            await api.updateChat(chatId, { name: newName });
            updateChat((c) => ({ ...c, name: newName }));
            onChanged();
          }}
        />
      )}
    </div>
  );
}

export function VerdictDot({ verdict }) {
  useLanguage();
  const map = {
    forwarded: ['bg-emerald-400', 'Esforço confirmado no pedido enviado ao provedor'],
    not_forwarded: ['bg-red-400', 'O provedor recebeu um esforço diferente do preset'],
    unverified: ['bg-gray-500', 'Não foi possível conferir no registro do provedor'],
    confirmed: ['bg-emerald-400', 'Esforço confirmado nesta rota'],
    sent_unconfirmed: ['bg-yellow-400', 'Esforço enviado, mas a rota não permite confirmar'],
    ignored: ['bg-orange-400', 'Esforço enviado, sem efeito mensurável nos testes (não validado)'],
    not_validated: ['bg-gray-500', 'Rota ainda não validada'],
    error: ['bg-red-400', 'Falha na validação'],
  };
  const [cls, label] = map[verdict] || map.not_validated;
  return <span title={tr(label)} aria-label={tr(label)} className={`inline-block h-2 w-2 shrink-0 rounded-full ${cls}`} />;
}

const UserBubble = memo(function UserBubble({ m, busy, offline, onLongPress, onBranch }) {
  useLanguage();
  const press = useLongPress(() => onLongPress(m));
  return (
    <div data-message-id={m.id} className="flex flex-col items-end">
      <div {...press} className="mc-msg mc-user-bubble max-w-[85%] rounded-[20px] rounded-br-[6px] px-4 py-3">
        <UserText text={m.content} />
        {m.edited && <span className="mt-1 block text-right text-[11px] text-textMuted">{tr("editada")}</span>}
      </div>
      {m.branch && (
        <div className="mt-1 flex items-center gap-1 text-xs text-textMuted">
          <button type="button" disabled={busy || offline} onClick={() => onBranch(m, -1)} className="p-1 disabled:opacity-35" aria-label={tr("Ramo anterior")}><ChevronLeft size={14} /></button>{tr("\n          ramo ")}{m.branch.index}/{m.branch.count}
          <button type="button" disabled={busy || offline} onClick={() => onBranch(m, 1)} className="p-1 disabled:opacity-35" aria-label={tr("Próximo ramo")}><ChevronRight size={14} /></button>
        </div>
      )}
    </div>
  );
});

const AssistantCard = memo(function AssistantCard({ m, isLast, busy, offline, imageGenerating = false, imageFreshSeq = 0, onContinue, onRegenerate, onLongPress, onVersions, onVersionStep, onGenerateImage, onOpenImage }) {
  useLanguage();
  const press = useLongPress(() => onLongPress(m));
  const note = m.status === 'length' ? null : STATUS_NOTE[m.status];
  const images = Array.isArray(m.images) ? m.images : [];
  const hasImage = images.length > 0;
  const canSceneImage = m.status !== 'generating' && m.status !== 'error';
  const showFooter = (m.versionCount > 1) || (isLast && !busy) || hasImage || imageGenerating || canSceneImage;
  const currentVersion = m.versionIndex || m.versionCount;
  const isolate = (e) => e.stopPropagation();
  return (
    <div data-message-id={m.id} className="mc-assistant">
      <div className={`mc-assistant-card ${showFooter ? 'mc-assistant-card-footer' : ''}`}>
        <div {...press} className="mc-msg">
          <SceneText text={m.content} />
          {m.edited && <span className="mt-1 block text-right text-[11px] text-textMuted">{tr("editada")}</span>}
        </div>
        {m.status === 'length' && lengthNotice(m) && (
          <div role="status" className="mt-2 flex items-start gap-2 rounded-xl bg-yellow-500/10 px-3 py-2 text-xs leading-snug text-yellow-200">
            <AlertTriangle size={14} className="mt-px shrink-0" />
            <span>{lengthNotice(m)}</span>
          </div>
        )}
        {showFooter && (
          <div className="mc-assistant-footer">
            {m.versionCount > 1 ? (
              <div className="inline-flex items-center gap-0.5 rounded-full bg-white/[0.055] px-1 py-0.5 text-[10.5px] text-textMuted">
                <button
                  type="button"
                  disabled={busy || offline}
                  onClick={() => onVersionStep(m, -1)}
                  className="inline-flex h-5 w-5 items-center justify-center rounded-full hover:bg-white/10 hover:text-white active:scale-90 disabled:opacity-35"
                  aria-label={tr("Versão anterior")}
                  title={tr("Versão anterior")}
                >
                  <ChevronLeft size={12} />
                </button>
                <button
                  type="button"
                  onClick={() => onVersions(m)}
                  className="inline-flex items-center gap-1 rounded-full px-1.5 py-0.5 hover:bg-white/10 hover:text-white"
                  aria-label={tr("Alternativas ({0})", [m.versionCount])}
                  title={tr("Alternativas desta resposta")}
                >
                  <Layers size={10} /> {currentVersion}/{m.versionCount}
                </button>
                <button
                  type="button"
                  disabled={busy || offline}
                  onClick={() => onVersionStep(m, 1)}
                  className="inline-flex h-5 w-5 items-center justify-center rounded-full hover:bg-white/10 hover:text-white active:scale-90 disabled:opacity-35"
                  aria-label={tr("Próxima versão")}
                  title={tr("Próxima versão")}
                >
                  <ChevronRight size={12} />
                </button>
              </div>
            ) : <span />}
            <div className="mc-chat-actions" onTouchStart={isolate} onPointerDown={isolate} onClick={isolate} onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); }}>
              {(canSceneImage || hasImage || imageGenerating) && (
                <button
                  type="button"
                  disabled={imageGenerating || (!hasImage && offline)}
                  aria-busy={imageGenerating || undefined}
                  onClick={() => (hasImage ? onOpenImage?.(m) : onGenerateImage?.(m))}
                  className={`mc-chat-action mc-chat-action-image ${hasImage ? 'text-accentPurpleLight' : ''}`}
                  aria-label={imageGenerating ? tr("Gerando imagem…") : hasImage ? tr("Abrir imagem da cena") : tr("Gerar imagem desta cena")}
                  title={imageGenerating ? tr("Gerando imagem…") : hasImage ? tr("Abrir imagem da cena") : tr("Gerar imagem desta cena")}
                >
                  {imageGenerating ? (
                    <Loader2 size={14} className="animate-spin text-accentPurpleLight" aria-hidden="true" />
                  ) : hasImage ? (
                    <ImageIcon size={14} aria-hidden="true" />
                  ) : (
                    <ImagePlus size={14} aria-hidden="true" />
                  )}
                  {hasImage && (
                    <span
                      className={`mc-img-count-badge ${imageFreshSeq > 0 ? 'mc-img-count-fresh' : ''}`}
                      aria-hidden="true"
                    >
                      {images.length}
                    </span>
                  )}
                  {imageFreshSeq > 0 && hasImage && (
                    <span key={imageFreshSeq} className="mc-img-plus-one" aria-hidden="true">
                      +1
                    </span>
                  )}
                </button>
              )}
              {isLast && !busy && (
                <>
                  {(canSceneImage || hasImage || imageGenerating) && (
                    <span aria-hidden="true" className="mc-chat-action-divider" />
                  )}
                  <ChatActions offline={offline} onContinue={onContinue} onRegenerate={onRegenerate} />
                </>
              )}
            </div>
          </div>
        )}
      </div>
      {(note || m.usage?.provider?.effortOk === false) && (
        <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 px-1 text-xs text-textMuted">
          {note && <span className={m.status === 'error' ? 'text-red-300' : 'text-yellow-300'}>{tr(note)}</span>}
          {m.usage?.provider?.effortOk === false && (
            <span className="text-red-300">
              {m.usage.provider.thinkingEnabled === false ? tr("⚠ não foi possível confirmar o pensamento desligado no provedor") : tr("⚠ provedor recebeu esforço {0} (esperado {1})", [m.usage.provider.effortSent ?? tr("nenhum"), m.usage.provider.effortExpected])}
            </span>
          )}
        </div>
      )}
    </div>
  );
});

// Composer with its own state: typing re-renders only this component, not the history. The draft is saved
// with a delay (and on exit/when the app is hidden), since every write encrypts the whole private storage.
const Composer = forwardRef(function Composer({ chatId, busy, offline, onSend, onStorageError, maxChars = 6000, desktopMode = false }, ref) {
  useLanguage();
  const [value, setValue] = useState(() => api.getDraft(chatId));
  const [collapsed, setCollapsed] = useState(!desktopMode);
  const collapsedRef = useRef(!desktopMode);
  const shellRef = useRef(null);
  const contentRef = useRef(null);
  const openHeight = useRef(0);
  const expandedAtRef = useRef(0);
  const textRef = useRef(null);
  useEffect(() => {
    if (desktopMode && collapsedRef.current) {
      collapsedRef.current = false;
      setCollapsed(false);
    }
  }, [desktopMode]);
  // Focus MUST execute synchronously inside the tap gesture while the textarea is non-inert
  // and has real layout height, otherwise Android WebView drops user activation and skips the IME.
  const expand = () => {
    if (!collapsedRef.current) {
      textRef.current?.focus({ preventScroll: true });
      return;
    }
    openHeight.current = window.visualViewport?.height || window.innerHeight;
    expandedAtRef.current = Date.now();
    collapsedRef.current = false;
    if (contentRef.current) {
      contentRef.current.inert = false;
    }
    flushSync(() => setCollapsed(false));
    const t = textRef.current;
    if (t) {
      t.focus({ preventScroll: true });
      try {
        const len = t.value.length;
        t.setSelectionRange(len, len);
      } catch { /* ignore */ }
    }
  };
  const valueRef = useRef(value);
  const draftTimer = useRef(0);
  const autosize = useRef(typeof CSS === 'undefined' || !CSS.supports?.('field-sizing', 'content'));
  valueRef.current = value;

  const flushDraft = useCallback(() => {
    if (!draftTimer.current) return;
    clearTimeout(draftTimer.current);
    draftTimer.current = 0;
    api.setDraft(chatId, valueRef.current).catch(error => onStorageError(error.message));
  }, [chatId, onStorageError]);

  const collapse = useCallback(() => {
    if (desktopMode || collapsedRef.current) return;
    collapsedRef.current = true;
    setCollapsed(true);
    textRef.current?.blur();
    flushDraft();
  }, [desktopMode, flushDraft]);
  useLayer(!desktopMode && !collapsed, collapse);
  useEffect(() => {
    if (desktopMode || collapsed) return;
    // Touching the history (to scroll back while typing) must keep the keyboard open: it used to collapse
    // the composer and blur the field on the first touch of every scroll. Other taps outside still close it.
    const outside = event => {
      if (Date.now() - expandedAtRef.current < 180) return;
      if (shellRef.current?.contains(event.target) || keepsKeyboard(event.target)) return;
      collapse();
    };
    let keyboardSeen = false;
    const viewport = () => {
      const height = window.visualViewport?.height || window.innerHeight;
      if (height < openHeight.current - 120) keyboardSeen = true;
      else if (keyboardSeen && height >= openHeight.current - 60) collapse();
    };
    document.addEventListener('pointerdown', outside, true);
    window.addEventListener('resize', viewport);
    window.visualViewport?.addEventListener('resize', viewport);
    return () => {
      document.removeEventListener('pointerdown', outside, true);
      window.removeEventListener('resize', viewport);
      window.visualViewport?.removeEventListener('resize', viewport);
    };
  }, [desktopMode, collapsed, collapse]);

  useImperativeHandle(ref, () => ({
    // `sent`: the text the server just confirmed. If the box no longer holds it (the user kept typing while the
    // message was in flight), the new text is kept instead of being wiped together with the saved draft.
    clear(sent) {
      if (sent != null && !composerHoldsSent(valueRef.current, sent)) return;
      clearTimeout(draftTimer.current);
      draftTimer.current = 0;
      valueRef.current = '';
      setValue('');
      api.setDraft(chatId, '').catch(error => onStorageError(error.message));
    },
  }), [chatId, onStorageError]);

  useEffect(() => {
    const hide = () => { if (document.visibilityState === 'hidden') flushDraft(); };
    document.addEventListener('visibilitychange', hide);
    window.addEventListener('pagehide', flushDraft);
    return () => {
      document.removeEventListener('visibilitychange', hide);
      window.removeEventListener('pagehide', flushDraft);
      flushDraft();
    };
  }, [flushDraft]);

  // field-sizing: content (Chrome 123+) avoids measuring scrollHeight; without it, measure once per text change.
  useLayoutEffect(() => {
    const t = textRef.current;
    if (!t || !autosize.current) return;
    t.style.height = 'auto';
    t.style.height = `${Math.min(t.scrollHeight, 160)}px`;
  }, [value]);

  const change = (e) => {
    const v = e.target.value;
    valueRef.current = v;
    setValue(v);
    clearTimeout(draftTimer.current);
    draftTimer.current = setTimeout(flushDraft, 600);
  };

  const onKeyDown = (e) => {
    if (desktopMode && e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      if (value.trim() && !busy && !offline && value.length <= maxChars) onSend(value);
    }
  };

  const isCollapsed = !desktopMode && collapsed;
  return (
    <>
      <div
        className={desktopMode ? 'mc-desktop-composer-wrap' : 'pointer-events-none fixed inset-x-0 bottom-0 z-30 px-3'}
        style={desktopMode ? undefined : { paddingBottom: 'calc(var(--sab) + 8px)' }}
      >
        <div className="mc-col">
          <div ref={shellRef} className={`mc-composer-stage mx-auto ${isCollapsed ? 'mc-composer-collapsed' : 'mc-composer-open'}`}>
            {!desktopMode && (
              <button
                type="button"
                onClick={expand}
                className="mc-composer-capsule mc-glass-pill absolute pointer-events-auto rounded-[28px] shadow-xl"
                aria-label={tr('Expandir mensagem')}
                aria-expanded={!isCollapsed}
                tabIndex={isCollapsed ? 0 : -1}
                aria-hidden={!isCollapsed}
              >
                <Keyboard size={20} />
              </button>
            )}
            <div
              ref={contentRef}
              className="mc-composer-shell mc-composer-content mc-glass-pill rounded-[28px] shadow-xl"
              inert={isCollapsed ? true : undefined}
              aria-hidden={isCollapsed}
            >
            <textarea
              ref={textRef}
              rows={1}
              value={value}
              maxLength={maxChars}
              placeholder={desktopMode ? tr("Digite uma mensagem (Enter envia · Shift+Enter quebra linha)") : tr("Digite uma mensagem")}
              enterKeyHint={desktopMode ? 'send' : 'enter'}
              onChange={change}
              onKeyDown={onKeyDown}
              onBlur={flushDraft}
              spellCheck={true}

              autoCorrect="on"
              autoCapitalize="sentences"
              className="mc-composer-input min-w-0 max-h-[160px] flex-1 resize-none bg-transparent py-2 text-[15.5px] outline-none placeholder:text-textMuted"
            />
            {!desktopMode && (
              <button
                type="button"
                onClick={collapse}
                className="mb-0.5 inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-textMuted hover:bg-white/5 hover:text-white"
                aria-label={tr("Recolher teclado")}
              >
                <ChevronDown size={16} />
              </button>
            )}
            <button
              onClick={() => onSend(value)}
              disabled={!value.trim() || busy || offline || value.length > maxChars}
              className="mc-glass-accent relative before:absolute before:-inset-1 before:content-[''] inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-accentPurple text-white transition-[transform,opacity] active:scale-90 disabled:opacity-30 mb-0.5"
              aria-label={tr("Enviar")}
            >
              <SendHorizontal size={18} />
            </button>
            </div>
          </div>
          {!isCollapsed && value.length > (maxChars * 0.8) && (
            <p className="pointer-events-auto px-4 pt-1 text-right text-xs text-textMuted">
              {value.length.toLocaleString('pt-BR')}{tr(maxChars === 64000 ? " / 64.000 caracteres\n            " : " / 6.000 caracteres\n            ")}</p>
          )}
        </div>
      </div>
    </>
  );
});

export function UsageLine({ usage }) {
  useLanguage();
  // No token counts are shown in the app (user preference); only the effort/thinking confirmation.
  const p = usage.provider;
  return (
    <span>
      {p?.thinkingEnabled === false ? tr("pensamento desligado{0}", [p.thinkingOk ? ' ✓' : '']) : p?.effortOk ? tr("esforço {0} ✓", [p.effortSent]) : ''}
    </span>
  );
}

// The footer is a sibling of the long-press text: tapping the icons never opens the message menu.
function ChatActions({ offline, retry, onContinue, onRegenerate, onStop, stopping }) {
  useLanguage();
  const isolate = (e) => e.stopPropagation();
  const retryLabel = retry ? 'Tentar responder de novo' : 'Refazer a última resposta';
  return (
    <div className="mc-chat-actions" onTouchStart={isolate} onPointerDown={isolate} onClick={isolate} onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); }}>
      {onStop ? (
        <button type="button" onClick={onStop} disabled={stopping} className={`mc-chat-action ${stopping ? 'mc-stopping' : ''}`} aria-label={tr("Parar geração")} aria-busy={stopping || undefined} title={tr("Parar geração")}>
          <Square size={12} aria-hidden="true" />
        </button>
      ) : (
        <>
          {!retry && <button type="button" disabled={offline} onClick={onContinue} className="mc-chat-action" aria-label={tr("Continuar a cena")} title={tr("Continuar a cena")}>
            <FastForward size={15} aria-hidden="true" />
          </button>}
          <button type="button" disabled={offline} onClick={onRegenerate} className="mc-chat-action" aria-label={retryLabel} title={retryLabel}>
            <RotateCcw size={14} aria-hidden="true" />
          </button>
        </>
      )}
    </div>
  );
}

// "Thinking" dots: advanced by JavaScript (~3 Hz) instead of an infinite CSS animation, which asked for a frame on every
// vsync (60-120 per second) during the whole wait. Paused when the connection dropped, with the tab hidden or with
// "reduce motion": an idle screen produces no frames.
function ThinkingDots({ idle }) {
  useLanguage();
  const [lit, setLit] = useState(1);
  useEffect(() => {
    if (idle) { setLit(3); return undefined; }
    const calm = window.matchMedia?.('(prefers-reduced-motion: reduce)');
    let step = 0;
    const id = setInterval(() => {
      if (document.visibilityState !== 'visible') return;
      setLit(calm?.matches ? 3 : 1 + (++step % 3));
    }, 360);
    return () => clearInterval(id);
  }, [idle]);
  return (
    <span className="mc-thinking-dots">
      {[1, 2, 3].map((n) => <span key={n} className={n <= lit ? 'on' : undefined}>.</span>)}
    </span>
  );
}

function StreamCard({ onStop, idle, stopping: externalStopping = false }) {
  useLanguage();
  const [localStopping, setLocalStopping] = useState(false);
  const stopping = externalStopping || localStopping;
  const stop = async () => {
    if (stopping) return;
    setLocalStopping(true);
    try { navigator.vibrate?.(12); } catch { /* no vibration */ }
    try { await onStop(); }
    finally { setLocalStopping(false); }
  };
  return (
    <div className="mc-assistant">
      <div className="mc-generation">
          <div role="status" aria-live="polite" aria-label={stopping ? tr("Parando...") : tr("Pensando...")} className="mc-preparing text-sm text-textMuted">
            <span aria-hidden="true">{stopping ? tr("Parando") : tr("Pensando")}<ThinkingDots idle={idle || stopping} /></span>
          </div>
        <ChatActions onStop={stop} stopping={stopping} />
      </div>
    </div>
  );
}

function EditSheet({ msg, onCancel, onSave, maxChars = 6000 }) {
  useLanguage();
  const [v, setV] = useState(msg.content);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const isUser = msg.role === 'user';
  const limit = isUser ? maxChars : 10800;
  useLayer(true, onCancel);
  return (
    <div className="mc-editor fixed inset-0 z-50 flex flex-col bg-bgDark" style={{ paddingTop: 'calc(var(--sat) + 8px)', paddingBottom: 'calc(var(--sab) + 12px)' }}>
      <div className="mc-col flex items-center justify-between px-4 pb-3">
        <button onClick={onCancel} className="py-1 text-textMuted">{tr("Cancelar")}</button>
        <span className="font-semibold">{isUser ? tr("Editar sua mensagem") : tr("Editar resposta")}</span>
        <button onClick={async () => {
          setSaving(true); setError('');
          try { await onSave(v); } catch (e) { setError(e.message); }
          finally { setSaving(false); }
        }} disabled={saving || !v.trim() || v.length > limit} className="py-1 font-semibold text-accentPurpleLight disabled:opacity-30">
          {saving ? tr("Salvando…") : isUser ? tr("Reenviar") : tr("Salvar")}
        </button>
      </div>
      {isUser && <p className="mc-col mb-2 px-4 text-xs text-textMuted">{tr("Cria um novo ramo: o caminho atual continua guardado e você pode voltar a ele.")}</p>}
      {error && <p role="alert" className="mc-col px-4 pb-2 text-sm text-red-300">{tr(error)}</p>}
      <textarea
        autoFocus
        value={v}
        maxLength={limit}
        onChange={(e) => setV(e.target.value)}
        aria-label={tr("Texto da mensagem")}
        spellCheck={true}

        autoCorrect="on"
        autoCapitalize="sentences"
        className="mc-edit-text mx-auto min-h-0 flex-1 resize-none rounded-2xl bg-composer p-4 text-[16px] leading-relaxed outline-none"
      />
    </div>
  );
}

function VersionsSheet({ chatId, msg, onClose, onSelected }) {
  useLanguage();
  const [list, setList] = useState(null);
  const [err, setErr] = useState('');
  useEffect(() => {
    api.versions(chatId, msg.id).then((r) => setList(r.versions)).catch((e) => setErr(e.message));
  }, [chatId, msg.id]);
  async function pick(v) {
    try {
      onSelected(await api.selectVersion(chatId, msg.id, v.id));
    } catch (e) {
      setErr(e.message);
    }
  }
  const origin = { generate: 'Original', regenerate: 'Refeita', continue: 'Continuação', edit: 'Editada', legacy: 'Importada' };
  const title = list
    ? tr("Alternativas desta resposta ({0})", [list.length])
    : tr("Alternativas desta resposta");
  return (
    <Sheet onClose={onClose} title={title} full>
      {err && <p className="px-3 text-sm text-red-300">{tr(err)}</p>}
      {!list && !err && <p className="px-3 text-sm text-textMuted">{tr("Carregando…")}</p>}
      {list?.map((v, i) => (
        <button key={v.id} onClick={() => pick(v)} className={`mb-2 block w-full rounded-2xl bg-cardDark px-4 py-3 text-left active:bg-cardDarkHover ${v.selected ? 'ring-1 ring-accentPurpleLight/40' : ''}`}>
          <div className="mb-1 flex items-center gap-2 text-xs text-textMuted">
            <span>#{i + 1} · {tr(origin[v.origin] || v.origin)}{v.status !== 'complete' ? ` · ${v.status}` : ''}</span>
            {v.selected && <span className="flex items-center gap-1 text-emerald-300"><Check size={12} />{tr(" em uso")}</span>}
          </div>
          <p className="line-clamp-4 text-sm">{plainText(v.content)}</p>
        </button>
      ))}
    </Sheet>
  );
}

function DetailSheet({ msg, chat, onClose }) {
  useLanguage();
  const u = msg.usage;
  return (
    <Sheet onClose={onClose} title={tr("Detalhes da resposta")}>
      <div className="space-y-1.5 px-3 pb-2 text-sm">
        <Row k={tr("Rota")} v={msg.model || chat?.routeId} />
        <Row k={u?.length?.thinkingEnabled === false ? tr("Esforço guardado (quando ligado)") : tr("Esforço pedido")} v={msg.effort || '—'} />
        {u?.length?.thinkingEnabled != null && <Row k={tr("Pensamento pedido")} v={u.length.thinkingEnabled ? tr("Ligado") : tr("Desligado")} />}
        {u?.length && <Row k={tr("Tamanho enviado")} v={tr("{0} caracteres · {1}", [u.length.maxCharacters, u.length.mode === 'target' ? tr("alvo aproximado") : tr("máximo")])} />}
        {u?.style?.after && <Row k={tr("Tamanho recebido")} v={tr("{0} caracteres", [u.style.after.characters])} />}
        {u?.style?.after?.maxMonologueCharacters > 0 && <Row k={tr("Maior sequência de fala")} v={tr("{0} / {1} caracteres{2}", [u.style.after.longestMonologueCharacters, u.style.after.maxMonologueCharacters, u.style.after.monologueOk ? '' : tr(" · excedeu o ajuste")])} />}
        {u?.style?.attempted && <Row k={tr("Ajuste da resposta")} v={u.style.accepted ? tr("Reescrita aplicada") : tr("Original preservada; reescrita não aceita")} />}
        {u?.finish && <Row k={tr("Término")} v={u.finish} />}
        {u?.provider && !u.provider.notFound && (u.provider.thinkingEnabled === false ? <Row k={tr("Pensamento no provedor")} v={u.provider.thinkingOk ? tr("Desligado ✓") : tr("Desligamento não confirmado")} /> : <Row k={tr("Esforço no provedor")} v={`${u.provider.effortSent ?? tr("nenhum")} ${u.provider.effortOk ? tr("✓ confere com o preset") : tr("✗ esperado {0}", [u.provider.effortExpected])}`} />)}
        {u?.provider?.notFound && <Row k={tr("Esforço no provedor")} v={tr('não encontrado no registro do provedor')} />}
        <Row k={tr("Estado")} v={msg.status} />
        <p className="pt-2 text-xs text-textMuted">{tr("O raciocínio interno do modelo nunca é exibido nem guardado.")}</p>
        {msg.status && <p className="text-xs text-textMuted">{tr("Controle de esforço desta rota: ")}{confirm[msg.effort ? 'sent_unconfirmed' : 'not_applicable'] ? '' : ''}{tr("veja o ponto colorido no cabeçalho.")}</p>}
      </div>
    </Sheet>
  );
}

const Row = ({ k, v }) => (
  <div className="flex justify-between gap-4">
    <span className="text-textMuted">{k}</span>
    <span className="break-all text-right">{v}</span>
  </div>
);
