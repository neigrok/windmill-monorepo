// The consent screen of a tool's sign-in: who asks, a switch for each product it asks for, all of them on, and one Allow or
// Cancel, after which it follows the redirect the backend returns. The products left on are what Allow grants, written out as
// scope. It never touches a code, token or PKCE secret.

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Avatar, BrandWordmark, Icon, Switch } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { useAuth } from './AuthProvider.jsx';
import { useSignInDoor } from './SignInDoor.jsx';
import { fetchConsentClient, postDecision } from './OAuthClient.js';
import { askingTool, returnRegistered } from './askingTool.js';
import { rowsAsked, writtenScope } from './scopes.js';
import { joinLabels, productName } from '../products.js';
import { Group, Row } from '../settings/Section.jsx';
import { writeFailure } from '../settings/writeFailure.js';
import { t } from '../i18n/index.js';

const OPENS = { roadmap: t('shell.oauth.roadmapOpens'), gym: t('shell.oauth.gymOpens') };
const ACTS = { read: t('shell.oauth.read'), write: t('shell.oauth.change'), delete: t('shell.oauth.delete') };

// The OAuth params out of the hash's query; code_challenge, resource and state are echoed back
// untouched. `error` stands alone, the account server's name for a sign-in it refused.
function readParams() {
  const hash = window.location.hash;
  const q = hash.indexOf('?');
  const p = new URLSearchParams(q >= 0 ? hash.slice(q + 1) : '');
  return {
    clientId: p.get('client_id') ?? '',
    redirectUri: p.get('redirect_uri') ?? '',
    codeChallenge: p.get('code_challenge') ?? '',
    resource: p.get('resource') ?? '',
    scope: p.get('scope') ?? '',
    state: p.get('state') ?? '',
    error: p.get('error') ?? '',
  };
}

export function OAuthConsent() {
  const { user, status, signOut, refresh } = useAuth();
  const params = useMemo(readParams, []);
  const tool = useMemo(() => askingTool(params.redirectUri), [params]);

  const [verified, setVerified] = useState(false);
  const [failure, setFailure] = useState(null); // null | 'invalid_client' | 'invalid_redirect_uri' | 'expired' | 'unreachable'
  const [phase, setPhase] = useState('idle');    // idle | approving | denying
  const openSignInDoor = useSignInDoor();
  const pending = useRef(null);                  // a decision waiting on a re-auth

  const asked = useMemo(() => rowsAsked(params.scope), [params]);
  // The account server asks nobody here with one of these missing or with nothing to allow.
  const incomplete = !params.clientId || !params.redirectUri || !params.codeChallenge || asked.length === 0;
  const refused = params.error || (incomplete && 'malformed');
  const [turnedOff, setTurnedOff] = useState([]); // the products whose switch is off
  const granted = asked.filter(({ product }) => !turnedOff.includes(product));

  const signedIn = status === 'signed-in' && Boolean(user);

  // The answer may only go to an address this client registered; until that is known, nothing is asked.
  useEffect(() => {
    if (refused || !signedIn || verified || failure) return undefined;
    let cancelled = false;
    fetchConsentClient(params.clientId)
      .then((client) => {
        if (cancelled) return;
        if (!tool || !returnRegistered(client.redirect_uris ?? [], params.redirectUri)) { setFailure('invalid_redirect_uri'); return; }
        setVerified(true);
      })
      .catch((err) => { if (!cancelled) setFailure(err.code ?? 'unreachable'); });
    return () => { cancelled = true; };
  }, [refused, signedIn, verified, failure, tool, params.clientId, params.redirectUri]);

  const decide = useCallback(async (approve, rows) => {
    const tell = (outcome) => track('tool_consent_answered', { answer: approve ? 'allow' : 'cancel', products: productsLabel(rows), outcome });
    setPhase(approve ? 'approving' : 'denying');
    setFailure(null);
    try {
      const { redirect } = await postDecision({
        client_id: params.clientId,
        redirect_uri: params.redirectUri,
        code_challenge: params.codeChallenge,
        resource: params.resource,
        scope: writtenScope(rows),
        state: params.state,
        approve,
      });
      tell('sent');
      window.location.href = redirect;
    } catch (err) {
      setPhase('idle');
      tell(err.code === 'expired' ? 'expired' : writeFailure('account-tool-consent', err.status));
      if (err.code === 'unauthenticated') { pending.current = { approve, rows }; refresh(); openSignInDoor(); }
      else if (err.code === 'expired') setFailure('expired');
      else setFailure('unreachable');
    }
  }, [params, refresh]);

  // Replay a decision that was mid-flight when the session lapsed, once sign-in resolves.
  useEffect(() => {
    if (!signedIn) return;
    if (pending.current !== null) {
      const { approve, rows } = pending.current;
      pending.current = null;
      decide(approve, rows);
    }
  }, [signedIn, decide]);

  if (refused) return <Shell><FailureCard kind={refused} /></Shell>;
  if (status === 'loading') return <Shell><Loader /></Shell>;

  if (!signedIn) {
    return (
      <Shell>
        <GateCard onSignIn={openSignInDoor} />
      </Shell>
    );
  }

  if (failure) return <Shell><FailureCard kind={failure} onRetry={failure === 'unreachable' ? () => setFailure(null) : null} /></Shell>;
  if (!verified) return <Shell><Loader /></Shell>;
  if (phase === 'approving') return <Shell><ApprovedBloom tool={tool} /></Shell>;
  if (phase === 'denying') return <Shell><QuietReturn /></Shell>;

  return (
    <Shell>
      <ConsentCard
        user={user}
        tool={tool}
        asked={asked}
        granted={granted}
        onTurn={(product, on) => setTurnedOff((off) => (on ? off.filter((each) => each !== product) : [...off, product]))}
        onAllow={() => decide(true, granted)}
        onCancel={() => decide(false, granted)}
        onNotYou={signOut}
      />
    </Shell>
  );
}

export default OAuthConsent;

// Under the switches one paragraph says what allowing does as they stand, or why it cannot be pressed with none on.
function ConsentCard({ user, tool, asked, granted, onTurn, onAllow, onCancel, onNotYou }) {
  const name = user.name?.trim() || user.email;
  return (
    <Card>
      <BrandWordmark size={24} style={mark} />
      <h1 style={title}>{tool.onThisComputer ? t('shell.oauth.titleLocal') : t('shell.oauth.title', { client: tool.name })}</h1>

      <div style={acct}>
        <Avatar name={name} size={20} />
        <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{user.email}</span>
        <button type="button" onClick={onNotYou} style={notYou}>{t('shell.oauth.notYou')}</button>
      </div>

      <p style={{ ...quiet, margin: '8px 0 12px' }}>{t('shell.oauth.choose')}</p>
      <Group list>
        {asked.map((row) => (
          <li key={row.product}>
            <Row label={productName(row.product)} labelId={`consent-${row.product}`} description={OPENS[row.product]}
              control={<Switch checked={granted.includes(row)} labelledBy={`consent-${row.product}`} onChange={(on) => onTurn(row.product, on)} />} />
          </li>
        ))}
      </Group>
      <p id="consent-effect" role="status" style={effect}>{granted.length > 0 ? allowingLets(granted) : t('shell.oauth.noneOn')}</p>

      <div style={btnRow}>
        <button type="button" className="wm-oc-btn" onClick={onCancel}>{t('shell.common.cancel')}</button>
        <button type="button" className="wm-oc-btn wm-oc-btn--allow" disabled={granted.length === 0}
          aria-describedby="consent-effect" onClick={onAllow}>{t('shell.oauth.allow')}</button>
      </div>

      <p style={foot}>{t('shell.oauth.redirectNote', { host: tool.host })}</p>
    </Card>
  );
}

// A sentence for the products a tool may do the same in, so one unless it asked for less of one than of the other, then that
// a delete is for good where it may delete.
function allowingLets(rows) {
  const productsByLevels = new Map();
  for (const { product, levels } of rows) {
    const key = levels.join();
    productsByLevels.set(key, [...(productsByLevels.get(key) ?? []), productName(product)]);
  }

  const sentences = [...productsByLevels].map(([levels, products]) => t('shell.oauth.acts', {
    acts: joinLabels(levels.split(',').map((level) => ACTS[level])),
    products: joinLabels(products),
  }));
  if (rows.some(({ levels }) => levels.includes('delete'))) sentences.push(t('shell.oauth.deletesForGood'));
  return sentences.join(' ');
}

// The products of an answer as its event names them.
function productsLabel(rows) {
  if (rows.length > 1) return 'both';
  return rows[0]?.product ?? 'none';
}

function ApprovedBloom({ tool }) {
  return (
    <Card>
      <div style={{ display: 'flex', justifyContent: 'center', margin: '10px 0 4px' }}>
        <span className="wm-oc-check wm-oc-wake">
          <Icon name="check" size={20} color="var(--color-success)" strokeWidth={2} />
        </span>
      </div>
      <h1 style={{ ...title, textAlign: 'center' }}>{t('shell.oauth.connected')}</h1>
      <p style={{ ...quiet, textAlign: 'center', marginTop: 4 }}>{t('shell.oauth.returning', { client: tool.name })}</p>
    </Card>
  );
}

function QuietReturn() {
  return (
    <Card>
      <h1 style={{ ...title, textAlign: 'center', marginTop: 8 }}>{t('shell.oauth.noChanges')}</h1>
      <p style={{ ...quiet, textAlign: 'center', marginTop: 4 }}>{t('shell.oauth.takingBack')}</p>
    </Card>
  );
}

function GateCard({ onSignIn }) {
  return (
    <Card>
      <BrandWordmark size={24} style={mark} />
      <h1 style={title}>{t('shell.oauth.gateTitle')}</h1>
      <p style={{ ...quiet, marginTop: 6 }}>{t('shell.oauth.gateBody')}</p>
      <div style={btnRow}>
        <button type="button" className="wm-oc-btn wm-oc-btn--allow" onClick={onSignIn} style={{ flex: 1 }}>{t('shell.auth.signIn')}</button>
      </div>
    </Card>
  );
}

const FAILURES = {
  malformed: {
    title: t('shell.oauth.malformedTitle'),
    body: t('shell.oauth.malformedBody'),
  },
  invalid_client: {
    title: t('shell.oauth.unknownClientTitle'),
    body: t('shell.oauth.unknownClientBody'),
  },
  invalid_redirect_uri: {
    title: t('shell.oauth.badRedirectTitle'),
    body: t('shell.oauth.badRedirectBody'),
  },
  expired: {
    title: t('shell.oauth.expiredTitle'),
    body: t('shell.oauth.expiredBody'),
  },
  unreachable: {
    title: t('shell.oauth.unreachableTitle'),
    body: t('shell.oauth.unreachableBody'),
    brick: true,
  },
};

function FailureCard({ kind, onRetry }) {
  const f = FAILURES[kind] ?? FAILURES.malformed;
  return (
    <Card>
      <BrandWordmark size={24} style={mark} />
      <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
        {f.brick && <Icon name="wifi" size={18} color="var(--text-secondary)" />}
        <h1 style={title}>{f.title}</h1>
      </div>
      <p style={{ ...quiet, marginTop: 8 }}>{f.body}</p>
      <div style={btnRow}>
        {onRetry && <button type="button" className="wm-oc-btn wm-oc-btn--allow" onClick={onRetry} style={{ flex: 1 }}>{t('shell.common.tryAgain')}</button>}
        {!onRetry && <a href="#/" className="wm-oc-btn" style={{ flex: 1, textDecoration: 'none' }}>{t('shell.oauth.backToWindmill')}</a>}
      </div>
    </Card>
  );
}

function Loader() {
  return (
    <Card>
      <BrandWordmark size={24} style={mark} />
      <p role="status" style={quiet}>{t('shell.oauth.preparing')}</p>
    </Card>
  );
}

function Shell({ children }) {
  return (
    <main className="wm-oc-shell">
      <style>{CONSENT_CSS}</style>
      {children}
    </main>
  );
}

function Card({ children }) {
  return <div className="wm-oc-card">{children}</div>;
}

const mark = { fontSize: 'var(--text-sm)', fontWeight: 600, color: 'var(--text-secondary)' };

const title = { fontFamily: 'var(--font-text)', fontSize: '24px', fontWeight: 500, lineHeight: 1.35, letterSpacing: '-0.02em', margin: '16px 0 0', overflowWrap: 'anywhere' };

const acct = {
  display: 'flex',
  alignItems: 'center',
  gap: 8,
  fontSize: 'var(--text-xs)',
  color: 'var(--text-secondary)',
  margin: '4px 0 0',
};

const notYou = {
  marginLeft: 'auto',
  flexShrink: 0,
  border: 'none',
  borderRadius: 'var(--radius-mark)',
  background: 'none',
  minHeight: 44,
  padding: '0 4px',
  cursor: 'pointer',
  fontFamily: 'inherit',
  fontSize: 'var(--text-xs)',
  fontWeight: 500,
  color: 'var(--text-link)',
};

const quiet = { fontSize: '13px', lineHeight: 1.65, color: 'var(--text-secondary)', margin: '20px 0 0' };

// Two lines stand even where it says one, so turning a switch does not move the card.
const effect = { fontSize: 'var(--text-sm)', lineHeight: 'var(--leading-sm)', minHeight: 'calc(2 * var(--leading-sm))', textWrap: 'pretty', color: 'var(--text-primary)', margin: '16px 0 0' };

const btnRow = { display: 'flex', gap: 12, marginTop: 24 };

const foot = { fontSize: 'var(--text-xs)', color: 'var(--text-secondary)', lineHeight: 1.6, textAlign: 'center', margin: '16px 0 0', overflowWrap: 'anywhere' };

const CONSENT_CSS = `
  .wm-oc-shell { position:fixed; inset:0; display:flex; overflow-y:auto; box-sizing:border-box;
    padding:32px 16px; background:var(--surface-canvas); font-family:var(--font-text); color:var(--text-primary); }
  .wm-oc-card { width:440px; max-width:100%; flex:none; box-sizing:border-box; margin:auto;
    padding:32px; background:var(--surface-card); border:1px solid var(--border-subtle);
    border-radius:var(--radius-frame); box-shadow:var(--shadow-sm); }
  .wm-oc-check { display:inline-flex; align-items:center; justify-content:center; width:44px; height:44px;
    border-radius:50%; background:var(--color-success-bg); }
  .wm-oc-wake { animation:wm-oc-wake 480ms var(--ease-soft) 1; }
  @keyframes wm-oc-wake { 0% { transform:scale(.82); opacity:0; } 55% { transform:scale(1.04); opacity:1; } 100% { transform:scale(1); } }
  .wm-oc-btn { flex:1; display:inline-flex; align-items:center; justify-content:center; cursor:pointer;
    min-height:44px; box-sizing:border-box; font-family:var(--font-text); font-size:var(--text-sm); font-weight:500;
    padding:12px 16px; border-radius:var(--radius-pill); border:1px solid var(--border-subtle);
    background:transparent; color:var(--text-primary);
    transition:background var(--duration-fast) var(--ease-standard); }
  .wm-oc-btn:hover { background:var(--surface-hover); }
  .wm-oc-btn--allow { border-color:transparent; background:var(--color-brand); color:var(--text-on-accent); }
  .wm-oc-btn--allow:hover { background:var(--color-brand-hover); }
  .wm-oc-btn--allow:active { background:var(--color-brand-active); }
  .wm-oc-btn--allow:disabled { background:var(--neutral-200); color:var(--text-tertiary); cursor:not-allowed; }
  .wm-oc-shell :is(button,a):focus-visible { outline:2px solid var(--color-brand); outline-offset:4px; }
  @media (max-width:480px) {
    .wm-oc-shell { padding:16px; }
    .wm-oc-card { padding:24px; }
  }
  @media (prefers-reduced-motion:reduce) {
    .wm-oc-btn { transition:none; }
    @keyframes wm-oc-wake { 0% { opacity:0; } 100% { opacity:1; } }
  }
`;
