// Presentational: the caller passes user/status and the handlers. Appearance is the one thing the seat reads for
// itself — a device preference, so the row shows signed out too — unless `appearance` is false: a
// landing chooses it in the nav's own toggle instead. The pop-up is a plain popover: the identity,
// the Appearance radiogroup, then the one menu of rows.

import React, { useEffect, useId, useRef, useState } from 'react';
import { Avatar, SegmentedControl } from '../../design-system';
import { useAppearance } from '../useAppearance.js';
import { t } from '../i18n/entry/index.js';

const SEAT_CSS = `
  @keyframes wm-seat-wake { 0% { transform: scale(1); } 45% { transform: scale(1.02); } 100% { transform: scale(1); } }
`;

const prefersReducedMotion = () =>
  typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;

// `mine` — { label, count, onSelect } — is the row back to a visitor's own work; omit it for no row. `offered` are the rows
// product sessions offer a member, each `{ label, count, onSelect }` and read as the label and its count; choosing one
// hands focus to the seat first, so what it opens returns focus there.
// `display` is how the seat itself is drawn: the member's `avatar`, the neutral `glyph` signed in too, or the `label` word.
export function AccountSeat({ user, status, size = 36, onSignIn, onSignOut, onSettings, onConnect, mine, offered = [], footer, appearance = true, display = 'avatar' }) {
  const [open, setOpen] = useState(false);
  const [pressed, setPressed] = useState(false);
  const [woke, setWoke] = useState(false);
  const rootRef = useRef(null);
  const seatRef = useRef(null);
  const popoverId = useId();
  const prevStatus = useRef(status);

  const reduced = prefersReducedMotion();
  const signedIn = status === 'signed-in' && Boolean(user);
  const name = signedIn ? (user.name?.trim() || user.email) : '';

  // The avatar wakes on a live ghost→signed-in flip.
  useEffect(() => {
    const woken = prevStatus.current === 'ghost' && status === 'signed-in';
    prevStatus.current = status;
    if (!woken) return undefined;
    setWoke(true);
    const settle = setTimeout(() => setWoke(false), 520);
    return () => clearTimeout(settle);
  }, [status]);

  // Escape and a press outside both close the pop-up and hand focus back to the seat.
  useEffect(() => {
    if (!open) return undefined;
    const dismiss = () => { setOpen(false); seatRef.current?.focus(); };
    const onDown = (e) => { if (!rootRef.current?.contains(e.target)) dismiss(); };
    const onKey = (event) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      dismiss();
    };
    document.addEventListener('pointerdown', onDown);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', onDown);
      document.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const choose = (handler) => { setOpen(false); handler?.(); };
  const hand = (handler) => { setOpen(false); seatRef.current?.focus(); handler(); };

  const crossfade = `opacity ${reduced ? 'var(--duration-fast)' : 'var(--duration-slow)'} var(--ease-soft)`;

  return (
    <div ref={rootRef} className="wm-account-seat" style={{ position: 'relative', display: 'inline-flex' }}>
      <style>{SEAT_CSS}</style>

      <button
        ref={seatRef}
        type="button"
        aria-expanded={open}
        aria-controls={open ? popoverId : undefined}
        aria-label={signedIn ? t('shell.account.seatNamed', { name }) : t('shell.account.label')}
        onClick={() => setOpen((v) => !v)}
        onPointerDown={() => setPressed(true)}
        onPointerUp={() => setPressed(false)}
        onPointerLeave={() => setPressed(false)}
        onPointerCancel={() => setPressed(false)}
        style={{
          position: 'relative',
          width: display === 'label' ? 'auto' : size,
          height: display === 'label' ? 40 : size,
          minWidth: display === 'label' ? undefined : 'var(--wm-account-seat-target-size, auto)',
          minHeight: display === 'label' ? undefined : 'var(--wm-account-seat-target-size, auto)',
          padding: 0,
          border: 'none',
          borderRadius: 'var(--radius-pill)',
          background: 'transparent',
          cursor: 'pointer',
          transform: `scale(${pressed ? 0.94 : 1})`,
          transition: 'transform var(--duration-fast) var(--ease-standard)',
        }}
      >
        {display === 'label' ? <span style={{ color: 'var(--text-primary)', font: '500 13px/18px var(--font-text)' }}>{t('shell.account.label')}</span> : <>
        <span
          style={{
            position: 'absolute',
            inset: 0,
            width: size,
            height: size,
            margin: 'auto',
            display: 'inline-flex',
            alignItems: 'center',
            justifyContent: 'center',
            borderRadius: '50%',
            background: 'var(--surface-card)',
            border: '1px solid var(--border-subtle)',
            boxShadow: 'var(--shadow-xs)',
            color: 'var(--text-tertiary)',
            opacity: signedIn && display !== 'glyph' ? 0 : 1,
            transition: crossfade,
          }}
        >
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round">
            <circle cx="12" cy="8.5" r="3.8" />
            <path d="M4.5 20c0-4 3.4-6.4 7.5-6.4S19.5 16 19.5 20" />
          </svg>
        </span>

        {user && display !== 'glyph' && (
          <span
            style={{
              position: 'absolute',
              inset: 0,
              width: size,
              height: size,
              margin: 'auto',
              display: 'inline-flex',
              opacity: signedIn ? 1 : 0,
              transition: crossfade,
              animation: woke && !reduced ? 'wm-seat-wake var(--duration-slow) var(--ease-soft)' : 'none',
            }}
          >
            <Avatar name={name} size={size} />
          </span>
        )}
        </>}
      </button>

      {open && (
        <div
          id={popoverId}
          style={{
            position: 'absolute',
            top: display === 'label' ? 'calc(100% + 8px)' : `calc(50% + ${size / 2}px + 8px)`,
            right: 0,
            width: 'min(272px, calc(100vw - 24px))',
            boxSizing: 'border-box',
            padding: 6,
            background: 'var(--surface-card)',
            border: '1px solid var(--border-subtle)',
            borderRadius: 'var(--radius-surface)',
            boxShadow: 'var(--shadow-lg)',
            zIndex: 40,
            fontFamily: 'var(--font-text)',
            fontSize: 'var(--text-sm)',
            animation: reduced ? 'none' : 'wm-fade-in-up var(--duration-fast) var(--ease-soft)',
          }}
        >
          {signedIn ? (
            <>
              <div style={{ display: 'flex', alignItems: 'center', gap: 10, padding: '8px 10px 10px', borderBottom: '1px solid var(--border-subtle)', marginBottom: 4 }}>
                <Avatar name={name} size={28} />
                <div style={{ flex: 1, minWidth: 0 }}>
                  {user.name?.trim() && (
                    <div style={{ fontWeight: 500, color: 'var(--text-primary)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                      {user.name.trim()}
                    </div>
                  )}
                  <div style={{ fontSize: 'var(--text-xs)', color: 'var(--text-tertiary)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                    {user.email}
                  </div>
                </div>
              </div>
              {appearance && <AppearanceRow />}
              <div role="menu" aria-label={t('shell.account.label')}>
                {mine && <MenuRow label={mine.label} detail={mine.count != null ? String(mine.count) : null} onSelect={() => choose(mine.onSelect)} />}
                {offered.map((row, index) => <OfferedRow key={index} row={row} onSelect={() => hand(row.onSelect)} />)}
                {onConnect && <MenuRow label={t('shell.connect.title')} onSelect={() => choose(onConnect)} />}
                <MenuRow label={t('shell.account.settings')} onSelect={() => choose(onSettings)} />
                <MenuRow label={t('shell.auth.signOut')} onSelect={() => choose(onSignOut)} />
              </div>
              {footer && (
                <div style={{ padding: '8px 10px 4px', marginTop: 4, borderTop: '1px solid var(--border-subtle)', fontSize: 'var(--text-xs)', lineHeight: 1.4, color: 'var(--text-tertiary)' }}>
                  {footer}
                </div>
              )}
            </>
          ) : (
            <>
              {appearance && <AppearanceRow />}
              <div role="menu" aria-label={t('shell.account.label')}>
                <MenuRow label={t('shell.auth.signIn')} onSelect={() => choose(onSignIn)} />
                {onSettings && <MenuRow label={t('shell.account.settings')} onSelect={() => choose(onSettings)} />}
              </div>
            </>
          )}
        </div>
      )}
    </div>
  );
}

const APPEARANCE_OPTIONS = [
  { value: 'light', label: t('shell.appearance.light'), icon: 'sun' },
  { value: 'dark', label: t('shell.appearance.dark'), icon: 'moon' },
  { value: 'system', label: t('shell.appearance.system'), icon: 'monitor' },
];

function AppearanceRow() {
  const { choice, set } = useAppearance();
  const labelId = useId();
  return (
    <div style={{ padding: '8px 10px 10px', marginBottom: 4, borderBottom: '1px solid var(--border-subtle)' }}>
      <div id={labelId} style={{ fontSize: 'var(--text-xs)', fontWeight: 500, color: 'var(--text-tertiary)', marginBottom: 6 }}>{t('shell.appearance.label')}</div>
      <SegmentedControl labelledBy={labelId} options={APPEARANCE_OPTIONS} value={choice} onChange={set} />
    </div>
  );
}

// A row a product session offers, in its one visual form: a menu row reading the label and its count.
function OfferedRow({ row, onSelect }) {
  return <MenuRow label={t('shell.account.offered', { label: row.label, count: String(row.count) })} onSelect={onSelect} />;
}

function MenuRow({ label, detail = null, onSelect }) {
  return (
    <button
      type="button"
      role="menuitem"
      onClick={onSelect}
      onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--surface-hover)'; }}
      onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
      style={{
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        gap: 12,
        width: '100%',
        padding: '8px 10px',
        border: 'none',
        borderRadius: 'calc(var(--radius-surface) - 7px)',
        background: 'transparent',
        color: 'var(--text-primary)',
        fontFamily: 'inherit',
        fontSize: 'var(--text-sm)',
        fontWeight: 400,
        textAlign: 'left',
        cursor: 'pointer',
      }}
    >
      {label}
      {detail != null && (
        <span style={{ fontFamily: 'var(--font-text)', fontVariantNumeric: 'tabular-nums', fontSize: 'var(--text-xs)', color: 'var(--text-tertiary)' }}>{detail}</span>
      )}
    </button>
  );
}

export default AccountSeat;
