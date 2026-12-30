import React, { useEffect, useRef, useState } from 'react';
import { Loader2, RotateCcw, Trash2, ArrowLeft } from 'lucide-react';
import { tr, useLanguage } from '../i18n.js';
import { api } from '../api.js';
import { useConfirm } from './ConfirmProvider.jsx';
import {
  createTrashActions,
  trashDaysLeft,
  trashItemKey,
  trashItemSummary,
} from '../trash-helpers.js';

// Shared Trash ("Lixeira") UI used by HomeDrawer and GlobalSettings.
// Provides clear Restore ("Recuperar") and Permanent Delete ("Apagar de vez") actions,
// explicit busy spinners, error banners, and immediate main-list synchronization.
export default function TrashPanel({ onChanged, onDaysChange, onGoToMain, variant = 'drawer' }) {
  useLanguage();
  const confirm = useConfirm();
  const [trash, setTrash] = useState(null);
  const [trashError, setTrashError] = useState('');
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(null);
  const [actionError, setActionError] = useState('');
  const [notice, setNotice] = useState(null);

  const trashRef = useRef(trash);
  trashRef.current = trash;
  const busyRef = useRef(busy);
  busyRef.current = busy;
  const onChangedRef = useRef(onChanged);
  onChangedRef.current = onChanged;
  const onDaysChangeRef = useRef(onDaysChange);
  onDaysChangeRef.current = onDaysChange;

  const actionsRef = useRef(null);
  if (!actionsRef.current) {
    actionsRef.current = createTrashActions({
      api,
      confirm: (message) => confirm(message),
      getTrash: () => trashRef.current,
      setTrash,
      setTrashError,
      setLoading,
      getBusy: () => busyRef.current,
      setBusy,
      setActionError,
      setNotice,
      onChanged: (detail) => onChangedRef.current?.(detail),
      onDaysChange: (days) => onDaysChangeRef.current?.(days),
      tr,
    });
  }
  const actions = actionsRef.current;

  useEffect(() => {
    actions.load();
  }, [actions]);

  const isBusy = Boolean(busy);
  const isPurgingAll = busy?.kind === 'purgeAll';
  const items = trash?.items || [];
  const countLabel = items.length === 1
    ? tr('1 item na lixeira')
    : tr('{0} itens na lixeira', [items.length]);

  const content = (
    <>
      {trashError && (
        <div role="alert" className="flex items-center justify-between gap-3 rounded-2xl border border-red-400/25 bg-red-500/15 px-3 py-2.5 text-xs text-red-200">
          <span className="min-w-0 flex-1">
            {tr('Não foi possível carregar a lixeira (')}{trashError}{tr('). Seus itens continuam guardados no servidor de origem (PC ou aparelho).')}
          </span>
          <button
            type="button"
            disabled={loading || isBusy}
            onClick={() => actions.load()}
            className="shrink-0 rounded-full bg-cardDark px-3 py-1.5 text-xs font-medium text-white disabled:opacity-50"
          >
            {tr('Tentar de novo')}
          </button>
        </div>
      )}

      {actionError && (
        <p role="alert" className="rounded-2xl border border-red-400/25 bg-red-500/15 px-3 py-2 text-xs text-red-200">
          {tr(actionError)}
        </p>
      )}

      {notice && (
        <div role="status" className="flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-emerald-400/25 bg-emerald-500/15 px-3 py-2 text-xs text-emerald-200">
          <span className="min-w-0 flex-1">{notice.text}</span>
          {notice.kind === 'restored' && notice.isConversation && onGoToMain && (
            <button
              type="button"
              onClick={onGoToMain}
              className="inline-flex shrink-0 items-center gap-1 rounded-full bg-white/10 px-2.5 py-1 text-[11.5px] font-semibold text-white hover:bg-white/20"
            >
              <ArrowLeft size={12} />
              <span>{tr('Ver menu principal')}</span>
            </button>
          )}
        </div>
      )}

      {loading && !trash && !trashError && (
        <p className="flex items-center gap-2 py-2 text-sm text-textMuted">
          <Loader2 size={15} className="animate-spin text-accentPurpleLight" />
          <span>{tr('Carregando…')}</span>
        </p>
      )}

      {trash && items.length === 0 && !trashError && (
        <p className="py-1 text-sm text-textMuted">{tr('A lixeira está vazia.')}</p>
      )}

      {items.length > 0 && (
        <div className="flex items-center justify-between gap-2 border-b border-white/10 pb-2 text-xs text-textMuted">
          <span>{countLabel}</span>
          <button
            type="button"
            data-trash-action="purge-all"
            disabled={isBusy}
            aria-busy={isPurgingAll}
            onClick={() => actions.purgeAll()}
            className="inline-flex items-center gap-1.5 rounded-full border border-red-400/25 bg-red-500/15 px-3 py-1.5 text-xs font-semibold text-red-300 hover:bg-red-500/25 active:bg-red-500/30 disabled:opacity-50"
          >
            {isPurgingAll ? <Loader2 size={13} className="animate-spin" /> : <Trash2 size={13} />}
            <span>{isPurgingAll ? tr('Esvaziando…') : tr('Esvaziar lixeira')}</span>
          </button>
        </div>
      )}

      {items.map((item) => {
        const key = trashItemKey(item);
        const isRestoringThis = busy?.kind === 'restore' && busy.key === key;
        const isPurgingThis = busy?.kind === 'purge' && busy.key === key;
        const left = trashDaysLeft(item.deletedAt, trash?.days || 30);
        const deletedLabel = item.deletedAt ? new Date(item.deletedAt).toLocaleString() : '';

        return (
          <div
            key={key}
            data-trash-item={key}
            className="space-y-2.5 rounded-2xl border border-white/[0.06] bg-composer px-3 py-3 text-sm"
          >
            <div className="min-w-0">
              <p className="break-words text-[13.5px] font-medium leading-snug text-white">
                {trashItemSummary(item, tr)}
              </p>
              {item.preview && (
                <p className="mt-1 line-clamp-2 break-words text-[12px] italic text-textMuted">
                  “{item.preview}”
                </p>
              )}
              {(deletedLabel || left != null) && (
                <p className="mt-1 text-[11px] text-textMuted">
                  {deletedLabel && (<>{tr('apagado em ')}{deletedLabel}</>)}
                  {deletedLabel && left != null && ' '}
                  {left != null && (<>{tr('· restam ')}{left}{tr(' dia(s)')}</>)}
                </p>
              )}
            </div>

            <div className="flex items-center gap-2 pt-0.5">
              <button
                type="button"
                data-trash-action="restore"
                disabled={isBusy}
                aria-busy={isRestoringThis}
                onClick={() => actions.restore(item)}
                className="mc-bubble mc-glass-accent flex min-h-[36px] flex-1 items-center justify-center gap-1.5 rounded-full px-3.5 py-2 text-xs font-semibold text-white disabled:opacity-50"
              >
                {isRestoringThis ? <Loader2 size={14} className="animate-spin" /> : <RotateCcw size={14} />}
                <span>{isRestoringThis ? tr('Recuperando…') : tr('Recuperar')}</span>
              </button>
              <button
                type="button"
                data-trash-action="purge"
                disabled={isBusy}
                aria-busy={isPurgingThis}
                onClick={() => actions.purgeOne(item)}
                aria-label={tr('Apagar de vez')}
                title={tr('Apagar de vez')}
                className="inline-flex min-h-[36px] shrink-0 items-center justify-center gap-1.5 rounded-full border border-red-400/25 bg-red-500/15 px-3 py-2 text-xs font-medium text-red-300 hover:bg-red-500/25 active:bg-red-500/30 disabled:opacity-50"
              >
                {isPurgingThis ? <Loader2 size={14} className="animate-spin" /> : <Trash2 size={14} />}
                <span>{isPurgingThis ? tr('Apagando…') : tr('Apagar de vez')}</span>
              </button>
            </div>
          </div>
        );
      })}
    </>
  );

  if (variant === 'section') {
    return <div className="space-y-2.5">{content}</div>;
  }

  return (
    <div className="mc-bubble space-y-3 rounded-[26px] p-4 text-sm">
      {content}
    </div>
  );
}
