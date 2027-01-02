import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { RotateCcw, X, ZoomIn, ZoomOut } from 'lucide-react';
import { tr, useLanguage } from '../i18n.js';
import { useLayer } from '../nav.js';
import {
  AVATAR_ZOOM_MAX,
  AVATAR_ZOOM_MIN,
  clampCropOffset,
  renderCroppedAvatar,
  zoomCropState,
} from '../avatar-crop.js';
import '../drawer.css';

const DEFAULT_FRAME = 264;

export default function AvatarCropModal({ file, round = false, title, onCancel, onConfirm }) {
  useLanguage();
  useLayer(!!file, () => {
    if (!saving) onCancel?.();
  });

  const [srcUrl, setSrcUrl] = useState('');
  const [imgSize, setImgSize] = useState(null);
  const [frameSize, setFrameSize] = useState(DEFAULT_FRAME);
  const [crop, setCrop] = useState({ zoom: 1, offsetX: 0, offsetY: 0 });
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const frameRef = useRef(null);
  const imgRef = useRef(null);
  const cropRef = useRef(crop);
  cropRef.current = crop;
  const imgSizeRef = useRef(imgSize);
  imgSizeRef.current = imgSize;
  const frameSizeRef = useRef(frameSize);
  frameSizeRef.current = frameSize;
  const pointersRef = useRef(new Map());
  const pinchRef = useRef(null);

  useEffect(() => {
    if (!file) {
      setSrcUrl('');
      setImgSize(null);
      setError('');
      setSaving(false);
      return undefined;
    }
    const url = URL.createObjectURL(file);
    setSrcUrl(url);
    setImgSize(null);
    setCrop({ zoom: 1, offsetX: 0, offsetY: 0 });
    setError('');
    setSaving(false);
    pointersRef.current.clear();
    pinchRef.current = null;
    return () => {
      URL.revokeObjectURL(url);
    };
  }, [file]);

  useLayoutEffect(() => {
    const el = frameRef.current;
    if (!el || !file) return undefined;
    const measure = () => {
      const next = Math.round(el.getBoundingClientRect().width || el.offsetWidth || DEFAULT_FRAME);
      if (next > 0 && next !== frameSizeRef.current) {
        setFrameSize(next);
        const curImg = imgSizeRef.current;
        if (curImg) {
          setCrop((c) => {
            const clamped = clampCropOffset({ imgW: curImg.w, imgH: curImg.h, frameSize: next, ...c });
            return { zoom: clamped.zoom, offsetX: clamped.offsetX, offsetY: clamped.offsetY };
          });
        }
      }
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return undefined;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [file]);

  // Escape closes on desktop web; non-passive wheel zooms around cursor.
  useEffect(() => {
    if (!file) return undefined;
    const onKey = (e) => {
      if (e.key === 'Escape' && !saving) onCancel?.();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [file, saving, onCancel]);

  useEffect(() => {
    const el = frameRef.current;
    if (!el || !file) return undefined;
    const onWheel = (e) => {
      const curImg = imgSizeRef.current;
      if (!curImg) return;
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const focal = {
        x: e.clientX - (rect.left + rect.width / 2),
        y: e.clientY - (rect.top + rect.height / 2),
      };
      const factor = Math.exp(-e.deltaY * 0.0022);
      setCrop((c) => {
        const next = zoomCropState({ imgW: curImg.w, imgH: curImg.h, frameSize: frameSizeRef.current, ...c }, c.zoom * factor, focal);
        return { zoom: next.zoom, offsetX: next.offsetX, offsetY: next.offsetY };
      });
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [file]);

  if (!file) return null;

  const geometry = imgSize
    ? clampCropOffset({ imgW: imgSize.w, imgH: imgSize.h, frameSize, ...crop })
    : null;

  const setZoomValue = (nextZoom) => {
    const curImg = imgSizeRef.current;
    if (!curImg) return;
    const next = zoomCropState({ imgW: curImg.w, imgH: curImg.h, frameSize: frameSizeRef.current, ...cropRef.current }, nextZoom);
    setCrop({ zoom: next.zoom, offsetX: next.offsetX, offsetY: next.offsetY });
  };

  const resetCrop = () => setCrop({ zoom: 1, offsetX: 0, offsetY: 0 });

  const startPinchFromPointers = () => {
    const pts = [...pointersRef.current.values()];
    if (pts.length < 2 || !frameRef.current) {
      pinchRef.current = null;
      return;
    }
    const rect = frameRef.current.getBoundingClientRect();
    const dx = pts[1].x - pts[0].x;
    const dy = pts[1].y - pts[0].y;
    pinchRef.current = {
      dist: Math.max(1, Math.hypot(dx, dy)),
      midX: (pts[0].x + pts[1].x) / 2 - (rect.left + rect.width / 2),
      midY: (pts[0].y + pts[1].y) / 2 - (rect.top + rect.height / 2),
      startCrop: { ...cropRef.current },
    };
  };

  const onPointerDown = (e) => {
    if (!imgSizeRef.current) return;
    e.stopPropagation();
    try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* ignore */ }
    pointersRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pointersRef.current.size === 2) startPinchFromPointers();
  };

  const onPointerMove = (e) => {
    const curImg = imgSizeRef.current;
    if (!curImg || !pointersRef.current.has(e.pointerId)) return;
    e.stopPropagation();
    const prev = pointersRef.current.get(e.pointerId);
    pointersRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });

    if (pointersRef.current.size >= 2 && pinchRef.current && frameRef.current) {
      const pts = [...pointersRef.current.values()];
      const rect = frameRef.current.getBoundingClientRect();
      const dist = Math.max(1, Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y));
      const midX = (pts[0].x + pts[1].x) / 2 - (rect.left + rect.width / 2);
      const midY = (pts[0].y + pts[1].y) / 2 - (rect.top + rect.height / 2);
      const p = pinchRef.current;
      const zoomed = zoomCropState(
        { imgW: curImg.w, imgH: curImg.h, frameSize: frameSizeRef.current, ...p.startCrop },
        p.startCrop.zoom * (dist / p.dist),
        { x: p.midX, y: p.midY },
      );
      const panned = clampCropOffset({
        imgW: curImg.w,
        imgH: curImg.h,
        frameSize: frameSizeRef.current,
        zoom: zoomed.zoom,
        offsetX: zoomed.offsetX + (midX - p.midX),
        offsetY: zoomed.offsetY + (midY - p.midY),
      });
      setCrop({ zoom: panned.zoom, offsetX: panned.offsetX, offsetY: panned.offsetY });
      return;
    }

    if (pointersRef.current.size === 1 && prev) {
      const dx = e.clientX - prev.x;
      const dy = e.clientY - prev.y;
      setCrop((c) => {
        const next = clampCropOffset({
          imgW: curImg.w,
          imgH: curImg.h,
          frameSize: frameSizeRef.current,
          zoom: c.zoom,
          offsetX: c.offsetX + dx,
          offsetY: c.offsetY + dy,
        });
        return { zoom: next.zoom, offsetX: next.offsetX, offsetY: next.offsetY };
      });
    }
  };

  const onPointerUp = (e) => {
    pointersRef.current.delete(e.pointerId);
    try { e.currentTarget.releasePointerCapture(e.pointerId); } catch { /* ignore */ }
    if (pointersRef.current.size < 2) pinchRef.current = null;
  };

  async function applyCrop() {
    if (saving || !imgRef.current || !imgSize) return;
    setSaving(true);
    setError('');
    try {
      const dataUrl = renderCroppedAvatar(imgRef.current, {
        frameSize,
        zoom: crop.zoom,
        offsetX: crop.offsetX,
        offsetY: crop.offsetY,
      });
      await onConfirm?.(dataUrl);
    } catch (err) {
      setError(err?.message || tr('Imagem inválida.'));
      setSaving(false);
    }
  }

  const maskRadius = round ? 'rounded-full' : 'rounded-[24px]';

  const modal = (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={title || tr('Ajustar foto')}
      className="fixed inset-0 z-[95] flex items-center justify-center bg-black/70 p-4 backdrop-blur-md mc-modal-backdrop"
      onClick={() => !saving && onCancel?.()}
      onPointerDown={(e) => e.stopPropagation()}
      onTouchStart={(e) => e.stopPropagation()}
    >
      <div
        className="mc-glass-pill mc-modal-card flex w-full max-w-[360px] flex-col gap-3.5 rounded-[28px] p-4 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between gap-2 px-1">
          <h3 className="truncate text-[15px] font-semibold text-white">{title || tr('Ajustar foto')}</h3>
          <button
            type="button"
            disabled={saving}
            onClick={() => onCancel?.()}
            aria-label={tr('Fechar')}
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-white/10 text-white hover:bg-white/20 disabled:opacity-40"
          >
            <X size={16} />
          </button>
        </div>

        <div className="flex flex-col items-center">
          <div
            ref={frameRef}
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerUp}
            onPointerCancel={onPointerUp}
            className={`relative aspect-square w-full max-w-[280px] select-none overflow-hidden border border-white/15 bg-black/50 touch-none cursor-grab active:cursor-grabbing ${maskRadius}`}
          >
            {srcUrl && (
              <img
                ref={imgRef}
                src={srcUrl}
                alt=""
                draggable={false}
                onLoad={(e) => {
                  const img = e.currentTarget;
                  if (img.naturalWidth > 0 && img.naturalHeight > 0) {
                    setImgSize({ w: img.naturalWidth, h: img.naturalHeight });
                    setCrop({ zoom: 1, offsetX: 0, offsetY: 0 });
                    setError('');
                  } else {
                    setError(tr('Imagem inválida.'));
                  }
                }}
                onError={() => setError(tr('Imagem inválida.'))}
                className="pointer-events-none absolute left-1/2 top-1/2 max-w-none select-none"
                style={geometry ? {
                  width: `${geometry.dispW}px`,
                  height: `${geometry.dispH}px`,
                  transform: `translate3d(calc(-50% + ${geometry.offsetX}px), calc(-50% + ${geometry.offsetY}px), 0)`,
                } : { opacity: 0 }}
              />
            )}
            {/* Subtle rule-of-thirds framing guide */}
            <div aria-hidden="true" className="pointer-events-none absolute inset-0">
              <div className="absolute inset-x-0 top-1/3 h-px bg-white/15" />
              <div className="absolute inset-x-0 top-2/3 h-px bg-white/15" />
              <div className="absolute inset-y-0 left-1/3 w-px bg-white/15" />
              <div className="absolute inset-y-0 left-2/3 w-px bg-white/15" />
              <div className={`absolute inset-0 ring-1 ring-inset ring-white/30 ${maskRadius}`} />
            </div>
          </div>

          <div className="mt-3 flex w-full items-center gap-2 px-1">
            <button
              type="button"
              disabled={!imgSize || crop.zoom <= AVATAR_ZOOM_MIN}
              onClick={() => setZoomValue(crop.zoom - 0.25)}
              aria-label={tr('Diminuir zoom')}
              className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-white/10 text-textMuted hover:text-white disabled:opacity-35"
            >
              <ZoomOut size={15} />
            </button>
            <input
              type="range"
              min={AVATAR_ZOOM_MIN}
              max={AVATAR_ZOOM_MAX}
              step="0.02"
              value={crop.zoom}
              disabled={!imgSize}
              onChange={(e) => setZoomValue(Number(e.target.value))}
              aria-label={tr('Zoom da foto')}
              className="flex-1 accent-accentPurple"
            />
            <button
              type="button"
              disabled={!imgSize || crop.zoom >= AVATAR_ZOOM_MAX}
              onClick={() => setZoomValue(crop.zoom + 0.25)}
              aria-label={tr('Aumentar zoom')}
              className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-white/10 text-textMuted hover:text-white disabled:opacity-35"
            >
              <ZoomIn size={15} />
            </button>
            <button
              type="button"
              disabled={!imgSize || (crop.zoom === 1 && crop.offsetX === 0 && crop.offsetY === 0)}
              onClick={resetCrop}
              aria-label={tr('Centralizar foto')}
              title={tr('Centralizar foto')}
              className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-white/10 text-textMuted hover:text-white disabled:opacity-35"
            >
              <RotateCcw size={14} />
            </button>
          </div>
        </div>

        {error && <p role="alert" className="rounded-xl bg-red-500/15 px-3 py-2 text-xs text-red-200">{tr(error)}</p>}

        <div className="flex items-center gap-2 pt-0.5">
          <button
            type="button"
            disabled={saving}
            onClick={() => onCancel?.()}
            className="flex-1 rounded-full bg-white/10 py-2.5 text-[14px] font-medium text-white hover:bg-white/15 disabled:opacity-40"
          >
            {tr('Cancelar')}
          </button>
          <button
            type="button"
            disabled={saving || !imgSize}
            onClick={applyCrop}
            className="mc-bubble mc-glass-accent flex-1 rounded-full py-2.5 text-[14px] font-semibold text-white disabled:opacity-40"
          >
            {saving ? tr('Salvando…') : tr('Aplicar')}
          </button>
        </div>
      </div>
    </div>
  );

  return typeof document !== 'undefined' && document.body ? createPortal(modal, document.body) : modal;
}
