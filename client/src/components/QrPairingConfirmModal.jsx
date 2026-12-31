import React, { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Monitor, CheckCircle2, Loader2, ShieldCheck, Wifi, X } from 'lucide-react';
import { api, config, isNative } from '../api.js';
import { testPcConnection } from '../server-connection.js';
import { synchronizePairedPc } from '../pc-pairing.js';
import { mergePcHealthMeta, savePcHostMeta } from '../hosting-pairing.js';
import { tr, useLanguage } from '../i18n.js';
import { useLayer } from '../nav.js';

export default function QrPairingConfirmModal({ payload, onCancel, onDone }) {
  useLanguage();
  const [deviceName, setDeviceName] = useState(() => (isNative() ? tr('Celular Android') : tr('Navegador')));
  const [pcInfo, setPcInfo] = useState(null);
  const [busy, setBusy] = useState(false);
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState('');
  const actionRef = useRef(null);

  useLayer(!!payload, () => {
    if (!busy) onCancel?.();
  });

  useEffect(() => {
    if (!payload) return undefined;
    setError('');
    setWaiting(false);
    setBusy(false);
    setPcInfo({
      name: payload.name,
      lanIp: payload.lanIp,
      mac: payload.mac,
      url: payload.url,
    });
    const ac = new AbortController();
    // Opportunistically enrich hostname/IP/MAC from /api/health without blocking confirmation.
    if (isNative() && payload.url) {
      testPcConnection(payload.url, { signal: ac.signal }).then((health) => {
        if (ac.signal.aborted) return;
        setPcInfo((prev) => ({
          name: health.hostName || health.hostname || prev?.name || payload.name,
          lanIp: health.lanIp || prev?.lanIp || payload.lanIp,
          mac: health.macAddress || health.mac || prev?.mac || payload.mac,
          url: health.server || payload.url,
          latencyMs: health.latencyMs,
        }));
      }).catch(() => {});
    }
    return () => {
      ac.abort();
      actionRef.current?.abort();
      actionRef.current = null;
    };
  }, [payload]);

  if (!payload) return null;

  const displayName = pcInfo?.name || payload.name || 'PC';
  const displayIp = pcInfo?.lanIp || payload.lanIp || payload.url;
  const displayMac = pcInfo?.mac || payload.mac || '';
  const formattedCode = `${payload.code.slice(0, 3)} ${payload.code.slice(3)}`;

  async function acceptPairing() {
    if (actionRef.current) return;
    const controller = actionRef.current = new AbortController();
    setBusy(true);
    setError('');
    setWaiting(false);
    let rollback;
    try {
      let health = null;
      if (isNative()) {
        rollback = config.configureConnection({
          local: payload.url,
          remote: payload.remote || '',
        });
        health = await api.health({ pc: config.connection.local || config.connection.remote, signal: controller.signal });
      }
      const pc = isNative() ? (config.connection.local || config.connection.remote) : '';
      const pairRes = await api.pair(payload.code, deviceName.trim() || tr('Aparelho'), pc);
      rollback = undefined;

      savePcHostMeta({
        server: pc || payload.url,
        remote: payload.remote || '',
        name: pairRes?.hostName || health?.hostName || displayName,
        lanIp: pairRes?.lanIp || health?.lanIp || displayIp,
        mac: pairRes?.macAddress || health?.macAddress || displayMac,
      });
      if (health) mergePcHealthMeta(pc || payload.url, health);

      if (isNative()) {
        await synchronizePairedPc({
          connect: (signal) => api.switchToPc(signal, { resolveConflict: true }),
          signal: controller.signal,
          onWaiting: () => {
            if (!controller.signal.aborted) setWaiting(true);
          },
        });
      }
      if (controller.signal.aborted) return;
      onDone?.();
    } catch (err) {
      rollback?.();
      if (controller.signal.aborted) return;
      setError(err.status === 0
        ? tr('Não consegui falar com o PC. Confira se celular e PC estão no mesmo Wi-Fi e se o servidor está rodando.')
        : (err.message || tr('Não foi possível concluir o pareamento.')));
    } finally {
      if (actionRef.current === controller) {
        actionRef.current = null;
        if (!controller.signal.aborted) {
          setBusy(false);
          setWaiting(false);
        }
      }
    }
  }

  const modal = (
    <div
      className="fixed inset-0 z-[95] flex items-center justify-center bg-[#100810]/60 p-4 backdrop-blur-sm mc-modal-backdrop"
      onClick={() => !busy && onCancel?.()}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={tr('Aceitar pareamento')}
        className="mc-bubble mc-modal-card w-full max-w-sm space-y-4 rounded-[28px] border border-white/15 bg-cardDark/95 p-5 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-2">
          <div className="flex items-center gap-3">
            <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-2xl bg-accentPurple/25 text-accentPurpleLight">
              <Monitor size={22} />
            </div>
            <div className="min-w-0">
              <h3 className="text-base font-bold text-white">{tr('Parear com PC')}</h3>
              <p className="text-xs text-textMuted">{tr('Confirme os dados abaixo para conectar em um toque')}</p>
            </div>
          </div>
          {!busy && (
            <button
              type="button"
              onClick={onCancel}
              aria-label={tr('Fechar')}
              className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-white/5 text-textMuted hover:text-white"
            >
              <X size={16} />
            </button>
          )}
        </div>

        <div className="space-y-2 rounded-2xl border border-white/10 bg-composer p-3.5 text-sm">
          <div className="flex items-center justify-between gap-2">
            <span className="truncate font-semibold text-white">{displayName}</span>
            {pcInfo?.latencyMs != null && (
              <span className="inline-flex shrink-0 items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 text-[11px] font-medium text-emerald-300">
                <Wifi size={11} />
                {pcInfo.latencyMs} ms
              </span>
            )}
          </div>
          <div className="space-y-1 text-xs text-textMuted">
            <p className="break-all">
              <span className="text-white/60">{tr('IP LAN:')} </span>
              <span className="font-mono text-white/90">{displayIp}</span>
            </p>
            <p className="break-all">
              <span className="text-white/60">{tr('Endereço:')} </span>
              <span className="font-mono text-white/80">{payload.url}</span>
            </p>
            {displayMac && (
              <p className="break-all">
                <span className="text-white/60">{tr('MAC:')} </span>
                <span className="font-mono text-white/90">{displayMac}</span>
              </p>
            )}
          </div>
          <div className="flex items-center justify-between border-t border-white/10 pt-2 text-xs">
            <span className="flex items-center gap-1.5 text-textMuted">
              <ShieldCheck size={13} className="text-accentPurpleLight" />
              {tr('Código')}
            </span>
            <span className="font-mono text-base font-bold tracking-[0.2em] text-accentPurpleLight">
              {formattedCode}
            </span>
          </div>
        </div>

        <label className="block text-xs">
          <span className="text-textMuted">{tr('Nome deste aparelho')}</span>
          <input
            type="text"
            value={deviceName}
            disabled={busy}
            onChange={(e) => setDeviceName(e.target.value)}
            className="mt-1 w-full rounded-xl bg-composer px-3 py-2.5 text-sm text-white outline-none"
          />
        </label>

        {error && (
          <p role="alert" className="rounded-xl bg-red-500/15 px-3 py-2 text-xs text-red-200">
            {tr(error)}
          </p>
        )}

        {waiting && (
          <p role="status" className="rounded-xl bg-accentPurple/15 px-3 py-2 text-xs text-accentPurpleLight">
            {tr('Pareamento salvo. Aguardando trabalho ativo para conectar ao PC…')}
          </p>
        )}

        <div className="flex flex-col gap-2 pt-1">
          <button
            type="button"
            disabled={busy}
            onClick={acceptPairing}
            className="mc-bubble mc-glass-accent flex w-full items-center justify-center gap-2 rounded-full py-3.5 text-sm font-bold text-white disabled:opacity-50"
          >
            {busy ? <Loader2 size={17} className="animate-spin" /> : <CheckCircle2 size={17} />}
            {busy ? tr('Conectando ao PC…') : tr('Aceitar pareamento')}
          </button>
          <button
            type="button"
            onClick={() => {
              actionRef.current?.abort();
              onCancel?.();
            }}
            className="w-full py-2 text-xs text-textMuted hover:text-white"
          >
            {tr('Cancelar')}
          </button>
        </div>
      </div>
    </div>
  );

  // Portal to document.body so CSS `transform` on `.mc-drawer-panel` never traps `fixed inset-0`
  // inside the side menu and turns the drawer background black behind the confirmation modal.
  return typeof document !== 'undefined' ? createPortal(modal, document.body) : modal;
}
