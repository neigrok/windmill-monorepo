import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { t } from '../i18n/index.js';
import { wrapTab } from './dialogFocus.js';

// The gate's one rule: the end of the body has been reached when what is left below the fold is
// within a couple of pixels — a fractional scrollTop never lands exactly on the last pixel.
export function scrolledToEnd({ scrollTop, scrollHeight, clientHeight }, slack = 2) {
  return scrollHeight - scrollTop - clientHeight <= slack;
}

export function useDialogFocus({ open, cardRef, onClose, preserveOutsideFocus = false, recoverFocus = false }) {
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const openerRef = useRef(null);
  const wasOpen = useRef(false);
  if (open && !wasOpen.current) openerRef.current = document.activeElement;
  wasOpen.current = open;

  useEffect(() => {
    if (!open) return undefined;
    const card = cardRef.current;
    if (card && !card.contains(document.activeElement)) card.focus();
    const onKeyDown = (event) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      onCloseRef.current?.();
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      const opener = openerRef.current;
      if (!wasOpen.current) openerRef.current = null;
      if (preserveOutsideFocus) {
        const active = document.activeElement;
        if (active !== document.body && active?.isConnected && !card?.contains(active) && !active.closest('[inert]')) return;
        if (!opener?.isConnected || opener.closest('[inert]')) return;
      }
      opener?.focus?.();
    };
  }, [open, cardRef, preserveOutsideFocus]);

  useEffect(() => {
    if (recoverFocus && open && document.activeElement === document.body) cardRef.current?.focus();
  });

  return useCallback((event) => {
    if (!open) return;
    wrapTab(event, cardRef.current);
  }, [open, cardRef]);
}

// `footer` is a node, or a function of `{ seen }` for a footer that must know whether the body has
// been read to its end. With `gate="scrolled"` `seen` starts false, turns true once the body is
// scrolled to its end or fits without scrolling, and drops back to false only if the body grows past
// the height that was seen — scrolling back up never re-locks it. Without the gate `seen` is true. `role` is
// `alertdialog` for a question about what is lost.
export function Dialog({ open, onClose, title, labelledBy, header, children, footer, className, closeButtonSize = 28, width = 420, gate = null, padding = 'var(--space-8)', preserveOutsideFocus = false, focusableBody = false, role = 'dialog' }) {
  const cardRef = useRef(null);
  const bodyRef = useRef(null);
  const contentRef = useRef(null);
  const [closeHover, setCloseHover] = useState(false);
  const [bodyOverflows, setBodyOverflows] = useState(false);
  const gated = gate === 'scrolled';
  const [seen, setSeen] = useState(!gated);
  const seenHeight = useRef(null);
  const titleId = useId();
  const onKeyDown = useDialogFocus({ open, cardRef, onClose, preserveOutsideFocus, recoverFocus: true });

  const measure = useCallback(() => {
    const body = bodyRef.current;
    if (!body) return;
    if (focusableBody) setBodyOverflows(body.scrollHeight > body.clientHeight);
    if (!gated) return;
    if (scrolledToEnd(body)) {
      seenHeight.current = body.scrollHeight;
      setSeen(true);
      return;
    }
    if (seenHeight.current != null && body.scrollHeight > seenHeight.current + 2) setSeen(false);
  }, [focusableBody, gated]);

  // Both the gate and keyboard access follow the body and content as their size changes.
  useEffect(() => {
    if (!open || (!gated && !focusableBody)) return undefined;
    measure();
    const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
    // A window resize can arrive before layout; observe the body and content when available.
    if (!observer) window.addEventListener('resize', measure);
    if (observer && bodyRef.current) observer.observe(bodyRef.current);
    if (observer && contentRef.current) observer.observe(contentRef.current);
    return () => {
      window.removeEventListener('resize', measure);
      observer?.disconnect();
      if (gated) {
        seenHeight.current = null;
        setSeen(false);
      }
      setBodyOverflows(false);
    };
  }, [open, gated, focusableBody, measure]);

  if (!open) return null;
  return (
    <div
      onClick={onClose}
      style={{
        position: 'fixed',
        inset: 0,
        background: 'var(--surface-overlay)',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        zIndex: 100,
        animation: 'wm-fade-in-up var(--duration-fast) var(--ease-soft)',
      }}
    >
      <div
        ref={cardRef}
        className={className}
        role={role}
        aria-modal="true"
        aria-labelledby={labelledBy ?? (title ? titleId : undefined)}
        tabIndex={-1}
        onKeyDown={onKeyDown}
        onClick={(e) => e.stopPropagation()}
        style={{
          position: 'relative',
          width: width,
          maxWidth: '90vw',
          maxHeight: '90vh',
          display: 'flex',
          flexDirection: 'column',     // the body scrolls, header/close/footer stay pinned
          background: 'var(--surface-card)',
          borderRadius: 'var(--radius-frame)',
          boxShadow: 'var(--shadow-lg)',
          padding,
          outline: 'none',
          animation: 'wm-pop-in var(--duration-base) var(--ease-soft)',
        }}
      >
        {onClose && (
          <button
            type="button"
            aria-label={t('ds.dialog.close')}
            onClick={onClose}
            onMouseEnter={() => setCloseHover(true)}
            onMouseLeave={() => setCloseHover(false)}
            style={{
              position: 'absolute',
              top: closeButtonSize === 28 ? 'var(--space-4)' : `calc(var(--space-4) - ${(closeButtonSize - 28) / 2}px)`,
              right: closeButtonSize === 28 ? 'var(--space-4)' : `calc(var(--space-4) - ${(closeButtonSize - 28) / 2}px)`,
              width: closeButtonSize,
              height: closeButtonSize,
              display: 'inline-flex',
              alignItems: 'center',
              justifyContent: 'center',
              border: 'none',
              borderRadius: 'var(--radius-pill)',
              cursor: 'pointer',
              background: closeHover ? 'var(--surface-hover)' : 'transparent',
              color: closeHover ? 'var(--text-primary)' : 'var(--text-tertiary)',
              transition: 'background var(--duration-fast) var(--ease-standard), color var(--duration-fast) var(--ease-standard)',
            }}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round"><path d="M6 6l12 12M18 6L6 18" /></svg>
          </button>
        )}
        {title && (
          <div id={titleId} style={{ fontFamily: 'var(--font-text)', fontWeight: 700, fontSize: 'var(--text-xl)', marginBottom: 12, paddingRight: 28 }}>
            {title}
          </div>
        )}
        {header}
        {/* Scrolling makes this a clip box on BOTH axes (CSS computes the paired overflow-x up
            from `visible` to `auto`), and a field paints its focus ring outside its own box. The
            card's padding is borrowed back here so the clip edge lands on the card wall. */}
        <div
          ref={bodyRef}
          role={focusableBody ? 'region' : undefined}
          aria-labelledby={focusableBody ? labelledBy ?? (title ? titleId : undefined) : undefined}
          tabIndex={focusableBody && bodyOverflows ? 0 : -1}
          onScroll={gated ? measure : undefined}
          style={{ fontFamily: 'var(--font-text)', fontSize: 'var(--text-base)', color: 'var(--text-secondary)', flex: '1 1 auto', minHeight: 0, overflowY: 'auto', margin: `calc(-1 * var(--space-1)) calc(-1 * ${padding})`, padding: `var(--space-1) ${padding}` }}
        >
          <div ref={contentRef}>{children}</div>
        </div>
        {footer && (
          <div style={{ marginTop: 24, display: 'flex', justifyContent: 'flex-end', gap: 10 }}>
            {typeof footer === 'function' ? footer({ seen }) : footer}
          </div>
        )}
      </div>
    </div>
  );
}
