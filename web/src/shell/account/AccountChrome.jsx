// The way back out of the account pages, /settings and /connect: one link and the Escape key that does the same; and a card
// to stand an account section in, which only gym's settings section's browser test draws.

import React from 'react';
import { ArrowLeft } from 'lucide-react';
import { useAuth } from '../auth/AuthProvider.jsx';
import { Avatar, BrandWordmark } from '../../design-system';
import { previousLocation, returnToPreviousLocation } from '../navigation.js';
import { t } from '../i18n/settings/index.js';
import './account.css';

// Escape goes back one history step, or to /app from a direct load, unless focus is in a field that takes it or something
// else handled it first.
export function useEscapeBack() {
  React.useEffect(() => {
    const onKey = (event) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return;
      const element = document.activeElement;
      if (element?.isContentEditable || element?.tagName === 'TEXTAREA' || element?.tagName === 'SELECT') return;
      if (element?.tagName === 'INPUT' && !['radio', 'checkbox', 'button', 'submit', 'reset'].includes(element.type)) return;
      event.preventDefault();
      returnToPreviousLocation();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
}

// The link a page's head or rail leads with: where Escape goes too, its key beside it where a keyboard is likely.
export function BackLink({ role }) {
  return (
    <a className="wm-back" href={previousLocation() ?? '/app'} title={t('shell.account.backTitle')} role={role} onClick={(event) => {
      if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      returnToPreviousLocation();
    }}>
      <ArrowLeft size={16} aria-hidden="true" />
      <span>{t('shell.account.back')}</span>
      <kbd aria-hidden="true">{t('shell.account.escapeKey')}</kbd>
    </a>
  );
}

// The shell supplies identity chrome; both modes retain the same return action.
export function AccountChrome({ width = 460, bare = false, children }) {
  const { user, status } = useAuth();
  const signedIn = status === 'signed-in' && Boolean(user);
  const name = signedIn ? (user.name?.trim() || user.email) : '';
  useEscapeBack();

  const content = (
    <div style={{ ...card, width, ...(bare ? inRoom : null) }}>
      <div style={head}>
        <BackLink />
        {!bare && <>
          <BrandWordmark size={22} style={mark} />
          {signedIn && <Avatar name={name} size={22} />}
        </>}
      </div>
      {children}
    </div>
  );
  if (bare) return content;
  return <div style={shell}>{content}</div>;
}

export default AccountChrome;

const shell = {
  position: 'fixed', inset: 0, display: 'flex', justifyContent: 'center', overflow: 'auto',
  padding: 'var(--space-4)',
  background: 'var(--surface-canvas)', fontFamily: 'var(--font-text)', color: 'var(--text-primary)',
};
const card = {
  maxWidth: '100%', boxSizing: 'border-box', margin: 'auto', background: 'var(--surface-card)',
  border: '1px solid var(--border-subtle)', borderRadius: 'var(--radius-frame)', boxShadow: 'var(--shadow-lg)',
  padding: '18px 20px 18px',
};
// In the app's room, whose every child fills it, the card fills the screen and grows with a page taller than it.
const inRoom = { flex: '1 0 auto' };
const head = { display: 'flex', alignItems: 'center', gap: 8, marginBottom: 6 };
const mark = { fontSize: '14px', fontWeight: 800, marginLeft: 'auto' };
