import React, { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Camera, QrCode, X, ClipboardPaste, Image as ImageIcon, AlertCircle, ZoomIn } from 'lucide-react';
import { tr, useLanguage } from '../i18n.js';
import { useLayer } from '../nav.js';
import { parsePairingPayload } from '../hosting-pairing.js';

const PREFERRED_ZOOMS = [1, 1.8, 2.5];
const MAX_CROP_CANVAS = 640;
// 1x1 transparent GIF suppresses Android WebView's stretched gray default play-button video poster.
const EMPTY_VIDEO_POSTER = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7';

export function chooseDefaultZoom(zoomCap) {
  if (!zoomCap || !Number.isFinite(zoomCap.min) || !Number.isFinite(zoomCap.max) || zoomCap.max <= zoomCap.min) {
    return 1;
  }
  const upper = Math.min(zoomCap.max, 2.5);
  const clamped = Math.min(upper, Math.max(zoomCap.min, 1.8));
  return Number(clamped.toFixed(2));
}

export function computeZoomOptions(zoomCap) {
  const hasHardware = Boolean(zoomCap && Number.isFinite(zoomCap.min) && Number.isFinite(zoomCap.max) && zoomCap.max > zoomCap.min);
  if (!hasHardware) return PREFERRED_ZOOMS;
  const values = [];
  for (const z of PREFERRED_ZOOMS) {
    const clamped = Number(Math.min(zoomCap.max, Math.max(zoomCap.min, z)).toFixed(2));
    if (!values.includes(clamped)) values.push(clamped);
  }
  return values.length ? values : [1];
}

// Computes the centered reticle source rectangle inside the raw video frame (accounting for object-cover and digital zoom).
export function computeReticleCrop(videoW, videoH, digitalZoom = 1, viewW = videoW, viewH = videoH, reticlePx = 250) {
  const vw = Math.max(1, Number(videoW) || 1);
  const vh = Math.max(1, Number(videoH) || 1);
  const cw = Math.max(1, Number(viewW) || vw);
  const ch = Math.max(1, Number(viewH) || vh);
  const zoom = Math.max(1, Number(digitalZoom) || 1);
  const coverScale = Math.max(cw / vw, ch / vh);
  const visibleW = cw / coverScale;
  const visibleH = ch / coverScale;
  const sideOnView = Math.min(reticlePx, cw * 0.78, ch * 0.78) * 1.12;
  const rawSide = sideOnView / (coverScale * zoom);
  const sw = Math.min(vw, visibleW, Math.max(64, rawSide));
  const sh = Math.min(vh, visibleH, Math.max(64, rawSide));
  const sx = Math.max(0, Math.round((vw - sw) / 2));
  const sy = Math.max(0, Math.round((vh - sh) / 2));
  const dw = Math.min(MAX_CROP_CANVAS, Math.max(256, Math.round(sw)));
  const dh = Math.min(MAX_CROP_CANVAS, Math.max(256, Math.round(sh)));
  return { sx, sy, sw: Math.round(sw), sh: Math.round(sh), dw, dh };
}

export default function QrScannerModal({ isOpen, onClose, onScanned, allowLoopbackOrigin = false }) {
  useLanguage();
  const [cameraState, setCameraState] = useState('starting'); // starting | scanning | unsupported | denied | error
  const [cameraMessage, setCameraMessage] = useState('');
  const [manualOpen, setManualOpen] = useState(false);
  const [manualText, setManualText] = useState('');
  const [manualError, setManualError] = useState('');
  const [zoomOptions, setZoomOptions] = useState(PREFERRED_ZOOMS);
  const [zoomLevel, setZoomLevel] = useState(1.8);
  const [hardwareZoom, setHardwareZoom] = useState(false);
  const [videoReady, setVideoReady] = useState(false);
  const videoRef = useRef(null);
  const fileRef = useRef(null);
  const streamRef = useRef(null);
  const trackRef = useRef(null);
  const cropCanvasRef = useRef(null);
  const zoomRef = useRef(1.8);
  const hwZoomRef = useRef(false);
  const rafRef = useRef(0);
  const detectedRef = useRef(false);
  const onScannedRef = useRef(onScanned);
  onScannedRef.current = onScanned;

  useLayer(isOpen, onClose);

  function stopCamera() {
    if (rafRef.current) {
      cancelAnimationFrame(rafRef.current);
      rafRef.current = 0;
    }
    trackRef.current = null;
    if (streamRef.current) {
      for (const track of streamRef.current.getTracks()) {
        try { track.stop(); } catch { /* ignore */ }
      }
      streamRef.current = null;
    }
    if (videoRef.current) {
      try { videoRef.current.srcObject = null; } catch { /* ignore */ }
    }
    setVideoReady(false);
  }

  function handleDecodedText(raw) {
    const parsed = parsePairingPayload(raw, { allowLoopbackOrigin });
    if (!parsed.ok) {
      setManualError(tr(parsed.error));
      return false;
    }
    detectedRef.current = true;
    stopCamera();
    onScannedRef.current?.(parsed);
    return true;
  }

  async function applyZoom(level) {
    const next = Number(level) || 1;
    zoomRef.current = next;
    setZoomLevel(next);
    const track = trackRef.current;
    if (hwZoomRef.current && track && typeof track.applyConstraints === 'function') {
      try {
        await track.applyConstraints({ advanced: [{ zoom: next }] });
      } catch {
        // Ignore transient camera constraint errors; reticle crop scan keeps zoom effective.
      }
    }
  }

  function detectCroppedReticle(detector, video) {
    const vw = video.videoWidth;
    const vh = video.videoHeight;
    if (!vw || !vh || typeof document === 'undefined') return null;
    if (!cropCanvasRef.current) cropCanvasRef.current = document.createElement('canvas');
    const canvas = cropCanvasRef.current;
    const rect = video.getBoundingClientRect?.();
    const viewW = rect?.width || window.innerWidth || vw;
    const viewH = rect?.height || window.innerHeight || vh;
    const effectiveDigitalZoom = hwZoomRef.current ? 1 : zoomRef.current;
    const crop = computeReticleCrop(vw, vh, effectiveDigitalZoom, viewW, viewH);
    if (canvas.width !== crop.dw) canvas.width = crop.dw;
    if (canvas.height !== crop.dh) canvas.height = crop.dh;
    const ctx = canvas.getContext('2d');
    if (!ctx) return null;
    ctx.drawImage(video, crop.sx, crop.sy, crop.sw, crop.sh, 0, 0, crop.dw, crop.dh);
    return detector.detect(canvas);
  }

  useEffect(() => {
    if (!isOpen) {
      stopCamera();
      return undefined;
    }
    let cancelled = false;
    detectedRef.current = false;
    setManualOpen(false);
    setManualError('');
    setManualText('');
    setCameraMessage('');
    setVideoReady(false);
    hwZoomRef.current = false;
    setHardwareZoom(false);
    zoomRef.current = 1.8;
    setZoomLevel(1.8);
    setZoomOptions(PREFERRED_ZOOMS);

    const hasMedia = typeof navigator !== 'undefined' && typeof navigator.mediaDevices?.getUserMedia === 'function';
    const hasBarcodeDetector = typeof window !== 'undefined' && typeof window.BarcodeDetector === 'function';

    if (!hasMedia) {
      setCameraState('unsupported');
      setCameraMessage(tr('Câmera indisponível neste navegador. Cole o link do QR Code ou use a câmera do celular.'));
      return () => stopCamera();
    }

    if (!hasBarcodeDetector) {
      setCameraState('unsupported');
      setCameraMessage(tr('Leitura automática de QR indisponível neste WebView. Aponte a câmera nativa do celular para o QR no PC ou cole o link abaixo.'));
      return () => stopCamera();
    }

    setCameraState('starting');
    let detector;
    try {
      detector = new window.BarcodeDetector({ formats: ['qr_code'] });
    } catch {
      setCameraState('unsupported');
      setCameraMessage(tr('Leitor de QR nativo indisponível. Cole o link do QR Code abaixo ou escaneie com a câmera do celular.'));
      return () => stopCamera();
    }

    navigator.mediaDevices.getUserMedia({
      video: {
        facingMode: { ideal: 'environment' },
        width: { ideal: 1920 },
        height: { ideal: 1080 },
      },
      audio: false,
    }).then(async (stream) => {
      if (cancelled) {
        for (const t of stream.getTracks()) t.stop();
        return;
      }
      streamRef.current = stream;
      const track = stream.getVideoTracks?.()[0] || null;
      trackRef.current = track;

      const caps = typeof track?.getCapabilities === 'function' ? track.getCapabilities() : null;
      if (caps?.focusMode?.includes?.('continuous') && typeof track?.applyConstraints === 'function') {
        try { await track.applyConstraints({ advanced: [{ focusMode: 'continuous' }] }); } catch { /* optional */ }
      }
      if (caps?.zoom && Number.isFinite(caps.zoom.min) && Number.isFinite(caps.zoom.max) && caps.zoom.max > caps.zoom.min) {
        const defaultZoom = chooseDefaultZoom(caps.zoom);
        hwZoomRef.current = true;
        setHardwareZoom(true);
        setZoomOptions(computeZoomOptions(caps.zoom));
        zoomRef.current = defaultZoom;
        setZoomLevel(defaultZoom);
        try { await track.applyConstraints({ advanced: [{ zoom: defaultZoom }] }); } catch { /* fallback to crop scan */ }
      }

      const video = videoRef.current;
      if (!video) return;
      video.srcObject = stream;
      try { await video.play(); } catch { /* autoplay fallback */ }
      if (cancelled) return;
      if (video.videoWidth > 0 && video.readyState >= 2) setVideoReady(true);
      setCameraState('scanning');

      let lastTick = 0;
      let busy = false;
      const scanFrame = async (ts) => {
        if (cancelled || detectedRef.current) return;
        if (!busy && ts - lastTick >= 180 && video.readyState >= 2) {
          lastTick = ts;
          busy = true;
          try {
            let barcodes = await detector.detect(video);
            if ((!barcodes || !barcodes.length) && !cancelled && !detectedRef.current) {
              barcodes = await detectCroppedReticle(detector, video);
            }
            if (!cancelled && !detectedRef.current && Array.isArray(barcodes)) {
              for (const b of barcodes) {
                if (b?.rawValue && handleDecodedText(b.rawValue)) return;
              }
            }
          } catch {
            // Frame decode errors are transient; keep scanning
          } finally {
            busy = false;
          }
        }
        if (!cancelled && !detectedRef.current) {
          rafRef.current = requestAnimationFrame(scanFrame);
        }
      };
      rafRef.current = requestAnimationFrame(scanFrame);
    }).catch((err) => {
      if (cancelled) return;
      const denied = err?.name === 'NotAllowedError' || err?.name === 'PermissionDeniedError';
      setCameraState(denied ? 'denied' : 'error');
      setCameraMessage(denied
        ? tr('Permissão da câmera negada. Autorize a câmera nas configurações ou cole o link do QR Code abaixo.')
        : tr('Não foi possível abrir a câmera. Cole o link do QR Code abaixo ou escaneie pela câmera do aparelho.'));
    });

    const onHidden = () => {
      if (document.visibilityState === 'hidden') stopCamera();
    };
    document.addEventListener('visibilitychange', onHidden);
    window.addEventListener('pagehide', stopCamera);
    return () => {
      cancelled = true;
      document.removeEventListener('visibilitychange', onHidden);
      window.removeEventListener('pagehide', stopCamera);
      stopCamera();
    };
  }, [isOpen, allowLoopbackOrigin]);

  async function scanImageFile(file) {
    setManualError('');
    if (!file) return;
    if (typeof window === 'undefined' || typeof window.BarcodeDetector !== 'function') {
      setManualError(tr('Leitura de QR em imagem indisponível neste aparelho. Cole o link do QR Code abaixo.'));
      return;
    }
    try {
      const detector = new window.BarcodeDetector({ formats: ['qr_code'] });
      const bitmap = await createImageBitmap(file);
      try {
        const codes = await detector.detect(bitmap);
        const match = codes?.find((c) => c?.rawValue);
        if (!match) {
          setManualError(tr('Nenhum QR Code encontrado nesta imagem.'));
          return;
        }
        handleDecodedText(match.rawValue);
      } finally {
        bitmap.close?.();
      }
    } catch {
      setManualError(tr('Não foi possível ler o QR Code desta imagem.'));
    }
  }

  function submitManual(e) {
    e.preventDefault();
    setManualError('');
    handleDecodedText(manualText);
  }

  if (!isOpen) return null;

  const isCameraActive = cameraState === 'starting' || cameraState === 'scanning';
  const canDetectImage = typeof window !== 'undefined' && typeof window.BarcodeDetector === 'function';
  const previewScale = !hardwareZoom && zoomLevel > 1 ? zoomLevel : 1;

  const modal = (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={tr('Escanear QR Code')}
      className="fixed inset-0 z-[90] flex flex-col bg-black"
    >
      {isCameraActive ? (
        <>
          {/* Fullscreen live camera viewfinder (hidden until live pixels arrive; transparent poster suppresses WebView's gray play icon) */}
          <div className="absolute inset-0 overflow-hidden bg-black">
            <video
              ref={videoRef}
              muted
              playsInline
              autoPlay
              controls={false}
              disablePictureInPicture
              poster={EMPTY_VIDEO_POSTER}
              onLoadedData={(e) => {
                if (e.currentTarget.videoWidth > 0) setVideoReady(true);
              }}
              onPlaying={(e) => {
                if (e.currentTarget.videoWidth > 0) setVideoReady(true);
              }}
              className="absolute inset-0 h-full w-full object-cover transition-opacity duration-150"
              style={{
                opacity: videoReady ? 1 : 0,
                ...(previewScale > 1 ? { transform: `scale(${previewScale})`, transformOrigin: 'center' } : {}),
              }}
            />
          </div>

          {/* Centered scan reticle with glowing Plum Wine corner brackets */}
          <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center">
            <div className="relative h-[min(250px,70vw)] w-[min(250px,70vw)] rounded-3xl shadow-[0_0_0_9999px_rgba(12,7,14,0.58)]">
              <span className="absolute -left-0.5 -top-0.5 h-8 w-8 rounded-tl-3xl border-l-[3.5px] border-t-[3.5px] border-accentPurpleLight shadow-[0_0_12px_rgba(230,146,196,0.65)]" />
              <span className="absolute -right-0.5 -top-0.5 h-8 w-8 rounded-tr-3xl border-r-[3.5px] border-t-[3.5px] border-accentPurpleLight shadow-[0_0_12px_rgba(230,146,196,0.65)]" />
              <span className="absolute -bottom-0.5 -left-0.5 h-8 w-8 rounded-bl-3xl border-b-[3.5px] border-l-[3.5px] border-accentPurpleLight shadow-[0_0_12px_rgba(230,146,196,0.65)]" />
              <span className="absolute -bottom-0.5 -right-0.5 h-8 w-8 rounded-br-3xl border-b-[3.5px] border-r-[3.5px] border-accentPurpleLight shadow-[0_0_12px_rgba(230,146,196,0.65)]" />
            </div>

            <div className="mt-5 inline-flex items-center gap-1.5 rounded-full bg-black/65 px-3.5 py-1.5 text-xs font-medium text-white/95 ring-1 ring-white/15">
              <Camera size={13} className="text-accentPurpleLight" />
              {cameraState === 'starting' ? tr('Abrindo câmera…') : tr('Aponte para o QR exibido no PC')}
            </div>

            {/* Hardware / digital crop zoom toggle pill */}
            <div className="pointer-events-auto mt-3 inline-flex items-center gap-1 rounded-full bg-black/65 p-1 ring-1 ring-white/15">
              <ZoomIn size={13} className="ml-2 mr-1 text-accentPurpleLight" aria-hidden="true" />
              {zoomOptions.map((z) => {
                const active = Math.abs(zoomLevel - z) < 0.05;
                return (
                  <button
                    key={z}
                    type="button"
                    onClick={() => applyZoom(z)}
                    aria-pressed={active}
                    className={`rounded-full px-3 py-1 text-xs font-semibold transition-colors ${active ? 'bg-accentPurple text-white' : 'text-white/80 hover:text-white'}`}
                  >
                    {Number.isInteger(z) ? `${z}×` : `${z.toFixed(1)}×`}
                  </button>
                );
              })}
            </div>
          </div>

          {/* Floating top bar */}
          <div
            className="pointer-events-none relative z-10 flex items-center justify-between px-4"
            style={{ paddingTop: 'calc(var(--sat) + 12px)' }}
          >
            <div className="pointer-events-auto flex items-center gap-2.5 rounded-full bg-black/60 px-3.5 py-2 ring-1 ring-white/15">
              <QrCode size={17} className="text-accentPurpleLight" />
              <span className="text-sm font-semibold text-white">{tr('Escanear QR Code')}</span>
            </div>
            <button
              type="button"
              onClick={onClose}
              aria-label={tr('Fechar')}
              className="pointer-events-auto flex h-11 w-11 items-center justify-center rounded-full bg-black/60 text-white ring-1 ring-white/15 active:scale-95"
            >
              <X size={20} />
            </button>
          </div>

          <div className="flex-1" />

          {/* Compact floating bottom bar */}
          <div
            className="relative z-10 px-4"
            style={{ paddingBottom: 'calc(var(--sab) + 16px)' }}
          >
            {manualOpen ? (
              <form
                onSubmit={submitManual}
                className="mx-auto max-w-md space-y-2.5 rounded-3xl border border-white/15 bg-[#1b1119]/95 p-4 shadow-2xl"
              >
                <div className="flex items-center justify-between">
                  <span className="text-xs font-semibold text-white/90">{tr('Ou cole o link / JSON de pareamento do PC')}</span>
                  <button
                    type="button"
                    onClick={() => { setManualOpen(false); setManualError(''); }}
                    className="rounded-full p-1 text-textMuted hover:text-white"
                    aria-label={tr('Fechar')}
                  >
                    <X size={16} />
                  </button>
                </div>
                <div className="flex gap-2">
                  <input
                    type="text"
                    value={manualText}
                    onChange={(e) => { setManualText(e.target.value); setManualError(''); }}
                    placeholder="http://192.168.1.10:3000/?pair=123456"
                    autoCapitalize="none"
                    autoCorrect="off"
                    spellCheck={false}
                    className="min-w-0 flex-1 rounded-xl bg-composer px-3 py-2.5 text-sm text-white outline-none"
                  />
                  <button
                    type="submit"
                    disabled={!manualText.trim()}
                    className="flex shrink-0 items-center gap-1.5 rounded-xl bg-accentPurple px-3.5 py-2 text-xs font-semibold text-white disabled:opacity-40"
                  >
                    <ClipboardPaste size={14} />
                    {tr('Ler')}
                  </button>
                </div>
                {manualError && (
                  <p role="alert" className="rounded-xl bg-red-500/15 px-3 py-2 text-xs text-red-200">{manualError}</p>
                )}
              </form>
            ) : (
              <div className="mx-auto flex max-w-sm items-center justify-center gap-2.5">
                {canDetectImage && (
                  <button
                    type="button"
                    onClick={() => fileRef.current?.click()}
                    className="inline-flex items-center gap-2 rounded-full bg-black/65 px-4 py-2.5 text-xs font-semibold text-white ring-1 ring-white/15 active:scale-95"
                  >
                    <ImageIcon size={15} className="text-accentPurpleLight" />
                    {tr('Ler QR de uma foto')}
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => setManualOpen(true)}
                  className="inline-flex items-center gap-2 rounded-full bg-black/65 px-4 py-2.5 text-xs font-semibold text-white ring-1 ring-white/15 active:scale-95"
                >
                  <ClipboardPaste size={15} className="text-accentPurpleLight" />
                  {tr('Colar código')}
                </button>
              </div>
            )}
            {manualError && !manualOpen && (
              <p role="alert" className="mx-auto mt-2 max-w-sm rounded-xl bg-red-500/80 px-3 py-2 text-center text-xs text-white">
                {manualError}
              </p>
            )}
          </div>
        </>
      ) : (
        <div
          className="flex flex-1 flex-col bg-bgDark px-5"
          style={{ paddingTop: 'calc(var(--sat) + 12px)', paddingBottom: 'calc(var(--sab) + 16px)' }}
        >
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2.5">
              <span className="flex h-10 w-10 items-center justify-center rounded-2xl bg-accentPurple/25 text-accentPurpleLight">
                <QrCode size={18} />
              </span>
              <div>
                <h3 className="text-base font-bold text-white">{tr('Escanear QR Code')}</h3>
                <p className="text-xs text-textMuted">{tr('Aponte para o QR exibido no PC')}</p>
              </div>
            </div>
            <button
              type="button"
              onClick={onClose}
              aria-label={tr('Fechar')}
              className="flex h-10 w-10 items-center justify-center rounded-full bg-white/10 text-textMuted hover:text-white"
            >
              <X size={18} />
            </button>
          </div>

          <div className="mx-auto flex w-full max-w-sm flex-1 flex-col justify-center space-y-4">
            <div className="flex items-start gap-2.5 rounded-2xl border border-amber-400/20 bg-amber-500/10 p-3.5 text-xs leading-relaxed text-amber-200">
              <AlertCircle size={16} className="mt-0.5 shrink-0 text-amber-300" />
              <span>{cameraMessage}</span>
            </div>

            <form onSubmit={submitManual} className="mc-bubble space-y-3 rounded-[24px] p-4">
              <label className="block text-xs text-textMuted">
                <span>{tr('Ou cole o link / JSON de pareamento do PC')}</span>
                <div className="mt-1.5 flex gap-2">
                  <input
                    type="text"
                    value={manualText}
                    onChange={(e) => { setManualText(e.target.value); setManualError(''); }}
                    placeholder="http://192.168.1.10:3000/?pair=123456"
                    autoCapitalize="none"
                    autoCorrect="off"
                    spellCheck={false}
                    className="min-w-0 flex-1 rounded-xl bg-composer px-3 py-2.5 text-sm text-white outline-none"
                  />
                  <button
                    type="submit"
                    disabled={!manualText.trim()}
                    className="flex shrink-0 items-center gap-1.5 rounded-xl bg-accentPurple px-3.5 py-2 text-xs font-semibold text-white disabled:opacity-40"
                  >
                    <ClipboardPaste size={14} />
                    {tr('Ler')}
                  </button>
                </div>
              </label>

              {canDetectImage && (
                <button
                  type="button"
                  onClick={() => fileRef.current?.click()}
                  className="inline-flex items-center gap-1.5 text-xs text-accentPurpleLight hover:underline"
                >
                  <ImageIcon size={13} />
                  {tr('Ler QR de uma foto')}
                </button>
              )}

              {manualError && (
                <p role="alert" className="rounded-xl bg-red-500/15 px-3 py-2 text-xs text-red-200">
                  {manualError}
                </p>
              )}
            </form>
          </div>
        </div>
      )}

      {canDetectImage && (
        <input
          ref={fileRef}
          type="file"
          accept="image/*"
          className="hidden"
          onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = '';
            if (file) scanImageFile(file);
          }}
        />
      )}
    </div>
  );

  return typeof document !== 'undefined' ? createPortal(modal, document.body) : modal;
}
