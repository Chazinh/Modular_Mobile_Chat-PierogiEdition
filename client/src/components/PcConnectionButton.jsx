import React, { useEffect, useRef, useState } from 'react';
import { api, config, isNative } from '../api.js';
import { synchronizePairedPc } from '../pc-pairing.js';
import { tr, useLanguage } from '../i18n.js';
import { connectionHealth } from '../server-connection.js';

// Return to the paired PC without generating a new code or replaying a message.
export default function PcConnectionButton({ compact = false, onMessage = null } = {}) {
  useLanguage();
  const [connecting, setConnecting] = useState(false);
  const [message, setMessage] = useState('');
  const [health, setHealth] = useState(() => connectionHealth());
  const action = useRef(null);
  const onMessageRef = useRef(onMessage);
  onMessageRef.current = onMessage;

  const updateMessage = (next) => {
    setMessage(next);
    onMessageRef.current?.(next);
  };

  useEffect(() => {
    const handler = (e) => setHealth(e.detail);
    window.addEventListener('mc:connection-health', handler);
    return () => {
      window.removeEventListener('mc:connection-health', handler);
      action.current?.abort();
    };
  }, []);
  if (!isNative() || config.kind === 'pc' || !(config.connection.local || config.connection.remote)) return null;

  const isConflict = health?.code === 'CONFLICT' || message.toLowerCase().includes('conflit');

  async function connect(options = {}) {
    if (action.current) return;
    const controller = action.current = new AbortController();
    setConnecting(true); updateMessage('');
    try {
      await synchronizePairedPc({ connect: signal => api.switchToPc(signal, options), signal: controller.signal,
        onWaiting: () => updateMessage(tr('Pareamento salvo. Aguardando trabalho ativo para conectar ao PC…')) });
    } catch (error) { if (!controller.signal.aborted) updateMessage(error.message); }
    finally { if (action.current === controller) { action.current = null; if (!controller.signal.aborted) setConnecting(false); } }
  }

  const handleClick = () => (
    isConflict
      ? connect({ resolveConflict: true, resolveStrategy: 'prefer-pc' })
      : connect()
  );
  const primaryLabel = isConflict
    ? tr(connecting ? 'Resolvendo…' : 'Resolver e conectar')
    : tr(connecting ? (compact ? 'Conectando…' : 'Conectando ao PC…') : (compact ? 'Conectar' : 'Conectar ao PC'));
  const primaryClass = isConflict
    ? `${compact ? 'px-2.5 py-1 text-[11px]' : 'min-h-9 px-3.5 py-1.5 text-xs'} rounded-full bg-amber-500 hover:bg-amber-400 font-semibold text-neutral-950 disabled:opacity-60 shadow-sm`
    : `${compact ? 'px-2.5 py-1 text-[11px]' : 'min-h-9 px-3.5 py-1.5 text-xs'} rounded-full bg-accentPurple font-semibold text-white disabled:opacity-60`;

  return <div className={compact ? 'inline-flex flex-wrap items-center gap-1.5' : 'mt-2 flex flex-wrap items-center gap-2'}>
    <button type="button" onClick={handleClick} disabled={connecting} className={primaryClass}>
      {primaryLabel}
    </button>
    {connecting && (
      <button
        type="button"
        className={compact ? 'px-1.5 py-0.5 text-[11px] underline' : 'ml-1 min-h-9 text-xs underline'}
        onClick={() => { action.current?.abort(); action.current = null; setConnecting(false); updateMessage(''); }}
      >
        {tr('Cancelar')}
      </button>
    )}
    {!onMessage && message && <p role="status" className="mt-1 w-full break-words text-xs">{tr(message)}</p>}
  </div>;
}
