// AI & connections: the account's one AI allowance meter, the AI services Coach, Talk and Echoes use, then the tools that
// reach the account, connected through sign-in or holding a key, each revoked on its own. Where this Windmill runs no AI the
// meter is absent, never $0. Signed out over the browser's own copy, the section holds the AI services alone.

import React, { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { MessagesSquare, Mic, Quote } from 'lucide-react';
import { Switch } from '../../design-system';
import { aiServicesOf } from '../../platform/ai-services/aiServices.js';
import { track } from '../../telemetry/beacon.js';
import { API_BASE } from '../apiBase.js';
import { useAuth } from '../auth/AuthProvider.jsx';
import { fetchAllowance } from '../billing/allowance.js';
import { useEntitlements } from '../billing/EntitlementsProvider.jsx';
import { ALLOWANCE_USE } from '../products.js';
import { ApiKeys } from './ApiKeys.jsx';
import { ConnectedTools } from './ConnectedTools.jsx';
import { ExternalLink, Group, GroupLabel, RetryButton, Row, Section, Value } from './Section.jsx';
import { formatMoney, shortDayMonth, storeDisplayName } from './format.js';
import { t } from '../i18n/settings/index.js';

export function AiSection() {
  const allowance = useAllowance();
  const { subscription = null } = useEntitlements();
  const retryingStore = subscription?.governing?.state === 'grace' ? subscription.governing.store : null;
  return (
    <Section id="ai" title={t('shell.settings.ai')}
      purpose={t('shell.settings.aiPurpose', { allowance: allowance.status === 'disabled' ? 'absent' : 'shown' })}>
      {allowance.status !== 'disabled' && <Group><AllowanceMeter allowance={allowance} retryingStore={retryingStore} /></Group>}
      <AiServices />
      <ConnectedTools />
      <ApiKeys />
    </Section>
  );
}

export function SignedOutAiSection() {
  return (
    <Section id="ai" title={t('shell.settings.ai')} purpose={t('shell.settings.aiPurposeSignedOut')}>
      <AiServices />
    </Section>
  );
}

const FEATURES = {
  coach: { Mark: MessagesSquare, name: () => t('shell.aiServices.coach'), shares: () => t('shell.aiServices.coachShares') },
  talk: { Mark: Mic, name: () => t('shell.aiServices.talk'), shares: () => t('shell.aiServices.talkShares') },
  echoes: { Mark: Quote, name: () => t('shell.aiServices.echoes'), shares: () => t('shell.aiServices.echoesShares') },
};

// A switch for each feature that uses an AI service, from the page's answers, saved as it turns: the account's signed in,
// this browser's signed out (platform/ai-services). A feature never asked draws off, and turning it on is its yes.
function AiServices() {
  const services = aiServicesOf(API_BASE);
  const { answers } = useSyncExternalStore(services.subscribe, services.getSnapshot, services.getSnapshot);
  return (
    <>
      <GroupLabel id="ai-services" label={t('shell.settings.aiServices')} />
      <Group list>
        {answers.switches().map(({ feature, on }) => {
          const { Mark, name, shares } = FEATURES[feature];
          const labelId = `ai-services-${feature}`;
          return (
            <li key={feature}>
              <Row mark={Mark} label={name()} labelId={labelId} description={shares()}
                control={<Switch checked={on} labelledBy={labelId} onChange={(checked) => services.set(feature, checked)} />} />
            </li>
          );
        })}
      </Group>
      <ExternalLink href="/privacy.html#processors">{t('shell.aiServices.privacy')}</ExternalLink>
    </>
  );
}

export default AiSection;

// The allowance as the AI service answers it for the account the page draws: read again whenever the window takes focus,
// and `loading` again while it reads for another account.
function useAllowance() {
  const { user, account } = useAuth();
  const accountId = user?.id ?? (typeof account === 'string' ? account : account?.id) ?? null;
  const [state, setState] = useState({ status: 'loading', allowance: null, settledFor: undefined });
  const request = useRef(0);

  const load = useCallback(async ({ pending = false } = {}) => {
    const id = ++request.current;
    if (pending) setState({ status: 'loading', allowance: null, settledFor: undefined });
    const result = await fetchAllowance(ALLOWANCE_USE);
    if (id === request.current) setState({ ...result, settledFor: accountId });
  }, [accountId]);

  useEffect(() => {
    load();
    const onFocus = () => load();
    window.addEventListener('focus', onFocus);
    return () => {
      request.current += 1;
      window.removeEventListener('focus', onFocus);
    };
  }, [load]);

  const retry = () => {
    track('plan_retry', { section: 'allowance' });
    load({ pending: true });
  };
  if (state.settledFor !== accountId || state.status === 'loading') return { status: 'loading', retry };
  if (state.status === 'disabled') return { status: 'disabled', retry };
  if (state.status === 'error' || !state.allowance) return { status: 'error', retry };
  return { status: 'ready', allowance: state.allowance, retry };
}

function AllowanceMeter({ allowance: { status, allowance, retry }, retryingStore }) {
  const title = t('shell.allowance.title');
  if (status === 'loading') return <Row label={title} control={<Value>{t('shell.common.checking')}</Value>} />;
  if (status === 'error') {
    return <Row label={title} description={t('shell.allowance.unavailable')} control={<RetryButton onClick={retry}>{t('shell.common.retry')}</RetryButton>} />;
  }

  // The AI service's money is a decimal string of US dollars (AI service INV-11).
  const remaining = Math.max(0, Number(allowance.remaining));
  const limit = Math.max(0, Number(allowance.limit));
  const percent = limit > 0 ? Math.max(0, Math.min(100, (remaining / limit) * 100)) : 0;
  const value = t('shell.allowance.leftOf', { remaining: formatMoney(remaining, 'USD'), limit: formatMoney(limit, 'USD') });
  const date = Number.isSafeInteger(allowance.resetsAt) ? shortDayMonth(allowance.resetsAt) : '';
  const note = retryingStore && allowance.tier === 'free' ? t('shell.allowance.grace', { store: storeDisplayName(retryingStore) })
    : !date ? t('shell.allowance.neverSpent')
    : allowance.period === 'billing_period' ? t('shell.allowance.until', { date }) : t('shell.allowance.resets', { date });

  return (
    <div className="wm-settings-meter" role="meter" aria-label={title} aria-valuenow={remaining} aria-valuemin={0}
      aria-valuemax={limit} aria-valuetext={value}>
      <div className="wm-settings-meter-top"><span>{title}</span><span>{value}</span></div>
      <div className="wm-settings-track" aria-hidden="true"><div className="wm-settings-fill" style={{ width: `${percent}%` }} /></div>
      <span className="wm-settings-meter-note">{note}</span>
    </div>
  );
}
