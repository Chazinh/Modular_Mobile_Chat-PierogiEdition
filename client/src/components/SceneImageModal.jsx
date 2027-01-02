import React, { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Check, ChevronLeft, ChevronRight, Download, Loader2, RefreshCw, Trash2, X } from 'lucide-react';
import { api, isNative } from '../api.js';
import { tr, useLanguage } from '../i18n.js';
import { useLayer } from '../nav.js';
import { useConfirm } from './ConfirmProvider.jsx';
import '../drawer.css';

// Small in-memory ObjectURL cache so reopening an indexed scene image is instant.
const IMAGE_URL_CACHE = new Map();
const MAX_CACHED_IMAGES = 24;

function cacheImageEntry(key, entry) {
  if (IMAGE_URL_CACHE.size >= MAX_CACHED_IMAGES && !IMAGE_URL_CACHE.has(key)) {
    const oldestKey = IMAGE_URL_CACHE.keys().next().value;
    const oldest = IMAGE_URL_CACHE.get(oldestKey);
    if (oldest?.url) URL.revokeObjectURL(oldest.url);
    IMAGE_URL_CACHE.delete(oldestKey);
  }
  IMAGE_URL_CACHE.set(key, entry);
}

function evictCachedImage(key) {
  const existing = IMAGE_URL_CACHE.get(key);
  if (existing?.url) URL.revokeObjectURL(existing.url);
  IMAGE_URL_CACHE.delete(key);
}

function blobToBase64(blob) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onloadend = () => {
      const result = String(reader.result || '');
      const idx = result.indexOf('base64,');
      resolve(idx >= 0 ? result.slice(idx + 7) : result);
    };
    reader.onerror = () => reject(new Error(tr('Não foi possível ler a imagem.')));
    reader.readAsDataURL(blob);
  });
}

export async function saveBlobToGallery(blob, mime = 'image/jpeg', filename = 'ModularChat-scene.jpg') {
  const ext = mime.includes('png') ? 'png' : mime.includes('webp') ? 'webp' : 'jpg';
  const finalName = filename.endsWith(`.${ext}`) ? filename : `${filename.replace(/\.[^.]+$/, '')}.${ext}`;
  if (isNative() && window?.Capacitor?.Plugins?.Gallery?.saveImage) {
    const base64 = await blobToBase64(blob);
    await window.Capacitor.Plugins.Gallery.saveImage({
      base64,
      filename: finalName,
      mimeType: mime,
    });
    return { gallery: true, filename: finalName };
  }
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = finalName;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  setTimeout(() => URL.revokeObjectURL(url), 5000);
  return { gallery: false, filename: finalName };
}

export default function SceneImageModal({ chatId, chatName, images = [], generating = false, onGenerate, onDelete, onClose, onNotice }) {
  useLanguage();
  const confirm = useConfirm();
  const open = Array.isArray(images) && images.length > 0;
  useLayer(open, onClose);

  const [index, setIndex] = useState(Math.max(0, images.length - 1));
  const [entry, setEntry] = useState(null);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [savedOk, setSavedOk] = useState(false);
  const [error, setError] = useState('');
  const prevLenRef = useRef(images.length);
  const savedTimerRef = useRef(0);

  useEffect(() => {
    if (!open) {
      prevLenRef.current = images.length;
      return;
    }
    if (images.length > prevLenRef.current) {
      setIndex(images.length - 1);
    } else {
      setIndex((prev) => Math.min(Math.max(0, prev), images.length - 1));
    }
    prevLenRef.current = images.length;
  }, [open, images.length]);

  useEffect(() => () => clearTimeout(savedTimerRef.current), []);

  useEffect(() => {
    if (!open) return undefined;
    const onKey = (e) => {
      if (e.key === 'Escape') onClose?.();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  const current = open ? images[Math.min(index, images.length - 1)] : null;

  useEffect(() => {
    if (!current || !chatId) {
      setEntry(null);
      return undefined;
    }
    const cacheKey = `${chatId}:${current.id}`;
    const hit = IMAGE_URL_CACHE.get(cacheKey);
    if (hit) {
      setEntry(hit);
      setLoading(false);
      setError('');
      return undefined;
    }
    const ac = new AbortController();
    setLoading(true);
    setError('');
    setEntry(null);
    api.fetchMessageImageBlob(chatId, current.id, { signal: ac.signal })
      .then(({ blob, mime }) => {
        if (ac.signal.aborted) return;
        const url = URL.createObjectURL(blob);
        const next = { url, blob, mime };
        cacheImageEntry(cacheKey, next);
        setEntry(next);
      })
      .catch((err) => {
        if (!ac.signal.aborted) setError(err?.message || tr('Não foi possível abrir a imagem.'));
      })
      .finally(() => {
        if (!ac.signal.aborted) setLoading(false);
      });
    return () => ac.abort();
  }, [chatId, current?.id]);

  if (!open || !current) return null;

  async function handleSaveToGallery() {
    if (!entry?.blob || saving) return;
    setSaving(true);
    setError('');
    try {
      const safeTitle = String(chatName || 'cena').replace(/[^\w-]+/g, '_').slice(0, 32) || 'cena';
      const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19);
      const res = await saveBlobToGallery(entry.blob, entry.mime, `ModularChat_${safeTitle}_${stamp}.jpg`);
      setSavedOk(true);
      clearTimeout(savedTimerRef.current);
      savedTimerRef.current = setTimeout(() => setSavedOk(false), 1600);
      onNotice?.(res.gallery ? tr('Imagem salva na galeria.') : tr('Imagem salva.'));
    } catch (err) {
      setError(err?.message || tr('Não foi possível salvar na galeria.'));
    } finally {
      setSaving(false);
    }
  }

  async function handleDeleteImage() {
    if (!onDelete || !current?.id || deleting) return;
    if (!await confirm(tr('Excluir esta imagem?'))) return;
    setDeleting(true);
    setError('');
    try {
      await onDelete(current.id);
      evictCachedImage(`${chatId}:${current.id}`);
      onNotice?.(tr('Imagem excluída.'));
    } catch (err) {
      setError(err?.message || tr('Não foi possível excluir a imagem.'));
    } finally {
      setDeleting(false);
    }
  }

  const modal = (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={tr('Imagem da cena')}
      className="fixed inset-0 z-[95] flex items-center justify-center bg-black/75 p-4 backdrop-blur-md mc-modal-backdrop"
      onClick={onClose}
      onPointerDown={(e) => e.stopPropagation()}
      onTouchStart={(e) => e.stopPropagation()}
    >
      <div
        className="mc-glass-pill mc-modal-card flex w-full max-w-[92vw] max-h-[88vh] sm:max-w-[780px] flex-col gap-3 rounded-[28px] p-4 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between gap-2 px-1">
          <div className="min-w-0">
            <h3 className="truncate text-[15px] font-semibold text-white">{tr('Imagem da cena')}</h3>
            <p className="text-[11px] text-textMuted">
              {current.width || 1366}×{current.height || 768}
              {images.length > 1 ? ` · ${index + 1}/${images.length}` : ''}
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={tr('Fechar')}
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-white/10 text-white hover:bg-white/20"
          >
            <X size={16} />
          </button>
        </div>

        <div className="relative flex min-h-[200px] items-center justify-center overflow-hidden rounded-2xl border border-white/10 bg-black/45">
          {loading && (
            <div className="flex items-center gap-2 py-16 text-sm text-textMuted">
              <Loader2 size={18} className="animate-spin text-accentPurpleLight" />
              <span>{tr('Carregando…')}</span>
            </div>
          )}
          {!loading && entry?.url && (
            <img
              src={entry.url}
              alt={chatName || tr('Imagem da cena')}
              className="max-h-[64vh] w-full object-contain select-none"
            />
          )}
          {!loading && error && (
            <p role="alert" className="px-4 py-12 text-center text-sm text-red-300">{tr(error)}</p>
          )}
          {images.length > 1 && (
            <>
              <button
                type="button"
                onClick={() => setIndex((i) => (i - 1 + images.length) % images.length)}
                aria-label={tr('Imagem anterior')}
                className="absolute left-2 top-1/2 -translate-y-1/2 flex h-9 w-9 items-center justify-center rounded-full bg-black/55 text-white hover:bg-black/75"
              >
                <ChevronLeft size={18} />
              </button>
              <button
                type="button"
                onClick={() => setIndex((i) => (i + 1) % images.length)}
                aria-label={tr('Próxima imagem')}
                className="absolute right-2 top-1/2 -translate-y-1/2 flex h-9 w-9 items-center justify-center rounded-full bg-black/55 text-white hover:bg-black/75"
              >
                <ChevronRight size={18} />
              </button>
            </>
          )}
        </div>

        <div className="flex items-center justify-between gap-2.5 pt-0.5">
          {onDelete ? (
            <button
              type="button"
              disabled={deleting || generating}
              onClick={handleDeleteImage}
              aria-label={deleting ? tr('Excluindo…') : tr('Excluir imagem')}
              title={deleting ? tr('Excluindo…') : tr('Excluir imagem')}
              className="mc-glass-pill inline-flex h-11 w-11 items-center justify-center rounded-full text-red-300 shadow-lg hover:bg-red-500/15 hover:text-red-200 active:scale-90 disabled:opacity-45"
            >
              {deleting ? (
                <Loader2 size={18} className="animate-spin" aria-hidden="true" />
              ) : (
                <Trash2 size={18} aria-hidden="true" />
              )}
            </button>
          ) : <span />}

          <div className="flex items-center gap-2.5">
            {onGenerate && (
              <button
                type="button"
                disabled={generating || deleting}
                onClick={onGenerate}
                aria-label={generating ? tr('Gerando imagem…') : tr('Nova imagem')}
                title={generating ? tr('Gerando imagem…') : tr('Nova imagem')}
                className="mc-glass-pill inline-flex h-11 w-11 items-center justify-center rounded-full text-white shadow-lg hover:bg-white/10 active:scale-90 disabled:opacity-45"
              >
                <RefreshCw size={18} className={generating ? 'animate-spin text-accentPurpleLight' : ''} aria-hidden="true" />
              </button>
            )}

            <button
              type="button"
              disabled={!entry?.blob || saving || deleting}
              onClick={handleSaveToGallery}
              aria-label={saving ? tr('Salvando…') : tr('Salvar na galeria')}
              title={saving ? tr('Salvando…') : tr('Salvar na galeria')}
              className="mc-bubble mc-glass-accent inline-flex h-11 w-11 items-center justify-center rounded-full text-white shadow-lg active:scale-90 disabled:opacity-45"
            >
              {saving ? (
                <Loader2 size={18} className="animate-spin" aria-hidden="true" />
              ) : savedOk ? (
                <Check size={18} aria-hidden="true" />
              ) : (
                <Download size={18} aria-hidden="true" />
              )}
            </button>
          </div>
        </div>
      </div>
    </div>
  );

  return typeof document !== 'undefined' && document.body ? createPortal(modal, document.body) : modal;
}
