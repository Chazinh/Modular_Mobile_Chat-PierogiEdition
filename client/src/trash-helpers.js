// Pure Trash ("Lixeira") helpers and action coordinator, shared between UI views and unit tests.

export function trashItemKey(item) {
  if (!item || typeof item !== 'object') return 'item::';
  return `${item.type || 'item'}:${item.id || item.convId || ''}:${item.batch || ''}`;
}

export function buildTrashPayload(item) {
  if (!item || typeof item !== 'object') {
    throw new Error('Item da lixeira inválido.');
  }
  if (item.type === 'conversation') {
    if (!item.id) throw new Error('ID da conversa na lixeira inválido.');
    return { type: 'conversation', id: item.id };
  }
  if (item.type === 'interactions' || item.type === 'responses') {
    if (!item.convId || !item.batch) throw new Error('Lote da lixeira inválido.');
    return { type: item.type, convId: item.convId, batch: item.batch };
  }
  throw new Error('Item da lixeira inválido.');
}

export function trashDaysLeft(deletedAt, retentionDays = 30, nowMs = Date.now()) {
  if (!deletedAt) return null;
  const ts = new Date(deletedAt).getTime();
  if (!Number.isFinite(ts)) return null;
  const days = Number(retentionDays) > 0 ? Number(retentionDays) : 30;
  return Math.max(0, Math.ceil((days * 86_400_000 - (nowMs - ts)) / 86_400_000));
}

export function trashItemSummary(item, tr = (s, vals = []) => String(s).replace(/\{(\d+)\}/g, (_, i) => vals[i] ?? '')) {
  if (!item) return '';
  if (item.type === 'conversation') {
    return tr('Conversa “{0}”{1}', [
      item.name || item.id || '',
      item.count ? tr(' · {0} mensagem(ns)', [item.count]) : '',
    ]);
  }
  if (item.type === 'interactions') {
    return tr('{0} mensagem(ns) apagada(s) em “{1}”', [item.count || 0, item.name || '']);
  }
  if (item.type === 'responses') {
    return tr('{0} resposta(s) apagada(s) em “{1}”', [item.count || 0, item.name || '']);
  }
  return item.name || item.preview || item.id || '';
}

export function removeTrashItemFromState(trash, item) {
  if (!trash || !Array.isArray(trash.items)) return trash;
  const key = trashItemKey(item);
  return { ...trash, items: trash.items.filter((x) => trashItemKey(x) !== key) };
}

export function clearTrashState(trash) {
  return { days: trash?.days || 30, items: [] };
}

export function normalizeTrashResponse(res) {
  return {
    days: Number(res?.days) > 0 ? Number(res.days) : 30,
    items: Array.isArray(res?.items) ? res.items : [],
  };
}

export function createTrashActions({
  api,
  confirm,
  getTrash,
  setTrash,
  setTrashError,
  setLoading,
  getBusy,
  setBusy,
  setActionError,
  setNotice,
  onChanged,
  onDaysChange,
  tr = (s, vals = []) => String(s).replace(/\{(\d+)\}/g, (_, i) => vals[i] ?? ''),
}) {
  async function load({ silent = false } = {}) {
    if (!silent) setLoading?.(true);
    try {
      const next = normalizeTrashResponse(await api.trash());
      setTrash?.(next);
      setTrashError?.('');
      onDaysChange?.(next.days);
      return next;
    } catch (e) {
      const message = e?.message || tr('Não foi possível carregar a lixeira.');
      setTrashError?.(message);
      return null;
    } finally {
      if (!silent) setLoading?.(false);
    }
  }

  async function restore(item) {
    if (getBusy?.()) return { ok: false, busy: true };
    const key = trashItemKey(item);
    setBusy?.({ kind: 'restore', key });
    setActionError?.('');
    setNotice?.(null);
    try {
      const payload = buildTrashPayload(item);
      const result = await api.restoreTrash(payload);
      setTrash?.((prev) => removeTrashItemFromState(prev, item));
      await onChanged?.({ action: 'restore', item, result });
      await load({ silent: true });
      const labelName = result?.name || item.name || '';
      const text = item.type === 'conversation'
        ? (result?.archived
            ? tr('Conversa “{0}” recuperada (em Arquivados).', [labelName])
            : tr('Conversa “{0}” recuperada e de volta no menu principal.', [labelName]))
        : tr('Itens recuperados na conversa “{0}”.', [labelName]);
      setNotice?.({ kind: 'restored', isConversation: item.type === 'conversation', archived: Boolean(result?.archived), text });
      return { ok: true, result };
    } catch (e) {
      setActionError?.(e?.message || tr('Não foi possível recuperar este item.'));
      return { ok: false, error: e };
    } finally {
      setBusy?.(null);
    }
  }

  async function purgeOne(item) {
    if (getBusy?.()) return { ok: false, busy: true };
    const prompt = item?.type === 'conversation'
      ? tr('Apagar definitivamente a conversa “{0}”? Esta ação não pode ser desfeita.', [item.name || item.id || ''])
      : tr('Apagar DE VEZ? Esta ação não pode ser desfeita.');
    if (!await confirm(prompt)) return { ok: false, cancelled: true };
    const key = trashItemKey(item);
    setBusy?.({ kind: 'purge', key });
    setActionError?.('');
    setNotice?.(null);
    try {
      const payload = buildTrashPayload(item);
      const result = await api.purgeTrash(payload);
      setTrash?.((prev) => removeTrashItemFromState(prev, item));
      await onChanged?.({ action: 'purge', item, result });
      await load({ silent: true });
      const text = item?.type === 'conversation'
        ? tr('Conversa “{0}” apagada definitivamente.', [item.name || ''])
        : tr('Apagado definitivamente.');
      setNotice?.({ kind: 'purged', isConversation: item?.type === 'conversation', text });
      return { ok: true, result };
    } catch (e) {
      setActionError?.(e?.message || tr('Não foi possível apagar definitivamente.'));
      return { ok: false, error: e };
    } finally {
      setBusy?.(null);
    }
  }

  async function purgeAll() {
    if (getBusy?.()) return { ok: false, busy: true };
    const current = getTrash?.();
    if (current && Array.isArray(current.items) && current.items.length === 0) {
      return { ok: true, empty: true };
    }
    if (!await confirm(tr('Esvaziar a lixeira? Tudo o que está nela será apagado de vez e não poderá ser restaurado.'))) {
      return { ok: false, cancelled: true };
    }
    setBusy?.({ kind: 'purgeAll', key: '__all__' });
    setActionError?.('');
    setNotice?.(null);
    try {
      const result = await api.purgeAllTrash();
      setTrash?.((prev) => clearTrashState(prev));
      await onChanged?.({ action: 'purgeAll', result });
      await load({ silent: true });
      setNotice?.({ kind: 'purgedAll', text: tr('Lixeira esvaziada.') });
      return { ok: true, result };
    } catch (e) {
      setActionError?.(e?.message || tr('Não foi possível esvaziar a lixeira.'));
      await load({ silent: true });
      return { ok: false, error: e };
    } finally {
      setBusy?.(null);
    }
  }

  return { load, restore, purgeOne, purgeAll };
}
