// The one sign-in door. Surfaces ask for it (useSignInDoor) and lend it their skin
// (useSignInDoorHost); the modal is portalled into the innermost lent host.

import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { SignInDialog } from './SignInDialog.jsx';
import { requestMagicLink } from './AuthClient.js';
import { pageAiServices } from '../../platform/ai-services/aiServices.js';
import { API_BASE } from '../apiBase.js';
import { useAuth } from './AuthProvider.jsx';
import { t } from '../i18n/entry/index.js';
import { readNavigation, subscribeNavigation, replaceLocation } from '../navigation.js';
import { track } from '../../telemetry/beacon.js';
import { captureError } from '../../telemetry/sentry.js';

const SIGN_IN_PARAM = 'signin';

// The door's first words for a sign-in the server bounced back refused, by the `?signin` value it came with; any other
// value opens the door as it always opens.
function bouncedReason(value) {
  switch (value) {
    case 'account-erasing':
      return { title: t('shell.signIn.erasingTitle'), line: t('shell.signIn.erasingLine') };
    case 'google_failed':
      return { title: t('shell.signIn.googleFailedTitle'), line: t('shell.signIn.googleFailedLine') };
    default:
      return null;
  }
}

export const DoorContext = createContext(null);

// open() shows the door, open({ resume }) reopens it on its wait panel, open({ onSent }) tells the
// caller a link went out, open({ onDismissed }) tells it the person closed the door without signing in, and
// open({ reason: { title, line } }) opens it in the caller's words, saying first why it asks.
export function useSignInDoor() {
  return useContext(DoorContext).open;
}

// Put this ref on the element carrying your data-theme/data-brand and the modal renders inside it.
export function useSignInDoorHost() {
  const { lendHost } = useContext(DoorContext);
  const lent = useRef(null);
  return useCallback((element) => {
    if (lent.current) lendHost(lent.current, false);
    lent.current = element;
    if (element) lendHost(element, true);
  }, [lendHost]);
}

export function SignInDoorProvider({ aiServices = pageAiServices(API_BASE), children }) {
  const { status, endOwedSessions } = useAuth();
  const [request, setRequest] = useState(null); // null while shut; { resume, onSent, onDismissed, reason } while open
  const [hosts, setHosts] = useState([]);
  const [urlAsked, setUrlAsked] = useState(null); // null, or { reason } once `?signin` asked for the door

  const open = useCallback((options = {}) => {
    setRequest({ resume: options.resume ?? null, onSent: options.onSent ?? null, onDismissed: options.onDismissed ?? null,
      reason: options.reason ?? null });
  }, []);

  const lendHost = useCallback((element, lending) => {
    setHosts((current) => (lending ? [...current, element] : current.filter((held) => held !== element)));
  }, []);

  // `?signin` is stripped from the URL the moment it is read, so a refresh does not reopen the door.
  useEffect(() => {
    const claim = () => {
      const url = new URL(readNavigation().href);
      if (!url.searchParams.has(SIGN_IN_PARAM)) return;
      const reason = bouncedReason(url.searchParams.get(SIGN_IN_PARAM));
      url.searchParams.delete(SIGN_IN_PARAM);
      replaceLocation(url.toString());
      setUrlAsked({ reason });
    };
    claim();
    return subscribeNavigation(claim);
  }, []);

  useEffect(() => {
    if (!urlAsked || status === 'loading') return;
    setUrlAsked(null);
    if (status !== 'signed-in') open({ reason: urlAsked.reason });
  }, [urlAsked, status, open]);

  useEffect(() => {
    if (status === 'signed-in') setRequest(null);
  }, [status]);

  // Each link asked for tells one `sign_in_link`; a refusal the door words is told alone, any other failure is reported too.
  const send = useCallback(async (email) => {
    let result;
    try { result = await requestMagicLink(email); }
    catch (error) {
      if (['invalid_email', 'rate_limited'].includes(error?.code)) {
        track('sign_in_link', { outcome: 'refused', reason: error.code });
        throw error;
      }
      const reason = !error?.status ? 'network' : error.status >= 500 ? 'server' : 'request';
      track('sign_in_link', { outcome: 'failed', reason });
      captureError('auth', 'auth-magic-link', '', '/auth', { reason });
      throw error;
    }
    track('sign_in_link', { outcome: 'sent' });
    request?.onSent?.(); // only on a link that actually went out
    return result;
  }, [request]);

  // Continue with Google tells one `sign_in_google` as the browser leaves for Google's consent, a top-level navigation and
  // not a fetch, since the OAuth redirect must leave the SPA; Google's answer comes back as a new page. Every session an
  // earlier sign-out still owes its end is ended first, so no end is on its way as that page's cookie arrives.
  const google = useCallback(async () => {
    track('sign_in_google', { outcome: 'started' });
    aiServices.signInStarts();
    await endOwedSessions();
    window.location.href = `${API_BASE}/v1/auth/google/start`;
  }, [aiServices, endOwedSessions]);

  // With several skinned surfaces mounted, the door belongs to the innermost.
  const host = useMemo(
    () => hosts.reduce((inner, element) => (inner && !inner.contains(element) ? inner : element), null),
    [hosts],
  );

  const value = useMemo(() => ({ open, lendHost }), [open, lendHost]);

  return (
    <DoorContext.Provider value={value}>
      {children}
      {request && createPortal(
        <SignInDialog open resume={request.resume} reason={request.reason} onClose={() => { request.onDismissed?.(); setRequest(null); }} onSend={send} onGoogle={google} />,
        host ?? document.body,
      )}
    </DoorContext.Provider>
  );
}

export default SignInDoorProvider;
