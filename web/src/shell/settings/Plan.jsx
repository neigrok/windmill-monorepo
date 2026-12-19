// Plan, as rows of Account: what the account holds and, where a state needs it, what its store does next, with each store's
// Manage or Update payment as its row's control. No row buys or upgrades: the web holds no checkout (AGENTS.md).

import React, { useEffect, useRef } from 'react';
import { track } from '../../telemetry/beacon.js';
import { useEntitlements } from '../billing/EntitlementsProvider.jsx';
import {
  APPLE_REFUND_URL,
  hasProductionAppStoreRefundLink,
  isRenewalSlack,
  manageUrlFor,
  planTelemetry,
  telemetryStore,
} from '../billing/subscription.js';
import { t } from '../i18n/settings/index.js';
import { formatMoney, shortDayMonth, storeDisplayName } from './format.js';
import { ExternalLink, RetryButton, Row, Tag, Value } from './Section.jsx';

// The store retries a payment it is owed: a grace period, or a hold over an account that has Windmill One by itself. The
// row says Payment retrying and wears no ACTIVE tag, since no new AI allowance is funded until the payment goes through.
function isPaymentRetrying(governing, windmillOne) {
  return governing.state === 'grace' || (governing.state === 'on_hold' && windmillOne);
}

function statusTag(environment, governing, windmillOne) {
  if (governing.state === 'on_hold') return <Tag>{t('shell.plan.tagOnHold')}</Tag>;
  if (governing.state === 'paused') return <Tag>{t('shell.plan.tagPaused')}</Tag>;
  if (governing.state !== 'active' && governing.state !== 'grace' && !windmillOne) return null;
  if (environment === 'sandbox') return <Tag>{t('shell.plan.tagSandbox')}</Tag>;
  if (isPaymentRetrying(governing, windmillOne)) return null;
  return <Tag tone="good">{t('shell.plan.tagActive')}</Tag>;
}

function singleStatusMeta(governing, windmillOne, now) {
  const store = storeDisplayName(governing.store);
  if (governing.state === 'active') {
    if (governing.autoRenew === false) {
      const ends = governing.currentPeriod?.end ? shortDayMonth(governing.currentPeriod.end) : '';
      return ends ? t('shell.plan.renewalOffEnds', { date: ends, store }) : t('shell.plan.renewalOff', { store });
    }
    if (isRenewalSlack(governing, now)) {
      const due = governing.nextChargeAt ?? governing.currentPeriod?.end;
      return due ? t('shell.plan.renewalDue', { date: shortDayMonth(due) }) : null;
    }
    const amount = governing.nextCharge ? formatMoney(governing.nextCharge.amount, governing.nextCharge.currency) : '';
    const date = governing.nextChargeAt ? shortDayMonth(governing.nextChargeAt) : '';
    if (amount && date) return t('shell.plan.nextCharge', { amount, date });
    if (date) return t('shell.plan.renewalDue', { date });
    return null;
  }
  if (isPaymentRetrying(governing, windmillOne)) return t('shell.plan.paymentRetrying');
  if (governing.state === 'on_hold') {
    const failed = governing.paymentFailedAt ? shortDayMonth(governing.paymentFailedAt) : '';
    return failed ? t('shell.plan.onHoldOn', { date: failed, store }) : t('shell.plan.onHold', { store });
  }
  if (governing.state === 'paused') {
    const resumes = governing.resumesAt ? shortDayMonth(governing.resumesAt) : '';
    return resumes ? t('shell.plan.until', { date: resumes }) : null;
  }
  return null;
}

function billedByMeta(entry, includeCharge) {
  const since = entry.startedAt ? shortDayMonth(entry.startedAt) : '';
  if (!includeCharge) return since ? t('shell.plan.since', { date: since }) : null;
  const amount = entry.nextCharge ? formatMoney(entry.nextCharge.amount, entry.nextCharge.currency) : '';
  const date = entry.nextChargeAt ? shortDayMonth(entry.nextChargeAt) : '';
  if (since && amount && date) return t('shell.plan.sinceAndNextCharge', { since, amount, date });
  if (since) return t('shell.plan.since', { date: since });
  if (amount && date) return t('shell.plan.nextChargeShort', { amount, date });
  return null;
}

function BilledByRow({ subscription, entry, includeCharge }) {
  const url = manageUrlFor(subscription, entry);
  const needsPayment = entry.state === 'grace' || entry.state === 'on_hold';
  const reason = needsPayment ? 'update_payment' : 'manage';
  const meta = subscription.environment === 'sandbox' ? t('shell.plan.sandbox') : billedByMeta(entry, includeCharge);
  return (
    <Row label={t('shell.plan.billedBy', { store: storeDisplayName(entry.store) })} description={meta} control={url && (
      <ExternalLink
        href={url}
        onClick={() => track('subscription_manage_opened', { store: telemetryStore(entry.store), from: 'plan', reason })}
      >
        {needsPayment ? t('shell.plan.updatePayment') : t('shell.plan.manage')}
      </ExternalLink>
    )} />
  );
}

// Apple's refund page and what a refund ends, a row of its own under the store that bills.
function RefundsRow() {
  return (
    <Row description={t('shell.plan.refundsLine')} label={
      <ExternalLink href={APPLE_REFUND_URL} onClick={() => track('subscription_refund_help_opened', { store: 'app_store' })}>
        {t('shell.plan.refunds')}
      </ExternalLink>
    } />
  );
}

// What the account holds where no subscription grants it: Windmill One by itself, or Free.
function HeldRow({ windmillOne }) {
  const plan = t('shell.plan.title');
  if (!windmillOne) return <Row label={plan} control={<Value>{t('shell.plan.free')}</Value>} />;
  return <Row label={plan} description={t('shell.plan.owner')} wideDescription control={<Value>{t('shell.plan.windmillOne')}</Value>} />;
}

export function PlanRows() {
  const { subscription = null, subscriptionStatus = 'loading', refresh } = useEntitlements();
  const reportedRef = useRef(null);
  const now = Date.now();
  const telemetry = subscriptionStatus === 'loading' ? null : planTelemetry(subscriptionStatus, subscription, now);
  const telemetryKey = telemetry
    ? `${telemetry.state}|${telemetry.store}|${telemetry.environment}|${telemetry.twice}`
    : null;

  useEffect(() => {
    if (!telemetry || reportedRef.current === telemetryKey) return;
    reportedRef.current = telemetryKey;
    track('plan_viewed', telemetry);
  }, [telemetryKey]);

  const retry = () => {
    track('plan_retry', { section: 'plan' });
    refresh?.({ pending: true });
  };

  const plan = t('shell.plan.title');
  if (subscriptionStatus === 'loading') return <Row label={plan} control={<Value>{t('shell.common.checking')}</Value>} />;

  if (subscriptionStatus === 'error' || !subscription) {
    return <Row label={plan} description={t('shell.plan.unavailable')} control={<RetryButton onClick={retry}>{t('shell.common.retry')}</RetryButton>} />;
  }

  const { governing, others = [], environment } = subscription;
  if (!governing) return <HeldRow windmillOne={subscription.windmillOne} />;

  const showRefunds = hasProductionAppStoreRefundLink(subscription);

  if (others.length > 0) {
    const entries = [governing, ...others];
    const paysTwice = environment === 'production' && entries.length === 2
      && entries.every((entry) => entry.state === 'active' && entry.autoRenew !== false);
    return <>
      <Row label={plan} description={paysTwice ? t('shell.plan.twice') : t('shell.plan.multipleSubscriptions', { count: entries.length })}
        wideDescription control={<>{statusTag(environment, governing, subscription.windmillOne)}<Value>{t('shell.plan.windmillOne')}</Value></>} />
      {entries.map((entry, index) => (
        <BilledByRow key={entry.subscriptionId ?? index} subscription={subscription} entry={entry} includeCharge />
      ))}
      {showRefunds && <RefundsRow />}
    </>;
  }

  if (governing.state === 'expired' || governing.state === 'revoked') {
    const refunded = governing.state === 'revoked' && governing.endReason === 'refunded';
    const endedAt = governing.endedAt ? shortDayMonth(governing.endedAt) : null;
    const refundedLine = endedAt ? t('shell.plan.refundedOn', { date: endedAt }) : t('shell.plan.refunded');
    return <>
      <HeldRow windmillOne={subscription.windmillOne} />
      <Row label={t('shell.plan.windmillOne')} description={refunded && !subscription.windmillOne ? refundedLine : endedAt}
        wideDescription control={<Tag>{refunded ? t('shell.plan.tagRefunded') : t('shell.plan.tagEnded')}</Tag>} />
    </>;
  }

  return <>
    <Row label={plan} description={singleStatusMeta(governing, subscription.windmillOne, now)}
      wideDescription control={<>{statusTag(environment, governing, subscription.windmillOne)}<Value>{t('shell.plan.windmillOne')}</Value></>} />
    <BilledByRow subscription={subscription} entry={governing} includeCharge={false} />
    {showRefunds && <RefundsRow />}
  </>;
}

export default PlanRows;
