// The /app shell: a room switcher, the account seat, and the active room. data-brand and
// data-theme are stamped together — palettes.css keys a room's ground on the pair.

import React, { Suspense, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { CloudOff } from 'lucide-react';
import { BrandMark, Button, Menu, Tooltip } from '../../design-system';
import { PageFrame } from '../PageFrame.jsx';
import { useOfferedAccountRows } from '../ProductSessions.jsx';
import { PRODUCTS } from '../products.js';
import { useAuth } from '../auth/AuthProvider.jsx';
import { AccountSeat } from '../auth/AccountSeat.jsx';
import { useSignInDoor, useSignInDoorHost } from '../auth/SignInDoor.jsx';
import { useAppearance } from '../useAppearance.js';
import { paintBrowserChrome, restoreBrowserChrome } from '../appearance.js';
import { ShellHome } from './ShellHome.jsx';
import './chrome.css';
import { navigate } from '../navigation.js';
import { useRoomStatus } from '../roomStatus.js';
import { useRoomActions } from '../roomActions.js';
import { t } from '../i18n/app/index.js';

const STATUS_TOOLTIP_HOLD = 4000;

// The room's verbs before the seat: each an icon with its words as a tooltip, the labelled one a button with its words; under
// 760 one ⋯ holds them all, the labelled first, as a phone reads its menu top down.
function RoomActions({ actions }) {
  return (
    <div className="wm-head-actions">
      <div className="wm-head-actions-wide">
        {actions.map(({ id, label, icon: ActionIcon, labelled, onSelect }) => (labelled
          ? <Button key={id} variant="secondary" size="sm" icon={<ActionIcon size={16} aria-hidden="true" />} onClick={onSelect}>{label}</Button>
          : <Tooltip key={id} label={label} side="bottom">
            <button type="button" className="wm-head-action" aria-label={label} onClick={onSelect}><ActionIcon size={16} aria-hidden="true" /></button>
          </Tooltip>))}
      </div>
      <div className="wm-head-actions-narrow">
        <Menu label={t('shell.chrome.roomActions')} items={[...actions].sort((a, b) => Number(b.labelled) - Number(a.labelled))
          .map(({ label, icon: ActionIcon, onSelect }) => ({ label, run: onSelect, icon: <ActionIcon size={16} aria-hidden="true" /> }))} />
      </div>
    </div>
  );
}

function RoomStatus({ status }) {
  const line = status?.line ?? '';
  const [announcement, setAnnouncement] = useState('');
  const [tooltipLine, setTooltipLine] = useState(null);
  const tooltip = Boolean(line) && tooltipLine === line;
  // The live region commits empty before its first announcement.
  useEffect(() => setAnnouncement(line), [line]);
  const root = useRef(null);
  useEffect(() => {
    if (!tooltip) {
      if (tooltipLine !== null) setTooltipLine(null);
      return;
    }
    const timer = setTimeout(() => setTooltipLine(null), STATUS_TOOLTIP_HOLD);
    const dismiss = (event) => {
      if (!root.current?.contains(event.target)) setTooltipLine(null);
    };
    const escape = (event) => {
      if (event.key === 'Escape') setTooltipLine(null);
    };
    document.addEventListener('pointerdown', dismiss);
    document.addEventListener('keydown', escape);
    return () => {
      clearTimeout(timer);
      document.removeEventListener('pointerdown', dismiss);
      document.removeEventListener('keydown', escape);
    };
  }, [tooltip, tooltipLine]);

  const icon = status?.icon === 'offline' ? <CloudOff size={16} aria-hidden="true" /> : null;
  return (
    <div ref={root} className={`wm-room-status${status?.narrow ? ` wm-room-status--${status.narrow}` : ''}`}>
      <span className="wm-room-status-announcement" role="status" aria-live="polite" aria-atomic="true">{announcement}</span>
      <span className="wm-room-status-full" aria-hidden="true">{line}</span>
      <span className="wm-room-status-compact" aria-hidden="true">{icon}{status?.short ?? line}</span>
      {status?.narrow === 'icon' && <span className="wm-room-status-narrow">
        <Tooltip label={line} side="bottom" align="end" open={tooltip}>
          <button
            type="button"
            className="wm-room-status-tap"
            aria-label={line}
            onClick={() => setTooltipLine(tooltip ? null : line)}
          >{icon}</button>
        </Tooltip>
      </span>}
    </div>
  );
}

function RoomLink({ href, label, active }) {
  const onClick = (e) => {
    if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    navigate(href);
  };
  return (
    <a className="wm-switch-btn" href={href} title={href} data-label={label} aria-current={active ? 'page' : undefined} onClick={onClick}>
      <span>{label}</span>
    </a>
  );
}

const HOME_SCOPE = { theme: null, brand: 'clay' };

function resolveRoom(pathname, neutral, roomProduct) {
  if (neutral) return { kind: 'neutral', scope: HOME_SCOPE, neutral };
  if (roomProduct) return { kind: 'product', scope: roomProduct.shell.scope, product: roomProduct };
  const path = pathname.replace(/\/+$/, '') || '/';
  if (path === '/app') return { kind: 'home', scope: HOME_SCOPE };
  const product = PRODUCTS.find((p) => p.shell && (path === p.shell.room || path.startsWith(`${p.shell.room}/`)));
  if (product && product.shell.status === 'open') {
    return { kind: 'product', scope: product.shell.scope, product };
  }
  if (product) return { kind: 'redirect', scope: HOME_SCOPE, redirect: { href: product.shell.landingHref, external: true } };
  return { kind: 'home', scope: HOME_SCOPE, redirect: { href: '/app', external: false } };
}

// A fallback may not itself suspend and the Ghost is a lazy handle, so it gets its own boundary.
function RoomFallback({ Ghost = null }) {
  const ground = <div className="wm-room-fallback" aria-hidden="true" />;
  if (!Ghost) return ground;
  return <Suspense fallback={ground}><Ghost /></Suspense>;
}

function RoomContent({ room, location }) {
  const { roomChanging } = useAuth();
  if (roomChanging) return <RoomFallback />;
  if (room.kind === 'redirect') return null;
  if (room.kind === 'home') return <ShellHome />;
  if (room.kind === 'neutral') {
    const { Component, props } = room.neutral;
    return <Suspense fallback={<RoomFallback />}><Component {...(props ?? {})} /></Suspense>;
  }
  const { product } = room;
  const spot = { hash: location.hash, pathname: location.pathname, search: location.search };
  // A bare room URL mounts the product at its own home, never written to the URL.
  const match = product.render(spot) ?? product.render({ ...spot, hash: product.home() });
  if (!match) return null;
  const { Component, props } = match;
  return <Suspense fallback={<RoomFallback Ghost={product.shell.Ghost} />}><Component {...props} /></Suspense>;
}

export function Shell({ location, acceptedPathname = location.pathname, neutral = null, roomProduct = null }) {
  const { user, status, signOut } = useAuth();
  const openSignInDoor = useSignInDoor();
  const lendDoorSkin = useSignInDoorHost();
  const { resolved: appearance } = useAppearance();
  const roomStatus = useRoomStatus();
  const roomActions = useRoomActions();
  const offered = useOfferedAccountRows();
  const room = resolveRoom(location.pathname, neutral, roomProduct);
  const redirect = room.redirect ?? null;
  const theme = room.scope.theme ?? appearance;
  const sharedShell = Boolean(room.product?.shell.sharedShell);

  // Attributes, then the browser's chrome: scripts/appBoot.js emits the rule that paints the ground
  // off data-wm-boot, and the address bar is told that ground on every room or theme change.
  useLayoutEffect(() => {
    const html = document.documentElement;
    html.setAttribute('data-wm-boot', 'app');
    html.setAttribute('data-brand', room.scope.brand);
    html.setAttribute('data-theme', theme);
    paintBrowserChrome(theme);
  }, [room.scope.brand, theme]);

  // Handed back on unmount only: a room switch must not pass through an unstamped frame.
  useLayoutEffect(() => () => {
    const html = document.documentElement;
    html.removeAttribute('data-wm-boot');
    html.removeAttribute('data-brand');
    html.removeAttribute('data-theme');
    html.style.removeProperty('--wm-boot-ground');
    restoreBrowserChrome();
  }, []);

  useEffect(() => {
    if (!redirect) return;
    if (redirect.external) { window.location.replace(redirect.href); return; }
    navigate(redirect.href, { replace: true });
  }, [redirect?.href, redirect?.external]);

  return (
    <PageFrame className="wm-shell" ref={lendDoorSkin} data-brand={room.scope.brand} data-theme={theme} contentClassName="wm-room" header={<>
      <header className={`wm-head${sharedShell ? ' wm-head--shared' : ''}${roomStatus ? ' wm-head--status' : ''}${roomActions.length ? ' wm-head--actions' : ''}`}>
        <a className="wm-head-mark" href="/" title="Windmill" aria-label={t('shell.chrome.homeMark')}><BrandMark size={30} /></a>
        <nav className="wm-switch" aria-label={t('shell.chrome.rooms')}>
          <RoomLink href="/app" label={t('shell.chrome.home')} active={room.kind === 'home' && !redirect} />
          {PRODUCTS.filter((p) => p.shell?.status === 'open').map((p) => (
            <RoomLink key={p.id} href={p.shell.room} label={p.label} active={room.product?.id === p.id} />
          ))}
        </nav>
        {roomStatus && <RoomStatus status={roomStatus.status} />}
        {roomActions.length > 0 && <RoomActions actions={roomActions} />}
        {/* The seat is always clay; both scope attributes ride together, keyed on the pair. */}
        <div className="wm-head-seat" data-brand="clay" data-theme={theme}>
          {(roomStatus || sharedShell) && status === 'ghost' ? (
            <button type="button" className="wm-head-sign-in" onClick={openSignInDoor}>{t('shell.auth.signIn')}</button>
          ) : (
            <AccountSeat
              user={user}
              status={status}
              size={30}
              display="avatar"
              onSignIn={openSignInDoor}
              onSettings={() => navigate('/app/settings')}
              onConnect={() => navigate('/app/connect')}
              onSignOut={signOut}
              offered={offered}
            />
          )}
        </div>
      </header></>}>
      <main className="wm-room-content">
        {/* A room mounted before a legacy door's upgrade lands mounts again on the path the navigation accepts, so
            nothing it read from the navigation as it mounted predates the path the Shell renders. */}
        <RoomContent key={acceptedPathname} room={room} location={location} />
      </main>
    </PageFrame>
  );
}

export default Shell;
