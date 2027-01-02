import React, { useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';
import { Check, ChevronLeft } from 'lucide-react';
import { tr, useLanguage } from '../i18n.js';
import { useLayer } from '../nav.js';

// Full-screen distraction-free centered notepad for editing Personalização & Persona text.
export default function FullscreenNotepadModal({ open, title, value, onChange, placeholder, maxLength, onDone }) {
  useLanguage();
  useLayer(!!open, onDone);
  const textRef = useRef(null);

  useEffect(() => {
    if (!open) return undefined;
    const t = textRef.current;
    if (t) {
      t.focus({ preventScroll: true });
      try {
        const len = t.value.length;
        t.setSelectionRange(len, len);
      } catch { /* ignore */ }
    }
    const onKey = (e) => {
      if (e.key === 'Escape') onDone?.();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onDone]);

  if (!open) return null;

  const modal = (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={title}
      className="mc-editor mc-notepad-modal fixed inset-0 z-[95] flex flex-col bg-bgDark"
      style={{
        paddingTop: 'calc(var(--sat) + 8px)',
        paddingBottom: 'calc(var(--sab) + 12px)',
      }}
      onPointerDown={(e) => e.stopPropagation()}
      onTouchStart={(e) => e.stopPropagation()}
    >
      <header className="mx-auto flex w-full max-w-[760px] shrink-0 items-center justify-between gap-3 px-4 pb-3">
        <button
          type="button"
          onClick={onDone}
          aria-label={tr('Voltar')}
          className="mc-glass-pill flex h-10 w-10 shrink-0 items-center justify-center rounded-full"
        >
          <ChevronLeft size={20} />
        </button>
        <div className="min-w-0 flex-1 text-center">
          <h2 className="truncate text-[15px] font-semibold text-white">{title}</h2>
          <p className="text-[11px] text-textMuted tabular-nums">
            {String(value || '').length.toLocaleString()} {tr('car.')}
          </p>
        </div>
        <button
          type="button"
          onClick={onDone}
          className="mc-bubble mc-glass-accent inline-flex h-10 shrink-0 items-center gap-1.5 rounded-full px-4 text-[13.5px] font-semibold text-white"
        >
          <Check size={16} />
          <span>{tr('Concluir')}</span>
        </button>
      </header>

      <div className="mx-auto flex min-h-0 w-full max-w-[760px] flex-1 px-4">
        <textarea
          ref={textRef}
          autoFocus
          value={value}
          maxLength={maxLength}
          placeholder={placeholder}
          onChange={(e) => onChange?.(e.target.value)}
          spellCheck={true}
          autoCorrect="on"
          autoCapitalize="sentences"
          aria-label={title}
          className="h-full min-h-0 w-full flex-1 resize-none overflow-y-auto rounded-[24px] border border-white/10 bg-black/25 px-5 py-4 text-[16px] leading-relaxed text-white outline-none placeholder:text-textMuted focus:border-accentPurpleLight/40"
        />
      </div>
    </div>
  );

  return typeof document !== 'undefined' && document.body ? createPortal(modal, document.body) : modal;
}
