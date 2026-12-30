import React, { useEffect, useState } from 'react';
import {
  Monitor, Wifi, WifiOff, QrCode, Link2, Smartphone, KeyRound, Loader2, Shield, Trash2, CheckCircle2
} from 'lucide-react';
import { api, config, isNative } from '../api.js';
import { tr, useLanguage } from '../i18n.js';
import { testPcConnection } from '../server-connection.js';
import { synchronizePairedPc } from '../pc-pairing.js';
import {
  buildHostingViewModel,
  clearPcHostMeta,
  loadPcHostMeta,
  mergePcHealthMeta,
  savePcHostMeta,
} from '../hosting-pairing.js';
import { useConfirm } from './ConfirmProvider.jsx';
import PairedDevices from './PairedDevices.jsx';
import QrScannerModal from './QrScannerModal.jsx';
import QrPairingConfirmModal from './QrPairingConfirmModal.jsx';

export default function HostingPanel({ onResetServer, onChanged, onCloseParent }) {
  useLanguage();
  const confirm = useConfirm();
  const [kind, setKind] = useState(() => config.kind);
  const [activeServer, setActiveServer] = useState(() => config.server);
  const [pcMeta, setPcMeta] = useState(() => loadPcHostMeta());
  const [health, setHealth] = useState(null);
  const [code, setCode] = useState(null);
  const [quickCode, setQuickCode] = useState('');
  const [quickOpen, setQuickOpen] = useState(false);
  const [busyAction, setBusyAction] = useState('');
  const [msg, setMsg] = useState('');
  const [error, setError] = useState('');
  const [scannerOpen, setScannerOpen] = useState(false);
  const [pendingQr, setPendingQr] = useState(null);

  useEffect(() => {
    const syncState = () => {
      setKind(config.kind);
      setActiveServer(config.server);
      setPcMeta(loadPcHostMeta());
    };
    syncState();
    window.addEventListener('mc:connection-change', syncState);
    return () => window.removeEventListener('mc:connection-change', syncState);
  }, []);

  // Fetch live PC host identity (name / LAN IP / MAC) whenever a PC endpoint is configured or active.
  useEffect(() => {
    const targetUrl = config.kind === 'pc'
      ? config.server
      : (config.connection.local || config.connection.remote || '');
    if (!targetUrl && isNative()) return undefined;
    let alive = true;
    const ac = new AbortController();
    const probe = isNative()
      ? testPcConnection(targetUrl, { httpsOnly: !config.connection.local && !!config.connection.remote, signal: ac.signal })
      : api.health({ signal: ac.signal });
    probe.then((data) => {
      if (!alive || !data) return;
      setHealth(data);
      const serverUrl = data.server || targetUrl || (typeof window !== 'undefined' ? window.location.origin : '');
      const updated = mergePcHealthMeta(serverUrl, data);
      if (updated) setPcMeta(updated);
    }).catch(() => {});
    return () => { alive = false; ac.abort(); };
  }, [kind, activeServer]);

  const model = buildHostingViewModel({
    isNative: isNative(),
    kind,
    activeServer,
    connection: config.connection,
    pcMeta,
    health,
  });

  async function handleConnectPc() {
    if (busyAction) return;
    setBusyAction('pc');
    setError('');
    setMsg('');
    try {
      await synchronizePairedPc({
        connect: (signal) => api.switchToPc(signal, { resolveConflict: true }),
      });
      setKind(config.kind);
      setActiveServer(config.server);
      setMsg(tr('Conectado ao PC com sucesso.'));
      onChanged?.();
    } catch (e) {
      setError(e.message || tr('Não foi possível conectar ao PC.'));
    } finally {
      setBusyAction('');
    }
  }

  async function handleSwitchOffline() {
    if (busyAction) return;
    setBusyAction('local');
    setError('');
    setMsg('');
    try {
      await api.switchToLocal();
      setKind(config.kind);
      setActiveServer(config.server);
      onChanged?.();
    } catch (e) {
      setError(e.message);
    } finally {
      setBusyAction('');
    }
  }

  async function handleDisconnectPc() {
    if (busyAction || !model.pcHost) return;
    const ok = await confirm(tr('Remover o PC "{0}" desta lista? Seus dados locais no aparelho permanecem intactos.', [model.pcHost.name]));
    if (!ok) return;
    setBusyAction('disconnect');
    setError('');
    setMsg('');
    try {
      config.configureConnection({ local: '', remote: '' });
      await config.setToken(null);
      clearPcHostMeta();
      setPcMeta(null);
      setHealth(null);
      if (config.embeddedReady) {
        await api.switchToLocal().catch(() => {});
      }
      setKind(config.kind);
      setActiveServer(config.server);
      setMsg(tr('Conexão com o PC removida.'));
      onChanged?.();
    } catch (e) {
      setError(e.message);
    } finally {
      setBusyAction('');
    }
  }

  async function handleQuickPair(e) {
    e.preventDefault();
    const targetUrl = model.pcHost?.url;
    if (!targetUrl || quickCode.length !== 6 || busyAction) return;
    setBusyAction('quick-pair');
    setError('');
    setMsg('');
    try {
      const pc = isNative() ? targetUrl : '';
      const pairRes = await api.pair(quickCode, isNative() ? tr('Celular Android') : tr('Navegador'), pc);
      savePcHostMeta({
        server: targetUrl,
        name: pairRes?.hostName || model.pcHost.name,
        lanIp: pairRes?.lanIp || model.pcHost.lanIp,
        mac: pairRes?.macAddress || model.pcHost.mac,
      });
      if (isNative()) {
        await synchronizePairedPc({
          connect: (signal) => api.switchToPc(signal, { resolveConflict: true }),
        });
      }
      setQuickCode('');
      setQuickOpen(false);
      setPcMeta(loadPcHostMeta());
      setKind(config.kind);
      setActiveServer(config.server);
      setMsg(tr('Pareamento concluído e conectado ao PC.'));
      onChanged?.();
    } catch (err) {
      setError(err.message || tr('Código incorreto. Confira os 6 dígitos.'));
    } finally {
      setBusyAction('');
    }
  }

  async function handleGenerateCode() {
    if (busyAction) return;
    setBusyAction('gen');
    setError('');
    setMsg('');
    try {
      setCode(await api.startPairing());
      setMsg(tr('Código gerado (vale 15 min).'));
    } catch (e) {
      setError(e.message);
    } finally {
      setBusyAction('');
    }
  }

  return (
    <div className="space-y-3 text-sm">
      {/* Status Banner: clear PC vs built-in offline fallback indicator (NEVER deletable) */}
      {isNative() && (
        <div className={`flex items-center justify-between gap-2 rounded-2xl border px-3.5 py-2.5 text-xs ${
          kind === 'pc'
            ? 'border-emerald-400/25 bg-emerald-500/10 text-emerald-200'
            : 'border-white/10 bg-composer text-textMuted'
        }`}>
          <div className="flex min-w-0 items-center gap-2">
            {kind === 'pc'
              ? <Wifi size={15} className="shrink-0 text-emerald-400" />
              : <Shield size={15} className="shrink-0 text-accentPurpleLight" />}
            <span className="truncate font-medium">
              {kind === 'pc'
                ? tr('Conectado ao PC')
                : tr('Modo offline ativo (armazenamento local protegido)')}
            </span>
          </div>
          {config.embeddedReady && kind === 'pc' && (
            <button
              type="button"
              disabled={!!busyAction}
              onClick={handleSwitchOffline}
              className="shrink-0 rounded-full bg-white/10 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-white/15 disabled:opacity-40"
            >
              {busyAction === 'local' ? tr('Alternando…') : tr('Modo offline')}
            </button>
          )}
        </div>
      )}

      {/* Connected / Saved PC Hosts (built-in local Android host is NEVER listed here) */}
      <div className="space-y-2">
        <p className="text-xs font-semibold uppercase tracking-wide text-textMuted">
          {tr('PCs conectados')}
        </p>

        {model.hosts.length === 0 ? (
          <div className="rounded-2xl border border-white/10 bg-composer px-3.5 py-3 text-xs text-textMuted">
            {tr('Nenhum PC configurado ainda. Escaneie o QR Code exibido no servidor do PC para parear em um toque.')}
          </div>
        ) : (
          model.hosts.map((host) => (
            <div key={host.id} className="space-y-2.5 rounded-2xl border border-white/10 bg-composer p-3.5">
              <div className="flex items-start justify-between gap-2">
                <div className="flex min-w-0 items-center gap-2.5">
                  <span className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-xl ${
                    host.connected ? 'bg-emerald-500/20 text-emerald-300' : 'bg-accentPurple/20 text-accentPurpleLight'
                  }`}>
                    <Monitor size={18} />
                  </span>
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span className="truncate font-semibold text-white">{host.name}</span>
                      <span className={`inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-semibold ${
                        host.connected
                          ? 'bg-emerald-500/20 text-emerald-300'
                          : 'bg-white/10 text-textMuted'
                      }`}>
                        {host.connected ? <CheckCircle2 size={10} /> : <WifiOff size={10} />}
                        {host.connected ? tr('Conectado') : tr('Offline')}
                      </span>
                    </div>
                    <div className="mt-1 space-y-0.5 text-[11px] text-textMuted">
                      {host.lanIp && (
                        <p className="break-all">
                          <span>{tr('IP LAN:')} </span>
                          <span className="font-mono text-white/90">{host.lanIp}</span>
                        </p>
                      )}
                      {host.mac && (
                        <p className="break-all">
                          <span>{tr('MAC:')} </span>
                          <span className="font-mono text-white/90">{host.mac}</span>
                        </p>
                      )}
                      <p className="break-all">
                        <span>{tr('Endereço:')} </span>
                        <span className="font-mono text-white/75">{host.url}</span>
                      </p>
                      {host.remoteUrl && host.remoteUrl !== host.url && (
                        <p className="break-all">
                          <span>{tr('Internet:')} </span>
                          <span className="font-mono text-white/75">{host.remoteUrl}</span>
                        </p>
                      )}
                    </div>
                  </div>
                </div>

                {isNative() && host.removable && (
                  <button
                    type="button"
                    disabled={!!busyAction}
                    onClick={handleDisconnectPc}
                    aria-label={tr('Remover PC {0}', [host.name])}
                    title={tr('Remover PC')}
                    className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full text-red-300 hover:bg-red-500/15 disabled:opacity-40"
                  >
                    <Trash2 size={15} />
                  </button>
                )}
              </div>

              {isNative() && (
                <div className="flex flex-wrap gap-2 pt-0.5">
                  {!host.connected && (
                    <button
                      type="button"
                      disabled={!!busyAction}
                      onClick={handleConnectPc}
                      className="mc-bubble mc-glass-accent inline-flex items-center gap-1.5 rounded-full px-3.5 py-2 text-xs font-semibold text-white disabled:opacity-50"
                    >
                      {busyAction === 'pc' ? <Loader2 size={13} className="animate-spin" /> : <Wifi size={13} />}
                      {busyAction === 'pc' ? tr('Conectando ao PC…') : tr('Conectar ao PC')}
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={!!busyAction}
                    onClick={() => setQuickOpen((v) => !v)}
                    className="inline-flex items-center gap-1.5 rounded-full bg-white/10 px-3 py-2 text-xs font-medium text-white hover:bg-white/15 disabled:opacity-40"
                  >
                    <KeyRound size={13} />
                    {tr('Parear com código')}
                  </button>
                </div>
              )}

              {isNative() && quickOpen && (
                <form onSubmit={handleQuickPair} className="flex gap-2 border-t border-white/10 pt-2.5">
                  <input
                    type="text"
                    inputMode="numeric"
                    value={quickCode}
                    disabled={!!busyAction}
                    onChange={(e) => setQuickCode(e.target.value.replace(/\D/g, '').slice(0, 6))}
                    placeholder="000000"
                    aria-label={tr('Código de pareamento (6 dígitos)')}
                    className="min-w-0 flex-1 rounded-xl bg-black/25 px-3 py-2 text-center font-mono text-sm tracking-[0.3em] text-white outline-none"
                  />
                  <button
                    type="submit"
                    disabled={!!busyAction || quickCode.length !== 6}
                    className="shrink-0 rounded-xl bg-accentPurple px-3.5 py-2 text-xs font-semibold text-white disabled:opacity-40"
                  >
                    {busyAction === 'quick-pair' ? <Loader2 size={14} className="animate-spin" /> : tr('Parear')}
                  </button>
                </form>
              )}
            </div>
          ))
        )}
      </div>

      {/* Primary Pairing Actions */}
      <div className="flex flex-wrap gap-2 pt-0.5">
        {isNative() ? (
          <>
            <button
              type="button"
              disabled={!!busyAction}
              onClick={() => setScannerOpen(true)}
              className="mc-bubble mc-glass-accent flex items-center gap-2 rounded-full px-4 py-2.5 text-sm font-semibold text-white disabled:opacity-50"
            >
              <QrCode size={16} />
              {tr('Escanear QR Code')}
            </button>
            <button
              type="button"
              disabled={!!busyAction}
              onClick={() => {
                onCloseParent?.();
                onResetServer?.();
              }}
              className="flex items-center gap-2 rounded-full bg-composer px-4 py-2.5 text-sm font-medium text-white disabled:opacity-50"
            >
              <Link2 size={16} />
              {tr('Configurar manualmente')}
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              disabled={!!busyAction}
              onClick={handleGenerateCode}
              className="flex items-center gap-2 rounded-full bg-composer px-4 py-2.5 text-sm"
            >
              <KeyRound size={16} />
              {tr('Gerar código de pareamento')}
            </button>
            <button
              type="button"
              disabled={!!busyAction}
              onClick={() => setScannerOpen(true)}
              className="flex items-center gap-2 rounded-full bg-composer px-4 py-2.5 text-sm"
            >
              <QrCode size={16} />
              {tr('Escanear QR Code')}
            </button>
          </>
        )}
      </div>

      {code && (
        <p className="rounded-xl bg-composer p-3 text-center font-mono text-[28px] tracking-[0.3em]">
          {code.code}
        </p>
      )}

      {msg && <p role="status" className="rounded-xl bg-emerald-500/10 px-3 py-2 text-xs text-emerald-300">{msg}</p>}
      {error && <p role="alert" className="rounded-xl bg-red-500/15 px-3 py-2 text-xs text-red-200">{tr(error)}</p>}

      {/* Paired client devices on PC (strictly hides built-in Android local host) */}
      <PairedDevices />

      <QrScannerModal
        isOpen={scannerOpen}
        onClose={() => setScannerOpen(false)}
        allowLoopbackOrigin={!isNative()}
        onScanned={(parsed) => {
          setScannerOpen(false);
          setPendingQr(parsed);
        }}
      />

      <QrPairingConfirmModal
        payload={pendingQr}
        onCancel={() => setPendingQr(null)}
        onDone={() => {
          setPendingQr(null);
          setPcMeta(loadPcHostMeta());
          setKind(config.kind);
          setActiveServer(config.server);
          setMsg(tr('Pareamento concluído e conectado ao PC.'));
          onChanged?.();
        }}
      />
    </div>
  );
}
