import React, { useEffect, useRef, useState } from 'react';
import { Camera, QrCode, X, ClipboardPaste, Image as ImageIcon, AlertCircle } from 'lucide-react';
import { tr, useLanguage } from '../i18n.js';
import { useLayer } from '../nav.js';
import { parsePairingPayload } from '../hosting-pairing.js';

export default function QrScannerModal({ isOpen, onClose, onScanned, allowLoopbackOrigin = false }) {
  useLanguage();
  const [cameraState, setCameraState] = useState('starting'); // starting | scanning | unsupported | denied | error
  const [cameraMessage, setCameraMessage] = useState('');
  const [manualText, setManualText] = useState('');
  const [manualError, setManualError] = useState('');
  const videoRef = useRef(null);
  const fileRef = useRef(null);
  const streamRef = useRef(null);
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
    if (streamRef.current) {
      for (const track of streamRef.current.getTracks()) {
        try { track.stop(); } catch { /* ignore */ }
      }
      streamRef.current = null;
    }
    if (videoRef.current) {
      try { videoRef.current.srcObject = null; } catch { /* ignore */ }
    }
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

  useEffect(() => {
    if (!isOpen) {
      stopCamera();
      return undefined;
    }
    let cancelled = false;
    detectedRef.current = false;
    setManualError('');
    setManualText('');
    setCameraMessage('');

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
      video: { facingMode: { ideal: 'environment' }, width: { ideal: 1280 }, height: { ideal: 720 } },
      audio: false,
    }).then(async (stream) => {
      if (cancelled) {
        for (const t of stream.getTracks()) t.stop();
        return;
      }
      streamRef.current = stream;
      const video = videoRef.current;
      if (!video) return;
      video.srcObject = stream;
      try { await video.play(); } catch { /* autoplay fallback */ }
      if (cancelled) return;
      setCameraState('scanning');

      let lastTick = 0;
      let busy = false;
      const scanFrame = async (ts) => {
        if (cancelled || detectedRef.current) return;
        if (!busy && ts - lastTick >= 220 && video.readyState >= 2) {
          lastTick = ts;
          busy = true;
          try {
            const barcodes = await detector.detect(video);
            if (!cancelled && !detectedRef.current && Array.isArray(barcodes)) {
              for (const b of barcodes) {
                if (b?.rawValue) {
                  if (handleDecodedText(b.rawValue)) return;
                }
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
    return () => {
      cancelled = true;
      document.removeEventListener('visibilitychange', onHidden);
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

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-md"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={tr('Escanear QR Code')}
        className="mc-bubble w-full max-w-sm space-y-4 rounded-[28px] border border-white/15 bg-cardDark/95 p-5 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2.5">
            <span className="flex h-9 w-9 items-center justify-center rounded-2xl bg-accentPurple/25 text-accentPurpleLight">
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
            className="flex h-9 w-9 items-center justify-center rounded-full bg-white/5 text-textMuted hover:text-white"
          >
            <X size={18} />
          </button>
        </div>

        {(cameraState === 'starting' || cameraState === 'scanning') ? (
          <div className="relative overflow-hidden rounded-2xl border border-white/15 bg-black aspect-square">
            <video
              ref={videoRef}
              muted
              playsInline
              autoPlay
              className="h-full w-full object-cover"
            />
            <div className="pointer-events-none absolute inset-0 flex items-center justify-center">
              <div className="h-48 w-48 rounded-2xl border-2 border-accentPurpleLight/90 shadow-[0_0_0_9999px_rgba(16,11,16,0.45)]" />
            </div>
            <div className="pointer-events-none absolute bottom-3 inset-x-3 text-center">
              <span className="inline-flex items-center gap-1.5 rounded-full bg-black/70 px-3 py-1 text-[11px] font-medium text-white/90">
                <Camera size={12} />
                {cameraState === 'starting' ? tr('Abrindo câmera…') : tr('Procurando QR Code…')}
              </span>
            </div>
          </div>
        ) : (
          <div className="flex items-start gap-2.5 rounded-2xl border border-amber-400/20 bg-amber-500/10 p-3 text-xs leading-relaxed text-amber-200">
            <AlertCircle size={16} className="mt-0.5 shrink-0 text-amber-300" />
            <span>{cameraMessage}</span>
          </div>
        )}

        <form onSubmit={submitManual} className="space-y-2.5 border-t border-white/10 pt-3">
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

          {typeof window !== 'undefined' && typeof window.BarcodeDetector === 'function' && (
            <div className="flex justify-end">
              <button
                type="button"
                onClick={() => fileRef.current?.click()}
                className="inline-flex items-center gap-1.5 text-xs text-accentPurpleLight hover:underline"
              >
                <ImageIcon size={13} />
                {tr('Ler QR de uma foto')}
              </button>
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
            </div>
          )}

          {manualError && (
            <p role="alert" className="rounded-xl bg-red-500/15 px-3 py-2 text-xs text-red-200">
              {manualError}
            </p>
          )}
        </form>
      </div>
    </div>
  );
}
