import React, { useEffect, useRef, useState } from 'react';
import { Loader2, Trash2 } from 'lucide-react';
import { api } from '../api.js';
import { tr, useLanguage } from '../i18n.js';
import { canDeleteHostEntry, filterRemovablePairedDevices } from '../hosting-pairing.js';

const deviceKey = (origin, id) => JSON.stringify([origin?.kind, origin?.server, id]);

// Both settings entry points must use the same mutation, origin and live-list lifecycle.
export default function PairedDevices() {
  useLanguage();
  const [devices, setDevices] = useState(null);
  const [currentDeviceId, setCurrentDeviceId] = useState(null);
  const [error, setError] = useState('');
  const [message, setMessage] = useState('');
  const [removing, setRemoving] = useState('');
  const [pruning, setPruning] = useState(false);
  const read = useRef(0), originRef = useRef(null), removal = useRef('');
  const removed = useRef(new Set());

  async function load() {
    const revision = ++read.current;
    let origin;
    try {
      const result = await api.devices({ onTarget: target => { origin = { server: target.server, kind: target.kind }; } });
      if (revision !== read.current) return;
      originRef.current = origin;
      setCurrentDeviceId(result.currentDeviceId || null);
      const filtered = filterRemovablePairedDevices(result.devices, { originKind: origin?.kind })
        .filter(device => !removed.current.has(deviceKey(origin, device.id)));
      setDevices(filtered);
      setError('');
    } catch (failure) {
      if (revision === read.current) setError(failure.message);
    }
  }

  async function remove(device) {
    const origin = originRef.current;
    if (!origin || removal.current || pruning) return;
    // Built-in local Android host can NEVER be deleted.
    if (!canDeleteHostEntry(device)) {
      setError(tr('O host Android embutido não pode ser removido.'));
      return;
    }
    removal.current = device.id;
    read.current++; // An older GET cannot put the removed item back.
    setRemoving(device.id);
    setMessage(''); setError('');
    const sameOrigin = () => originRef.current?.server === origin.server && originRef.current?.kind === origin.kind;
    try {
      const result = await api.revokeDevice(device.id, { origin, device });
      removed.current.add(deviceKey(origin, device.id));
      if (sameOrigin()) {
        if (result.currentDeviceId !== undefined) setCurrentDeviceId(result.currentDeviceId || null);
        setDevices(current => filterRemovablePairedDevices(result.devices || current, { originKind: origin?.kind })
          .filter(item => !removed.current.has(deviceKey(origin, item.id))));
        setMessage(tr('Pareamento removido: {0}.', [device.name]));
      }
      if (originRef.current) await load();
    } catch (failure) {
      if (sameOrigin()) setError(failure.message);
    } finally { removal.current = ''; setRemoving(''); }
  }

  async function pruneOld() {
    const origin = originRef.current;
    if (!origin || removal.current || pruning) return;
    removal.current = '__prune__';
    read.current++;
    setPruning(true);
    setMessage(''); setError('');
    const sameOrigin = () => originRef.current?.server === origin.server && originRef.current?.kind === origin.kind;
    try {
      const result = await api.pruneOldDevices({ origin });
      if (sameOrigin()) {
        if (result.currentDeviceId !== undefined) setCurrentDeviceId(result.currentDeviceId || null);
        setDevices(filterRemovablePairedDevices(result.devices || [], { originKind: origin?.kind }));
        const count = Number(result.revoked) || 0;
        setMessage(count > 0
          ? tr('{0} pareamento(s) antigo(s) removido(s).', [count])
          : tr('Nenhum pareamento antigo para remover.'));
      }
      if (originRef.current) await load();
    } catch (failure) {
      if (sameOrigin()) setError(failure.message);
    } finally { removal.current = ''; setPruning(false); }
  }

  useEffect(() => {
    load();
    const changed = () => {
      read.current++; originRef.current = null;
      setDevices(null); setCurrentDeviceId(null); setMessage(''); setError('');
      load();
    };
    const updated = event => { if (event.detail?.type === 'devices' && !removal.current) load(); };
    const resumed = () => { if (document.visibilityState !== 'hidden') load(); };
    window.addEventListener('mc:connection-change', changed);
    window.addEventListener('mc:event', updated);
    window.addEventListener('mc:resume', resumed);
    document.addEventListener('visibilitychange', resumed);
    return () => {
      read.current++; originRef.current = null;
      window.removeEventListener('mc:connection-change', changed);
      window.removeEventListener('mc:event', updated);
      window.removeEventListener('mc:resume', resumed);
      document.removeEventListener('visibilitychange', resumed);
    };
  }, []);

  const active = filterRemovablePairedDevices(devices, { originKind: originRef.current?.kind })
    .filter(device => !removed.current.has(deviceKey(originRef.current, device.id)))
    .sort((a, b) => (b.id === currentDeviceId) - (a.id === currentDeviceId));
  const oldCount = currentDeviceId
    ? active.filter(d => d.id !== currentDeviceId).length
    : (active.length > 1 ? active.length : 0);

  if (originRef.current?.kind === 'local' && active.length === 0 && !error && !message) {
    return null;
  }
  return <>
    {message && <p role="status" className="rounded-xl bg-green-500/10 px-3 py-2 text-xs text-green-300">{message}</p>}
    {error && <p role="alert" className="rounded-xl bg-red-500/10 px-3 py-2 text-xs text-red-300">{tr(error)}</p>}
    {devices && (
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p aria-live="polite" className="text-xs text-textMuted">{tr('Pareamentos ativos: {0}', [active.length])}</p>
        {oldCount > 0 && originRef.current?.kind !== 'local' && (
          <button
            type="button"
            disabled={pruning || !!removing}
            onClick={pruneOld}
            className="inline-flex items-center gap-1.5 rounded-full bg-red-500/15 px-3 py-1 text-[11px] font-medium text-red-200 active:bg-red-500/25 disabled:opacity-40"
          >
            {pruning && <Loader2 size={12} className="animate-spin" />}
            {tr('Remover antigos ({0})', [oldCount])}
          </button>
        )}
      </div>
    )}
    {active.map(device => {
      const isCurrent = Boolean(currentDeviceId && device.id === currentDeviceId);
      return (
        <div key={device.id} className="flex items-center justify-between rounded-xl bg-composer px-3 py-2 text-sm">
          <span className="min-w-0 break-words">
            <span className="flex flex-wrap items-center gap-1.5">
              <span>{device.name}</span>
              {isCurrent && (
                <span className="rounded-full bg-accentPurple/25 px-2 py-0.5 text-[10px] font-semibold text-accentPurpleLight">
                  {tr('Este aparelho')}
                </span>
              )}
            </span>
            <span className="block text-[11px] text-textMuted">
              {tr('visto ')}{device.last_seen_at ? new Date(device.last_seen_at).toLocaleString() : tr('nunca')}{' · '}{tr('ID {0}', [device.id.slice(-6)])}
            </span>
          </span>
          {canDeleteHostEntry(device) && !isCurrent && (
            <button type="button" onClick={() => remove(device)} disabled={!!removing || pruning}
              aria-label={tr('Remover pareamento de {0}', [device.name])} aria-busy={removing === device.id}
              className="ml-2 flex h-11 w-11 shrink-0 items-center justify-center rounded-full text-red-300 active:bg-red-500/15 disabled:opacity-40">
              {removing === device.id ? <Loader2 size={18} className="animate-spin" /> : <Trash2 size={18} />}
            </button>
          )}
        </div>
      );
    })}
  </>;
}
