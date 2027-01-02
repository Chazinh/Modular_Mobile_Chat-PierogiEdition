import { tr, useLanguage } from './i18n.js';
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { api, config, ApiError, isNative } from './api.js';
import { connectionSnapshot, confirmPcAlive, invalidateConnection, notifyPcActivity, startConnection } from './server-connection.js';
import { createLatestRequest } from './connection-lifetime.js';
import { localHost } from './local-host.js';
import { useLayer, installNativeBack, closeTopLayer } from './nav.js';
import ChatList from './components/ChatList.jsx';
import ChatView from './components/ChatView.jsx';
import GlobalSettings from './components/GlobalSettings.jsx';
import ServerSetup from './components/ServerSetup.jsx';
import { useResume, useNativeLifecycle } from './lifecycle.js';
import { privacyNeedsPairing } from './private-storage.js';
import { useEvent, useIsDesktop } from './ui.jsx';
import { faviconHref, useAppIcon } from './app-icon.js';
import { MessageSquarePlus } from 'lucide-react';
import { transitionTo } from './press-feedback.js';
import AutoHostStatus from './components/AutoHostStatus.jsx';
import ConnectionLossModal from './components/ConnectionLossModal.jsx';
import QrPairingConfirmModal from './components/QrPairingConfirmModal.jsx';
import { shouldShowServerSetup } from './mobile-settings.js';
import { extractPairingFromLocation, stripPairingParamsFromUrl } from './hosting-pairing.js';
import {
  DESKTOP_SIDEBAR_DEFAULT,
  DESKTOP_SIDEBAR_MAX,
  DESKTOP_SIDEBAR_MIN,
  chatZoomKeyAction,
  clampChatZoom,
  clampSidebarWidth,
  stepChatZoom,
} from './ui-helpers.js';

// Keeps the reference of items that did not change between two lists from the server (rows are memoized).
function shareItems(prev, next) {
  if (!prev.length) return next;
  const old = new Map(prev.map((c) => [c.id, c]));
  const merged = next.map((c) => {
    const p = old.get(c.id);
    return p && JSON.stringify(p) === JSON.stringify(c) ? p : c;
  });
  return merged.length === prev.length && merged.every((c, i) => c === prev[i]) ? prev : merged;
}

export function useFontSize() {
  const [size, setSize] = useState(() => {
    const v = Number(localStorage.getItem('mc.font'));
    return v >= 14 && v <= 22 ? v : 16;
  });
  useEffect(() => {
    document.documentElement.style.setProperty('--mc-font', `${size}px`);
    try {
      localStorage.setItem('mc.font', String(size));
    } catch {
      /* no storage */
    }
  }, [size]);
  return [size, setSize];
}

export default function App() {
  useLanguage();
  useNativeLifecycle();
  const [chats, setChats] = useState([]);
  const [archivedView, setArchivedView] = useState(false);
  const [switchingArchived, setSwitchingArchived] = useState(false);
  const switchingRef = useRef(false);
  const [query, setQuery] = useState('');
  const [offline, setOffline] = useState(false);
  const [error, setError] = useState('');
  const [connectionError, setConnectionError] = useState('');
  // Home status dot: 'checking' until the first answer, then 'online'/'offline'; a manual check returns to 'checking'.
  const [status, setStatus] = useState('checking');
  const [openId, setOpenId] = useState(null);
  const [chatTransitioning, setChatTransitioning] = useState(false);
  const [openSettings, setOpenSettings] = useState(false);
  const [createdChat, setCreatedChat] = useState(null);
  const creatingRef = useRef(false);
  const [globalOpen, setGlobalOpen] = useState(false);
  const [needsServer, setNeedsServer] = useState(config.needsServer);
  const [unpaired, setUnpaired] = useState(() => !config.embeddedReady && privacyNeedsPairing());
  const [manualServerSetup, setManualServerSetup] = useState(false);
  const [kind, setKind] = useState(() => config.kind);
  const [connectionLossOpen, setConnectionLossOpen] = useState(false);
  const [pendingQrPairing, setPendingQrPairing] = useState(() => {
    if (typeof window === 'undefined') return null;
    return extractPairingFromLocation(window.location.href, { native: isNative() });
  });
  const [hostStartup, setHostStartup] = useState(() => localHost.startupState());
  const [retryingHost, setRetryingHost] = useState(false);
  const retryHostController = useRef(null);
  const wasOnPcRef = useRef(config.kind === 'pc');
  const [fontSize, setFontSize] = useFontSize();
  const activeAppIcon = useAppIcon();
  const isDesktop = useIsDesktop(960);
  const [sidebarWidth, setSidebarWidth] = useState(() => {
    try {
      return clampSidebarWidth(localStorage.getItem('mc.desktopSidebarWidth'), typeof window !== 'undefined' ? window.innerWidth : 1280);
    } catch {
      return DESKTOP_SIDEBAR_DEFAULT;
    }
  });
  const [resizingSidebar, setResizingSidebar] = useState(false);
  const [chatZoom, setChatZoom] = useState(() => {
    try {
      return clampChatZoom(localStorage.getItem('mc.desktopChatZoom'));
    } catch {
      return 1;
    }
  });
  const desktopShellRef = useRef(null);
  const desktopMainRef = useRef(null);
  const activeDesktopPaneRef = useRef(null); // 'sidebar' | 'chat' | null
  const sidebarWidthRef = useRef(sidebarWidth);
  sidebarWidthRef.current = sidebarWidth;
  const refreshTimer = useRef(null);
  const softRetriedRef = useRef(false);
  const listViewRef = useRef(null);
  listViewRef.current = { archivedView, query };
  const listRequests = useRef(null);
  const hasListed = useRef(false);
  if (!listRequests.current) listRequests.current = createLatestRequest(connectionSnapshot);
  const visibleOrigin = useRef(`${config.kind}:${config.server}`);

  useEffect(() => {
    if (config.kind === 'pc') wasOnPcRef.current = true;
  }, [kind]);

  useEffect(() => {
    if (!isDesktop) return undefined;
    const onResize = () => {
      setSidebarWidth((prev) => clampSidebarWidth(prev, window.innerWidth));
    };
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, [isDesktop]);

  useEffect(() => {
    try { localStorage.setItem('mc.desktopSidebarWidth', String(sidebarWidth)); } catch { /* no storage */ }
  }, [sidebarWidth]);

  useEffect(() => {
    try { localStorage.setItem('mc.desktopChatZoom', String(chatZoom)); } catch { /* no storage */ }
  }, [chatZoom]);

  const startSidebarResize = useCallback((e) => {
    if (!isDesktop || e.button !== 0) return;
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = sidebarWidthRef.current;
    let latest = startWidth;
    setResizingSidebar(true);
    const prevCursor = document.body.style.cursor;
    const prevSelect = document.body.style.userSelect;
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';
    const onMove = (ev) => {
      latest = clampSidebarWidth(startWidth + (ev.clientX - startX), window.innerWidth);
      if (desktopShellRef.current) {
        desktopShellRef.current.style.setProperty('--mc-sidebar-w', `${latest}px`);
      }
    };
    const finish = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', finish);
      window.removeEventListener('pointercancel', finish);
      document.body.style.cursor = prevCursor;
      document.body.style.userSelect = prevSelect;
      setResizingSidebar(false);
      setSidebarWidth(latest);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', finish);
    window.addEventListener('pointercancel', finish);
  }, [isDesktop]);

  // Desktop-only chat-area zoom (Ctrl/Cmd + / - / 0 and Ctrl/Cmd + wheel when chat pane is selected).
  useEffect(() => {
    if (!isDesktop || !openId) return undefined;
    const isChatPaneActive = () => {
      if (activeDesktopPaneRef.current === 'chat') return true;
      const main = desktopMainRef.current;
      return !!(main && document.activeElement && main.contains(document.activeElement));
    };
    const onKeyDown = (e) => {
      const action = chatZoomKeyAction(e);
      if (action === null || !isChatPaneActive()) return;
      e.preventDefault();
      e.stopPropagation();
      setChatZoom((z) => stepChatZoom(z, action));
    };
    const main = desktopMainRef.current;
    const onWheel = (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      activeDesktopPaneRef.current = 'chat';
      e.preventDefault();
      setChatZoom((z) => stepChatZoom(z, e.deltaY < 0 ? 1 : -1));
    };
    window.addEventListener('keydown', onKeyDown, true);
    main?.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      main?.removeEventListener('wheel', onWheel);
    };
  }, [isDesktop, openId]);

  useLayer(!!openId, () => { setChatTransitioning(false); setOpenId(null); });
  useLayer(globalOpen, () => setGlobalOpen(false));
  useLayer(manualServerSetup, () => {
    setManualServerSetup(false);
    setNeedsServer(config.needsServer);
    setUnpaired(!config.embeddedReady && privacyNeedsPairing());
  });
  useEffect(() => installNativeBack(), []);
  useEffect(() => startConnection(), []);

  // Remove one-time pairing params from the address bar once captured, and handle Capacitor deep links.
  useEffect(() => {
    if (typeof window !== 'undefined' && pendingQrPairing) {
      const cleaned = stripPairingParamsFromUrl(window.location.href);
      if (cleaned !== window.location.href) {
        try { window.history.replaceState({}, '', cleaned); } catch { /* ignore history restrictions */ }
      }
    }
  }, [pendingQrPairing]);

  useEffect(() => {
    if (!isNative()) return undefined;
    let alive = true, listener;
    import('@capacitor/app').then(async ({ App: CapApp }) => {
      listener = await CapApp.addListener('appUrlOpen', ({ url }) => {
        if (!alive || !url) return;
        const parsed = extractPairingFromLocation(url, { native: true });
        if (parsed) setPendingQrPairing(parsed);
      });
      if (!alive) listener.remove();
    }).catch(() => {});
    return () => { alive = false; listener?.remove(); };
  }, []);

  const refresh = useCallback(() => listRequests.current.run(JSON.stringify([archivedView, query]), async (signal, current) => {
    const isCurrent = () => current() && listViewRef.current.archivedView === archivedView && listViewRef.current.query === query;
    try {
      const list = await api.listChats(archivedView, query, { signal, isCurrent });
      if (!isCurrent()) return;
      hasListed.current = true;
      softRetriedRef.current = false;
      setChats((prev) => shareItems(prev, list));
      setOffline(false);
      setStatus('online');
      setError(''); setConnectionError('');
      if (config.kind === 'pc') setConnectionLossOpen(false);
    } catch (e) {
      if (!isCurrent() || signal.aborted || e.code === 'STALE_CONNECTION') return;
      if (config.kind === 'pc' && hasListed.current && !e.status && !softRetriedRef.current) {
        softRetriedRef.current = true;
        clearTimeout(refreshTimer.current);
        if (document.visibilityState !== 'hidden') {
          refreshTimer.current = setTimeout(refresh, 2500);
        }
        return;
      }
      softRetriedRef.current = false;
      setOffline(true);
      setStatus('offline');
      if (e.status !== 401) setError(e.message);
      if (!archivedView && !query) setChats((prev) => (prev.length ? prev : []));
    } finally {
      if (isCurrent()) { switchingRef.current = false; setSwitchingArchived(false); }
    }
  }), [archivedView, query]);

  const refreshAfterMutation = useCallback((detail) => {
    if (
      detail?.action === 'restore'
      && detail?.item?.type === 'conversation'
      && detail?.result?.archived === false
      && listViewRef.current.archivedView
    ) {
      listRequests.current.cancel();
      setArchivedView(false);
      return Promise.resolve();
    }
    listRequests.current.cancel();
    return refresh();
  }, [refresh]);

  const handleSwitchToLocal = useCallback(async signal => {
    const target = await api.switchToLocal(signal);
    signal?.throwIfAborted();
    wasOnPcRef.current = false;
    setError('');
    setConnectionError('');
    return target;
  }, []);

  const handleReconnected = useCallback(signal => api.switchToPc(signal), []);

  async function retryLocalHost() {
    if (retryHostController.current) return;
    const ac = retryHostController.current = new AbortController();
    setRetryingHost(true); setStatus('checking'); setError(''); setConnectionError('');
    try { await handleSwitchToLocal(ac.signal); }
    catch (failure) {
      if (!ac.signal.aborted) { setError(failure.message); setOffline(true); setStatus('offline'); }
    } finally {
      if (retryHostController.current === ac) { retryHostController.current = null; setRetryingHost(false); }
    }
  }

  useEffect(() => {
    const onLoss = () => {
      if (isNative() && wasOnPcRef.current && config.embeddedReady) {
        setConnectionLossOpen(true);
      }
    };
    window.addEventListener('mc:pc-connection-lost', onLoss);
    return () => window.removeEventListener('mc:pc-connection-lost', onLoss);
  }, []);

  // first paint from the local cache; then the server
  useEffect(() => {
    // The legacy cache has no host identity; never label a PC list as Android history.
    if (isNative()) return undefined;
    let alive = true;
    const destination = connectionSnapshot();
    api.cachedChats().then((c) => alive && !hasListed.current && destination === connectionSnapshot()
      && !listViewRef.current.archivedView && !listViewRef.current.query && c?.length
      && setChats((prev) => (prev.length ? prev : c))).catch(() => {});
    return () => { alive = false; };
  }, []);

  useEffect(() => {
    if (needsServer && !isNative()) return undefined;
    refresh();
  }, [refresh, needsServer]);
  const resumeList = useCallback(() => { if (!needsServer) refresh(); }, [needsServer, refresh]);
  useResume(resumeList);

  useEffect(() => {
    const hidden = () => {
      if (document.visibilityState !== 'hidden') return;
      listRequests.current.cancel();
      retryHostController.current?.abort(); retryHostController.current = null;
      setRetryingHost(false);
      softRetriedRef.current = false;
      clearTimeout(refreshTimer.current);
    };
    document.addEventListener('visibilitychange', hidden);
    return () => {
      document.removeEventListener('visibilitychange', hidden);
      listRequests.current.cancel(); retryHostController.current?.abort(); retryHostController.current = null;
      clearTimeout(refreshTimer.current);
    };
  }, []);

  useEffect(() => localHost.subscribe(state => {
    setHostStartup(state);
    setNeedsServer(config.needsServer); setKind(config.kind);
    if (state.phase === 'ready') {
      setUnpaired(false);
      if (document.visibilityState !== 'hidden') refresh();
    }
  }), [refresh]);

  useEffect(() => {
    const on = e => {
      if (e.detail?.kind === 'local') { setConnectionError('O host Android recusou sua credencial. Reabra o app para recuperar o acesso protegido.'); return; }
      if (config.embeddedReady) {
        invalidateConnection();
        setConnectionError('O pareamento com o PC foi revogado. O host Android continua disponível.');
        refresh();
      } else setUnpaired(true);
    };
    const health = e => {
      if (e.detail.message) setConnectionError(e.detail.message);
      else if (e.detail.code === 'SYNCED') setConnectionError('');
      if (e.detail.selectionFailed) { setOffline(true); setStatus('offline'); setError(e.detail.message); }
    };
    window.addEventListener('mc:unpaired', on);
    window.addEventListener('mc:connection-health', health);
    return () => {
      window.removeEventListener('mc:unpaired', on);
      window.removeEventListener('mc:connection-health', health);
    };
  }, [refresh]);

  // TOP-LEVEL CONNECTION LISTENER: always listen to mc:connection-change regardless of needsServer/unpaired
  useEffect(() => {
    const connectionChanged = () => {
      const origin = `${config.kind}:${config.server}`;
      const changedHost = visibleOrigin.current !== origin;
      visibleOrigin.current = origin;
      listRequests.current.cancel();
      if (changedHost) setCreatedChat(null);
      if (config.kind === 'pc') {
        wasOnPcRef.current = true;
        setConnectionLossOpen(false);
      }
      setKind(config.kind);
      setNeedsServer(config.needsServer);
      if (config.embeddedReady) setUnpaired(false);
      setConnectionError('');
      setStatus('checking');
      if (document.visibilityState !== 'hidden') refresh();
      window.dispatchEvent(new CustomEvent('mc:event', { detail: { type: 'connection', changedHost } }));
    };
    window.addEventListener('mc:connection-change', connectionChanged);
    return () => window.removeEventListener('mc:connection-change', connectionChanged);
  }, [refresh]);

  // server events: sync the list and notify the open chat
  useEffect(() => {
    if (needsServer || unpaired || (isNative() && !config.embeddedReady && kind !== 'pc')) return undefined;
    const BG_SSE_GRACE_MS = 90000;
    let ac, bgAbortTimer = null, hiddenAt = 0, lastSubAt = 0;
    const clearBgAbort = () => {
      if (bgAbortTimer) { clearTimeout(bgAbortTimer); bgAbortTimer = null; }
    };
    const subscribe = ({ force = false } = {}) => {
      if (document.visibilityState === 'hidden') {
        // On Android native, keep /api/events open briefly for quick app switches (up to 90s),
        // then close the stream so the Wi-Fi radio can sleep when backgrounded longer.
        if (!isNative()) { ac?.abort(); ac = null; }
        else if (ac && !ac.signal.aborted && !bgAbortTimer) {
          bgAbortTimer = setTimeout(() => {
            bgAbortTimer = null;
            if (document.visibilityState === 'hidden') { ac?.abort(); ac = null; }
          }, BG_SSE_GRACE_MS);
        }
        return;
      }
      clearBgAbort();
      const now = Date.now();
      if (!force && ac && !ac.signal.aborted && (now - lastSubAt < 1000 || (hiddenAt > 0 && now - hiddenAt < 45000))) {
        hiddenAt = 0;
        return;
      }
      hiddenAt = 0;
      lastSubAt = now;
      ac?.abort();
      ac = new AbortController();
      api.subscribeEvents((ev) => {
        if (config.kind === 'pc') {
          confirmPcAlive();
          setOffline(false);
          setStatus((prev) => (prev === 'offline' ? 'online' : prev));
        }
        if (ev.type === 'hello') return;
        notifyPcActivity();
        window.dispatchEvent(new CustomEvent('mc:event', { detail: ev }));
        clearTimeout(refreshTimer.current);
        refreshTimer.current = setTimeout(refresh, 400);
      }, ac.signal);
    };
    const visible = () => {
      if (document.visibilityState === 'hidden') {
        hiddenAt = Date.now();
        clearTimeout(refreshTimer.current);
        subscribe();
        return;
      }
      subscribe();
    };
    const resume = () => subscribe();
    const forceSubscribe = () => subscribe({ force: true });
    subscribe({ force: true });
    document.addEventListener('visibilitychange', visible);
    window.addEventListener('mc:resume', resume);
    window.addEventListener('online', forceSubscribe);
    window.addEventListener('mc:connection-change', forceSubscribe);
    return () => {
      clearBgAbort();
      ac?.abort();
      clearTimeout(refreshTimer.current);
      document.removeEventListener('visibilitychange', visible);
      window.removeEventListener('mc:resume', resume);
      window.removeEventListener('online', forceSubscribe);
      window.removeEventListener('mc:connection-change', forceSubscribe);
    };
  }, [needsServer, unpaired, refresh, kind]);

  // Pull to refresh: discard the cached endpoint choice, verify the connection again and reload the list.
  const checkNow = useEvent(async () => {
    invalidateConnection();
    setStatus('checking'); setError(''); setConnectionError('');
    await Promise.all([refresh(), new Promise((r) => setTimeout(r, 450))]);
  });

  const openChat = useEvent((id, origin) => {
    if (isDesktop) {
      setChatTransitioning(false);
      setOpenSettings(false);
      setOpenId(id);
      return;
    }
    transitionTo(
      () => {
        setChatTransitioning(true);
        setOpenSettings(false);
        setOpenId(id);
      },
      '.mc-chat',
      origin,
      () => setChatTransitioning(false),
    );
  });
  const toggleArchived = useEvent((event) => {
    if (switchingRef.current) return;
    const origin = event?.currentTarget;
    const next = !archivedView;
    switchingRef.current = true;
    setSwitchingArchived(true);
    listRequests.current.cancel();
    transitionTo(() => {
      setArchivedView(next); setChats([]); setStatus('checking'); setError('');
    }, '.mc-list', origin);
  });
  const openGlobal = useEvent((event) => transitionTo(() => setGlobalOpen(true), '.mc-screen', event?.currentTarget));

  // Opens a conversation the server just created (new chat or duplicate) with its own id.
  const openCreated = useEvent((chat) => {
    setCreatedChat(chat);
    setOpenSettings(false);
    setOpenId(chat.id);
    refresh();
  });

  async function create() {
    if (creatingRef.current) return;
    creatingRef.current = true;
    try {
      const chat = await api.createChat({});
      setCreatedChat(chat);
      setOpenSettings(true);
      setOpenId(chat.id);
      refresh();
    } catch (e) {
      setError(tr("Não foi possível criar o chat: {0}", [e.message]));
    } finally {
      creatingRef.current = false;
    }
  }

  const handleQrPairingDone = useCallback(() => {
    setPendingQrPairing(null);
    if (manualServerSetup) closeTopLayer();
    setNeedsServer(false);
    setUnpaired(false);
    setConnectionError('');
    refresh();
  }, [manualServerSetup, refresh]);

  if (shouldShowServerSetup({ manual: manualServerSetup, needsServer, unpaired, embeddedReady: config.embeddedReady })
      && (!isNative() || manualServerSetup || config.kind === 'pc')) {
    return (
      <>
        <ServerSetup
          needsServer={needsServer}
          onCancel={manualServerSetup ? closeTopLayer : undefined}
          onDone={() => {
            if (manualServerSetup) closeTopLayer();
            setNeedsServer(false);
            setUnpaired(false);
            setConnectionError('');
            refresh();
          }}
        />
        <QrPairingConfirmModal
          payload={pendingQrPairing}
          onCancel={() => setPendingQrPairing(null)}
          onDone={handleQrPairingDone}
        />
      </>
    );
  }

  const hostStatus = isNative() && config.embeddedReady && kind !== 'pc' && config.kind !== 'pc' ? <AutoHostStatus /> : null;
  const listProps = {
    chats,
    offline,
    status,
    onRefresh: checkNow,
    error: error || (status === 'online' ? '' : connectionError),
    archivedView,
    switchingArchived,
    query,
    onQuery: setQuery,
    onToggleArchived: toggleArchived,
    onOpen: openChat,
    onCreate: create,
    onChanged: refreshAfterMutation,
    onDeletedChat: (id) => {
      if (openId === id) setOpenId(null);
      refreshAfterMutation();
    },
    fontSize,
    onFontSize: setFontSize,
    onResetServer: () => setManualServerSetup(true),
  };

  return (
    <>
      {isDesktop ? (
        <div
          ref={desktopShellRef}
          className={`mc-desktop-shell ${resizingSidebar ? 'mc-desktop-resizing' : ''}`}
          style={{ '--mc-sidebar-w': `${sidebarWidth}px` }}
        >
          <aside
            className="mc-desktop-sidebar flex flex-col"
            onPointerDownCapture={() => { activeDesktopPaneRef.current = 'sidebar'; }}
            onFocusCapture={() => { activeDesktopPaneRef.current = 'sidebar'; }}
          >
            <ChatList {...listProps} hostStatus={!openId && !globalOpen ? hostStatus : null} desktopSidebar activeChatId={openId} />
          </aside>
          <div
            role="separator"
            tabIndex={0}
            aria-orientation="vertical"
            aria-label={tr("Redimensionar barra lateral")}
            aria-valuemin={DESKTOP_SIDEBAR_MIN}
            aria-valuemax={DESKTOP_SIDEBAR_MAX}
            aria-valuenow={sidebarWidth}
            title={tr("Arraste para redimensionar · clique duplo para restaurar")}
            onPointerDown={startSidebarResize}
            onDoubleClick={() => setSidebarWidth(DESKTOP_SIDEBAR_DEFAULT)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowLeft') {
                e.preventDefault();
                setSidebarWidth((w) => clampSidebarWidth(w - 16, window.innerWidth));
              } else if (e.key === 'ArrowRight') {
                e.preventDefault();
                setSidebarWidth((w) => clampSidebarWidth(w + 16, window.innerWidth));
              } else if (e.key === 'Home') {
                e.preventDefault();
                setSidebarWidth(DESKTOP_SIDEBAR_DEFAULT);
              }
            }}
            className="mc-desktop-resizer"
          />
          <main
            ref={desktopMainRef}
            className="mc-desktop-main"
            onPointerDownCapture={() => { activeDesktopPaneRef.current = 'chat'; }}
            onFocusCapture={() => { activeDesktopPaneRef.current = 'chat'; }}
          >
            {openId ? (
              <ChatView
                desktopMode
                chatZoom={chatZoom}
                onResetChatZoom={() => setChatZoom(1)}
                hostStatus={!globalOpen ? hostStatus : null}
                key={openId}
                chatId={openId}
                initialChat={createdChat?.id === openId ? createdChat : null}
                openSettingsInitially={openSettings}
                status={status}
                onBack={() => setOpenId(null)}
                onChanged={refresh}
                onCreate={create}
                onOpenChat={openCreated}
                onDeleted={() => {
                  setOpenId(null);
                  refresh();
                }}
              />
            ) : (
              <div className="flex flex-1 flex-col items-center justify-center px-8 text-center">
                <img src={faviconHref(activeAppIcon)} alt="" className="mb-4 h-16 w-16 rounded-2xl opacity-90 shadow-xl" />
                <h2 className="text-lg font-semibold text-white">{tr("ModularChat")}</h2>
                <p className="mt-1 max-w-xs text-sm text-textMuted">
                  {tr("Selecione uma conversa na barra lateral ou inicie um novo chat.")}
                </p>
                <button
                  type="button"
                  onClick={create}
                  className="mc-bubble mc-glass-accent mt-5 inline-flex items-center gap-2 rounded-full px-5 py-2.5 text-sm font-semibold text-white"
                >
                  <MessageSquarePlus size={18} />
                  {tr("Novo Chat")}
                </button>
              </div>
            )}
          </main>
        </div>
      ) : (
        <>
          <div className={openId && !chatTransitioning ? 'hidden' : 'flex h-full flex-col'}>
            {isNative() && kind !== 'pc' && (status === 'offline' || hostStartup.phase === 'error') && (
              <div role="alert" className="px-4 py-3 text-sm text-amber-200">
                <p>{error || hostStartup.message || tr('O host Android não está disponível. Os dados foram preservados.')}</p>
                <button type="button" disabled={retryingHost} onClick={retryLocalHost} className="mt-2 rounded-xl bg-white/10 px-4 py-2 disabled:opacity-40">
                  {retryingHost ? tr('Iniciando Auto-Hospedagem…') : tr('Tentar Auto-Hospedagem novamente')}
                </button>
              </div>
            )}
            <ChatList {...listProps} hostStatus={!openId && !globalOpen ? hostStatus : null} />
          </div>
          {openId && (
            <ChatView
              hostStatus={!globalOpen ? hostStatus : null}
              key={openId}
              chatId={openId}
              initialChat={createdChat?.id === openId ? createdChat : null}
              openSettingsInitially={openSettings}
              status={status}
              onBack={closeTopLayer}
              onChanged={refresh}
              onCreate={create}
              onOpenChat={openCreated}
              onDeleted={() => {
                setOpenId(null);
                refresh();
              }}
            />
          )}
        </>
      )}
      {globalOpen && (
        <GlobalSettings
          fontSize={fontSize}
          onFontSize={setFontSize}
          onClose={closeTopLayer}
          onChanged={refreshAfterMutation}
          onResetServer={() => {
            setGlobalOpen(false);
            setManualServerSetup(true);
          }}
        />
      )}
      <ConnectionLossModal
        isOpen={connectionLossOpen}
        onClose={() => setConnectionLossOpen(false)}
        onSwitchToLocal={handleSwitchToLocal}
        onReconnected={handleReconnected}
      />
      <QrPairingConfirmModal
        payload={pendingQrPairing}
        onCancel={() => setPendingQrPairing(null)}
        onDone={handleQrPairingDone}
      />
    </>
  );
}

export { ApiError };
