import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Check, Copy, Globe, Link, Lock, X } from 'lucide-react';
import { Dialog, Button } from '../../../design-system';
import { wrapTab } from '../../../design-system/feedback/dialogFocus.js';
import { AuthError } from '../../../shell/auth/AuthClient.js';
import { setVisibility } from '../persistence/TreeRegistry.js';
import { reportUnexpectedFailure } from '../reportFailure.js';
import { track } from '../../../telemetry/beacon.js';
import { t } from '../i18n/index.js';
import './share-dialog.css';

// A roadmap's public address, or null for one with no id yet; a step's link adds its `?step=` to this.
export function treeShareUrl(treeId) {
  return treeId && treeId !== 'new' ? `${window.location.origin}/t/${treeId}` : null;
}

// Why a visibility change failed: the dialog's words for no answer or no session, else the server's own sentence.
function refusalReason(failure, act) {
  if (!(failure instanceof AuthError)) return failure?.message || act;
  if (failure.status === 0) return t('roadmap.share.unreachable');
  if (failure.status === 401) return t('roadmap.share.signInToChangeVisibility');
  return (failure.said ?? t('roadmap.share.visibilityFailed')) || act;
}

// `subtrees` says the roadmap's steps own subtrees, which whoever reads it reads too; `title` names it.
// `writeVisibility` writes the roadmap's visibility: the server's route, or the device's copy where the room reads it.
// `anchor` is the control Share was chosen from: with one it is a popover under that control, with none a dialog.
export function ShareDialog({ open, onClose, anchor = null, treeId, visibility, mine, title = '', subtrees = false, onStanceChange, writeVisibility = setVisibility }) {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState('');
  const [error, setError] = useState('');
  const pending = useRef(false);
  const mounted = useRef(false);
  const urlRef = useRef(null);
  const shareUrl = treeShareUrl(treeId);
  const reachable = visibility === 'public';
  const publish = mine && !reachable;
  // Who reads the roadmap, as publishing it or its standing says: a roadmap whose steps own subtrees takes them with it.
  const roadmap = title.trim() || t('roadmap.common.untitled');
  const readers = subtrees ? {
    publishing: t('roadmap.share.publishingWithSubtrees', { roadmap }),
    public: t('roadmap.share.publicWithSubtrees', { roadmap }),
  } : {
    publishing: t('roadmap.share.publishing'),
    public: t('roadmap.share.public'),
  };
  const said = publish ? readers.publishing : reachable ? readers.public : t('roadmap.share.private');
  const shareLabel = busy ? t('roadmap.share.wait') : publish ? t('roadmap.share.publishAndCopy') : t('roadmap.share.copyLink');

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  useEffect(() => {
    setMessage('');
    setError('');
  }, [open, treeId]);

  async function handleShare() {
    if (pending.current || !shareUrl || (!mine && !reachable)) return;
    pending.current = true;
    setBusy(true);
    setError('');
    setMessage('');
    try {
      if (publish) {
        await writeVisibility(treeId, 'public');
        track('roadmap_verb', { verb: 'share', step: 'publish', outcome: 'ok' });
        if (!mounted.current) return;
        onStanceChange?.('public');
      }
    } catch (failure) {
      track('roadmap_verb', { verb: 'share', step: 'publish', outcome: 'failed' });
      reportUnexpectedFailure('roadmap-share', failure);
      if (!mounted.current) return;
      setError(t('roadmap.share.tryAgain', { reason: refusalReason(failure, t('roadmap.share.publishFailed')) }));
      pending.current = false;
      setBusy(false);
      return;
    }
    try {
      await navigator.clipboard.writeText(shareUrl);
      if (!mounted.current) return;
      track('link_copy', {});
      setMessage(t('roadmap.share.copied'));
    } catch {
      track('roadmap_verb', { verb: 'share', step: 'copy', outcome: 'failed' });
      if (!mounted.current) return;
      urlRef.current?.select();
      setError(t('roadmap.share.copyFailed'));
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  async function handleMakePrivate() {
    if (pending.current || !mine || !shareUrl) return;
    pending.current = true;
    setBusy(true);
    setMessage('');
    setError('');
    try {
      await writeVisibility(treeId, 'private');
      track('roadmap_verb', { verb: 'share', step: 'private', outcome: 'ok' });
      if (!mounted.current) return;
      onStanceChange?.('private');
      setMessage(t('roadmap.share.madePrivate'));
    } catch (failure) {
      track('roadmap_verb', { verb: 'share', step: 'private', outcome: 'failed' });
      reportUnexpectedFailure('roadmap-share', failure);
      if (!mounted.current) return;
      setError(t('roadmap.share.tryAgain', { reason: refusalReason(failure, t('roadmap.share.makePrivateFailed')) }));
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  if (anchor) {
    if (!open) return null;
    // A busy act stays where focus is and says it waits; only a visitor's private roadmap leaves nothing to press.
    return (
      <SharePopover anchor={anchor} onClose={busy ? null : onClose} widened={Boolean(shareUrl) && reachable}>
        {!shareUrl ? <p className="st-share-said">{t('roadmap.share.noLink')}</p> : <>
          <p className="st-share-said">{said}</p>
          {reachable && (
            <label className="st-share-link">
              <Link size={16} aria-hidden />
              <input ref={urlRef} readOnly value={shareUrl} onFocus={(event) => event.target.select()} aria-label={t('roadmap.share.linkLabel')} />
            </label>
          )}
          <div className="st-share-acts">
            <button type="button" className={`st-share-act st-share-act--ink${publish ? ' st-share-act--lead' : ''}`}
              disabled={!mine && !reachable} aria-disabled={busy || undefined} aria-busy={busy || undefined} onClick={handleShare}>
              {publish ? <Globe size={16} aria-hidden /> : <Copy size={14} aria-hidden />}
              {shareLabel}
            </button>
            {mine && reachable && (
              <button type="button" className="st-share-act" aria-disabled={busy || undefined} onClick={handleMakePrivate}>
                <Lock size={14} aria-hidden />
                {t('roadmap.share.makePrivate')}
              </button>
            )}
            <p role="status" className="st-share-status">{message && <><Check size={14} aria-hidden />{message}</>}</p>
          </div>
          {error && <p role="alert" className="st-share-error">{error}</p>}
        </>}
      </SharePopover>
    );
  }

  return (
    <Dialog open={open} onClose={busy ? undefined : onClose} title={t('roadmap.share.title')} width={640} footer={null} preserveOutsideFocus>
      {!shareUrl ? <p>{t('roadmap.share.noLink')}</p> : (
        <div>
          <p>{said}</p>
          {reachable && (
            <input
              ref={urlRef}
              readOnly
              value={shareUrl}
              onFocus={(event) => event.target.select()}
              aria-label={t('roadmap.share.linkLabel')}
              style={{ width: '100%', boxSizing: 'border-box', padding: '10px 14px', marginBottom: 12,
                borderRadius: 'var(--radius-surface)', border: '1.5px solid var(--border-default)',
                background: 'var(--surface-card)', color: 'var(--text-secondary)',
                fontFamily: 'var(--font-text)', fontVariantNumeric: 'tabular-nums', fontSize: 'var(--text-base)' }}
            />
          )}
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 12 }}>
            <Button variant="secondary" disabled={busy || (!mine && !reachable)} onClick={handleShare}>{shareLabel}</Button>
            {mine && reachable && <Button variant="ghost" disabled={busy} onClick={handleMakePrivate}>{t('roadmap.share.makePrivate')}</Button>}
          </div>
          {message && <p role="status">{message}</p>}
          {error && <p role="alert">{error}</p>}
        </div>
      )}
    </Dialog>
  );
}

// The popover hangs 6px under its anchor, flush with the anchor's right edge and held 16px inside the window, above the
// room in the page's own layer. It holds the keyboard as a dialog does: focus starts on its first button, Tab goes round
// it, and the room's keys wait while it stands (`aria-modal`). Escape, its × and a press outside it close it, and focus
// goes back to the anchor unless that press took it somewhere; a press on the anchor itself closes it and opens nothing.
// With no `onClose`, while a write is on its way, it holds: Escape, the × and a press outside or on the anchor do nothing.
// It closes when its anchor stops being drawn, as a narrowing head folds its icon away, unless it holds.
function SharePopover({ anchor, onClose, widened, children }) {
  const box = useRef(null);
  const titleId = useId();
  const close = useRef(onClose);
  close.current = onClose;
  const held = onClose === null;

  useLayoutEffect(() => {
    // Held for a write while its anchor folds away, it keeps its height and stands at the window's top right, where the
    // narrow head's ⋯ is; once the write has answered, the next fold closes it.
    const place = () => {
      const drawn = anchor.getClientRects().length > 0;
      if (!drawn && close.current) {
        close.current();
        return;
      }
      const popover = box.current;
      const width = popover.offsetWidth;
      const edge = window.innerWidth - 16 - width;
      if (!drawn) {
        popover.style.left = `${Math.max(16, edge)}px`;
        return;
      }
      const under = anchor.getBoundingClientRect();
      popover.style.top = `${under.bottom + 6}px`;
      popover.style.left = `${Math.max(16, Math.min(under.right - width, edge))}px`;
    };
    place();
    window.addEventListener('resize', place);
    window.addEventListener('scroll', place, true);
    return () => {
      window.removeEventListener('resize', place);
      window.removeEventListener('scroll', place, true);
    };
  }, [anchor, widened]);

  useLayoutEffect(() => {
    box.current.querySelector('button')?.focus();
    const outside = (event) => !box.current?.contains(event.target) && !anchor.contains(event.target);
    // While it holds, a press outside lands nowhere, so focus and the room stay as they were.
    const swallow = (event) => {
      if (close.current || !outside(event)) return;
      event.preventDefault();
      event.stopPropagation();
    };
    const press = (event) => {
      if (!outside(event)) return;
      if (close.current) close.current();
      else swallow(event);
    };
    const key = (event) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return;
      event.preventDefault();
      event.stopPropagation();
      close.current?.();
    };
    const again = (event) => {
      event.preventDefault();
      event.stopPropagation();
      close.current?.();
    };
    document.addEventListener('pointerdown', press, true);
    document.addEventListener('mousedown', swallow, true);
    document.addEventListener('click', swallow, true);
    document.addEventListener('keydown', key, true);
    anchor.addEventListener('click', again);
    return () => {
      document.removeEventListener('pointerdown', press, true);
      document.removeEventListener('mousedown', swallow, true);
      document.removeEventListener('click', swallow, true);
      document.removeEventListener('keydown', key, true);
      anchor.removeEventListener('click', again);
      requestAnimationFrame(() => {
        const held = document.activeElement;
        if (held && held !== document.body && held.isConnected) return;
        if (anchor.isConnected && !anchor.closest('[inert]')) anchor.focus();
      });
    };
  }, [anchor]);

  useEffect(() => {
    if (document.activeElement === document.body) box.current?.focus();
  });

  return createPortal(
    <div ref={box} role="dialog" aria-modal="true" aria-labelledby={titleId} tabIndex={-1}
      className={`st-share-popover${widened ? ' st-share-popover--link' : ''}`} onKeyDown={(event) => wrapTab(event, box.current)}>
      <div className="st-share-head">
        <h2 id={titleId} className="st-share-title">{t('roadmap.share.title')}</h2>
        <button type="button" className="st-share-close" aria-label={t('roadmap.common.close')} aria-disabled={held || undefined} onClick={() => close.current?.()}>
          <X size={16} aria-hidden />
        </button>
      </div>
      {children}
    </div>,
    document.body,
  );
}
