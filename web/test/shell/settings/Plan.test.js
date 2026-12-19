import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import React from 'react';

import { elementsOf, loadScreen, renderHook, textOf } from '../../products/gym/harness.mjs';
import { formatMoney, shortDayMonth } from '../../../src/shell/settings/format.js';

const realFetch = global.fetch;
const realWindow = globalThis.window;
const realNavigator = globalThis.navigator;

const EXAMPLES = Object.fromEntries(
  JSON.parse(readFileSync(
    new URL('../../../../packages/api-contract/subscriptions/subscription.json', import.meta.url), 'utf8')).examples
    .map(({ name, body }) => [name, body]),
);

function installTelemetryHost(t) {
  t.after(() => {
    global.fetch = realFetch;
    globalThis.window = realWindow;
    globalThis.navigator = realNavigator;
  });
  const events = [];
  const store = new Map();
  let pendingFlush = null;
  globalThis.navigator = { onLine: true };
  globalThis.window = {
    location: { hash: '#/settings', pathname: '/app/settings', hostname: 'windmill.works' },
    localStorage: {
      getItem: (k) => (store.has(k) ? store.get(k) : null),
      setItem: (k, v) => store.set(k, v),
      removeItem: (k) => store.delete(k),
    },
    setTimeout: (fn) => { pendingFlush = fn; return 1; },
    addEventListener: () => {},
    removeEventListener: () => {},
  };
  global.fetch = async (url, init) => {
    if (String(url).endsWith('/v1/events')) {
      const parsed = JSON.parse(init.body);
      for (const entry of parsed.events) events.push({ name: entry.name, props: entry.props });
    }
    return { ok: true, status: 204 };
  };
  return {
    drain: () => {
      const fn = pendingFlush;
      pendingFlush = null;
      fn?.();
      return events.splice(0, events.length);
    },
  };
}

function expand(node) {
  if (node == null || typeof node !== 'object') return node;
  if (Array.isArray(node)) return node.map(expand);
  if (!React.isValidElement(node)) return node;
  if (typeof node.type === 'function') return expand(node.type(node.props));
  return { ...node, props: { ...node.props, children: expand(node.props.children) } };
}

function inspect(tree) {
  const dom = expand(tree);
  const all = elementsOf(dom);
  const links = all.filter((el) => el.type === 'a').map((el) => ({
    label: textOf(el),
    href: el.props.href,
    target: el.props.target,
    rel: el.props.rel,
    hasArrowIcon: elementsOf(el).some((child) => child.type?.displayName === 'ExternalLink'),
    click: () => el.props.onClick?.(),
  }));
  const buttons = all.filter((el) => el.type === 'button').map((el) => ({
    label: textOf(el),
    click: () => el.props.onClick?.(),
  }));
  const tags = all
    .filter((el) => el.type === 'span' && el.props.className?.startsWith('wm-settings-tag'))
    .map((el) => ({ label: textOf(el), tone: el.props.className.split(' is-')[1] }));
  const text = textOf(dom);
  const dangerStyled = all.some((el) => /danger|brick|failed/.test(`${el.props.className ?? ''} ${JSON.stringify(el.props.style ?? {})}`));
  // Each row as its label, its description and the value it reads, null where it has none.
  const rows = all.filter((el) => el.props.className?.split(' ').includes('wm-settings-row')).map((row) => ['label', 'description', 'value'].map((part) => {
    const held = elementsOf(row).find((el) => el.props.className === `wm-settings-${part}`);
    return held ? textOf(held) : null;
  }));
  return { dom, all, links, buttons, tags, text, rows, dangerStyled };
}

function assertNoBuyControl(view) {
  for (const word of ['Buy', 'Upgrade', 'Subscribe', 'Start trial', 'Checkout']) {
    assert.equal(view.text.includes(word), false, `unexpected buy copy "${word}" in: ${view.text}`);
  }
}

test('Plan\'s rows cover every state in the approved state matrix, formats from response data only, and emits only bounded labels', async (t) => {
  const telemetry = installTelemetryHost(t);
  const { PlanRows } = await loadScreen('shell/settings/Plan.jsx');
  const active = EXAMPLES.active;
  const beforeEnd = active.governing.nextChargeAt - 10_000;
  t.mock.timers.enable({ apis: ['Date'], now: beforeEnd });

  const refundsRow = ['Refunds', 'Apple decides refunds. A refund ends Windmill One and the AI that’s left.', null];
  const governingAs = (body, fields) => ({ ...body, governing: { ...body.governing, ...fields } });
  const drawn = (subscription, subscriptionStatus = 'ready') =>
    inspect(renderHook(t, () => PlanRows(), { context: { subscriptionStatus, subscription } }).tree);

  // 1. Checking (loading)
  {
    const ui = drawn(null, 'loading');
    assert.deepEqual(ui.rows, [['Plan', null, 'Checking…']]);
    assert.deepEqual(telemetry.drain(), []);
  }

  // 2. Error + Retry (P9) — never shows Free
  {
    let retried = null;
    const view = renderHook(t, () => PlanRows(), {
      context: { subscriptionStatus: 'error', subscription: null, refresh: (opts) => { retried = opts; } },
    });
    const ui = inspect(view.tree);
    assert.deepEqual(ui.rows, [['Plan', 'Plan unavailable', null]]);
    assert.equal(ui.dangerStyled, false);
    assert.deepEqual(ui.buttons.map((b) => b.label), ['Retry']);
    ui.buttons[0].click();
    assert.deepEqual(retried, { pending: true });
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'error', store: 'none', environment: 'none', twice: false } },
      { name: 'plan_retry', props: { section: 'plan' } },
    ]);
  }

  // 3. Free (P1) — never subscribed, the paid line open or closed: no offer row
  for (const name of ['never_subscribed_line_closed', 'never_subscribed_line_open']) {
    const ui = drawn(EXAMPLES[name]);
    assert.deepEqual(ui.rows, [['Plan', null, 'Free']], name);
    assert.deepEqual(ui.links, [], name);
    assert.deepEqual(ui.buttons, [], name);
    assert.deepEqual(ui.tags, [], name);
    assertNoBuyControl(ui);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'free', store: 'none', environment: 'production', twice: false } },
    ]);
  }

  // 3b. Held without a subscription — Windmill One, not Free, and nothing is charged
  {
    const ui = drawn(EXAMPLES.owner_line_open);
    assert.deepEqual(ui.rows, [['Plan', 'This account has Windmill One without a subscription. Nothing is charged.', 'Windmill One']]);
    assert.deepEqual({ links: ui.links, buttons: ui.buttons, tags: ui.tags }, { links: [], buttons: [], tags: [] });
    assertNoBuyControl(ui);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'owner', store: 'none', environment: 'production', twice: false } },
    ]);
  }

  // 4. Active renewing (P2) — production App Store with Refunds link
  {
    const ui = drawn(active);
    const amount = formatMoney(active.governing.nextCharge.amount, active.governing.nextCharge.currency);
    assert.deepEqual(ui.rows, [
      ['Plan', `Next charge ${amount} on ${shortDayMonth(active.governing.nextChargeAt)}`, 'Windmill One'],
      ['Billed by Apple', `Since ${shortDayMonth(active.governing.startedAt)}`, null],
      refundsRow,
    ]);
    assert.deepEqual(ui.tags.map((tag) => tag.label), ['ACTIVE']);
    assert.equal(ui.tags[0].tone, 'good');
    assert.deepEqual(ui.links.map((l) => [l.label, l.href, l.target, l.rel, l.hasArrowIcon]), [
      ['Manage', 'https://apps.apple.com/account/subscriptions', '_blank', 'noopener noreferrer', true],
      ['Refunds', 'https://reportaproblem.apple.com', '_blank', 'noopener noreferrer', true],
    ]);
    assertNoBuyControl(ui);
    assert.equal(ui.dangerStyled, false);
    ui.links[0].click();
    ui.links[1].click();
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'active', store: 'app_store', environment: 'production', twice: false } },
      { name: 'subscription_manage_opened', props: { store: 'app_store', from: 'plan', reason: 'manage' } },
      { name: 'subscription_refund_help_opened', props: { store: 'app_store' } },
    ]);
  }

  // 5. Active renewal slack (nextChargeAt <= now while still active)
  {
    t.mock.timers.setTime(active.governing.nextChargeAt + 60_000);
    const ui = drawn(active);
    assert.deepEqual(ui.rows[0], ['Plan', `Renewal due ${shortDayMonth(active.governing.nextChargeAt)}`, 'Windmill One']);
    assert.deepEqual(ui.tags.map((tag) => tag.label), ['ACTIVE']);
    assert.deepEqual(ui.links.map((l) => l.label), ['Manage', 'Refunds']);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'renewal_slack', store: 'app_store', environment: 'production', twice: false } },
    ]);
    t.mock.timers.setTime(beforeEnd);
  }

  // 6. Active renewal off (P3) — the store will not charge again, with the period's end where the response carries it
  {
    const sub = EXAMPLES.cancelled_access_continues;
    const ui = drawn(sub);
    assert.deepEqual(ui.rows, [
      ['Plan', `Renewal off · ends ${shortDayMonth(sub.governing.currentPeriod.end)}. Apple won’t charge again.`, 'Windmill One'],
      ['Billed by Apple', `Since ${shortDayMonth(sub.governing.startedAt)}`, null],
      refundsRow,
    ]);
    assert.deepEqual(ui.tags.map((tag) => tag.label), ['ACTIVE']);
    assert.deepEqual(ui.links.map((l) => l.label), ['Manage', 'Refunds']);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'renewal_off', store: 'app_store', environment: 'production', twice: false } },
    ]);
    assert.deepEqual(drawn(governingAs(sub, { currentPeriod: null })).rows[0], ['Plan', 'Renewal off. Apple won’t charge again.', 'Windmill One']);
    telemetry.drain();
  }

  // 7. Grace (P4) — Payment retrying with no ACTIVE tag beside it (a sandbox one keeps SANDBOX), Update payment + Refunds,
  // no brick color, and no date access is said to last until
  {
    const sub = EXAMPLES.grace;
    const ui = drawn(sub);
    assert.deepEqual(ui.rows, [
      ['Plan', 'Payment retrying', 'Windmill One'],
      ['Billed by Apple', `Since ${shortDayMonth(sub.governing.startedAt)}`, null],
      refundsRow,
    ]);
    assert.deepEqual(ui.tags, []);
    assert.deepEqual(ui.links.map((l) => l.label), ['Update payment', 'Refunds']);
    assert.equal(ui.dangerStyled, false);
    ui.links[0].click();
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'grace', store: 'app_store', environment: 'production', twice: false } },
      { name: 'subscription_manage_opened', props: { store: 'app_store', from: 'plan', reason: 'update_payment' } },
    ]);

    const sandbox = drawn({ ...sub, environment: 'sandbox' });
    assert.deepEqual([sandbox.rows[0], sandbox.tags.map((tag) => tag.label)], [['Plan', 'Payment retrying', 'Windmill One'], ['SANDBOX']]);
    telemetry.drain();
  }

  // 8. On hold (P5) — neutral ON HOLD tag + Update payment, no Refunds, no brick color
  {
    const sub = EXAMPLES.on_hold;
    const ui = drawn(sub);
    assert.deepEqual(ui.rows, [
      ['Plan', `Payment failed ${shortDayMonth(sub.governing.paymentFailedAt)}. Windmill One is off until Apple takes the payment.`, 'Windmill One'],
      ['Billed by Apple', `Since ${shortDayMonth(sub.governing.startedAt)}`, null],
    ]);
    assert.deepEqual(ui.tags.map((tag) => tag.label), ['ON HOLD']);
    assert.equal(ui.tags[0].tone, 'quiet');
    assert.deepEqual(ui.links.map((l) => l.label), ['Update payment']);
    assert.equal(ui.dangerStyled, false);
    ui.links[0].click();
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'on_hold', store: 'app_store', environment: 'production', twice: false } },
      { name: 'subscription_manage_opened', props: { store: 'app_store', from: 'plan', reason: 'update_payment' } },
    ]);
    assert.deepEqual(drawn(governingAs(sub, { paymentFailedAt: null })).rows[0],
      ['Plan', 'Payment failed. Windmill One is off until Apple takes the payment.', 'Windmill One']);
    telemetry.drain();
  }

  // 9. Paused — neutral PAUSED tag + Google Play Manage link, no Refunds
  {
    const resumesAt = Date.parse('2027-01-14T12:00:00Z');
    const paused = {
      ...EXAMPLES.on_hold,
      governing: {
        ...EXAMPLES.on_hold.governing,
        store: 'play_store',
        state: 'paused',
        paymentFailedAt: null,
        pausedAt: Date.parse('2026-12-14T12:00:00Z'),
        resumesAt,
      },
      manage: { store: 'play_store', url: 'https://play.google.com/store/account/subscriptions' },
    };
    const ui = drawn(paused);
    assert.deepEqual(ui.rows, [
      ['Plan', `Until ${shortDayMonth(resumesAt)}`, 'Windmill One'],
      ['Billed by Google Play', `Since ${shortDayMonth(paused.governing.startedAt)}`, null],
    ]);
    assert.deepEqual(ui.tags.map((tag) => tag.label), ['PAUSED']);
    assert.deepEqual(ui.links.map((l) => [l.label, l.href]), [
      ['Manage', 'https://play.google.com/store/account/subscriptions'],
    ]);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'paused', store: 'play_store', environment: 'production', twice: false } },
    ]);
  }

  // 10. Expired (P6) — Free row + Windmill One ended row, nothing to manage
  {
    const sub = EXAMPLES.expired_line_open;
    const ui = drawn(sub);
    assert.deepEqual(ui.rows, [['Plan', null, 'Free'], ['Windmill One', shortDayMonth(sub.governing.endedAt), null]]);
    assert.deepEqual(ui.tags.map((tag) => tag.label), ['ENDED']);
    assert.deepEqual(ui.links, []);
    assertNoBuyControl(ui);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'expired', store: 'app_store', environment: 'production', twice: false } },
    ]);
  }

  // 11. Revoked refunded (P7), its date then what the refund ended, vs revoked chargeback, its date alone
  {
    const sub = EXAMPLES.revoked_line_open;
    const ui = drawn(sub);
    assert.deepEqual(ui.rows, [
      ['Plan', null, 'Free'],
      ['Windmill One', `${shortDayMonth(sub.governing.endedAt)} · The refund ended Windmill One and the AI that was left.`, null],
    ]);
    assert.deepEqual(ui.tags.map((tag) => tag.label), ['REFUNDED']);
    assert.deepEqual(ui.links, []);
    assertNoBuyControl(ui);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'revoked', store: 'app_store', environment: 'production', twice: false } },
    ]);
    assert.deepEqual(drawn(governingAs(sub, { endedAt: null })).rows[1], ['Windmill One', 'The refund ended Windmill One and the AI that was left.', null]);

    const chargeback = drawn(governingAs(sub, { endReason: 'chargeback' }));
    assert.deepEqual(chargeback.rows[1], ['Windmill One', shortDayMonth(sub.governing.endedAt), null]);
    assert.deepEqual(chargeback.tags.map((tag) => tag.label), ['ENDED']);
    telemetry.drain();
  }

  // 11b. Windmill One held by itself beside a subscription that grants nothing: the row says what the account holds
  {
    const owner = ['Plan', 'This account has Windmill One without a subscription. Nothing is charged.', 'Windmill One'];
    const onHold = drawn({ ...EXAMPLES.on_hold, windmillOne: true });
    const expired = drawn({ ...EXAMPLES.expired_line_open, windmillOne: true });
    const refunded = drawn({ ...EXAMPLES.revoked_line_open, windmillOne: true });
    assert.deepEqual({
      onHold: [onHold.rows, onHold.tags.map((tag) => tag.label)],
      expired: [expired.rows, expired.tags.map((tag) => tag.label)],
      refunded: [refunded.rows, refunded.tags.map((tag) => tag.label)],
    }, {
      onHold: [[['Plan', 'Payment retrying', 'Windmill One'], ['Billed by Apple', `Since ${shortDayMonth(EXAMPLES.on_hold.governing.startedAt)}`, null]], ['ON HOLD']],
      expired: [[owner, ['Windmill One', shortDayMonth(EXAMPLES.expired_line_open.governing.endedAt), null]], ['ENDED']],
      refunded: [[owner, ['Windmill One', shortDayMonth(EXAMPLES.revoked_line_open.governing.endedAt), null]], ['REFUNDED']],
    });
    assert.deepEqual(telemetry.drain().map((event) => event.props.state), ['on_hold', 'expired', 'revoked']);
  }

  // 12. Paying twice (P8) — said in words for two subscriptions that both renew, each listed with its store's manage URL + Refunds
  {
    const sub = { ...EXAMPLES.charged_twice, others: [{ ...EXAMPLES.charged_twice.others[0], store: 'play_store' }] };
    const { governing, others: [second] } = sub;
    const amount = formatMoney(governing.nextCharge.amount, governing.nextCharge.currency);
    const ui = drawn(sub);
    assert.deepEqual(ui.rows, [
      ['Plan', 'You’re paying twice. Keep one and cancel the other where it’s billed.', 'Windmill One'],
      ['Billed by Apple', `Since ${shortDayMonth(governing.startedAt)} · ${amount} on ${shortDayMonth(governing.nextChargeAt)}`, null],
      ['Billed by Google Play', `Since ${shortDayMonth(second.startedAt)} · ${amount} on ${shortDayMonth(second.nextChargeAt)}`, null],
      refundsRow,
    ]);
    assert.deepEqual(ui.tags.map((tag) => tag.label), ['ACTIVE']);
    assert.deepEqual(ui.links.map((l) => [l.label, l.href]), [
      ['Manage', 'https://apps.apple.com/account/subscriptions'],
      ['Manage', 'https://play.google.com/store/account/subscriptions'],
      ['Refunds', 'https://reportaproblem.apple.com'],
    ]);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'active', store: 'app_store', environment: 'production', twice: true } },
    ]);

    const three = drawn({ ...sub, others: [second, { ...second, subscriptionId: 'third', store: 'paddle' }] });
    assert.deepEqual(three.rows.map(([label, description]) => (label === 'Plan' ? description : label)),
      ['3 subscriptions', 'Billed by Apple', 'Billed by Google Play', 'Billed by Paddle', 'Refunds']);
    telemetry.drain();
  }

  // 12b. Two subscriptions that are not both renewing — counted, never called paying twice
  {
    const sub = { ...EXAMPLES.charged_twice, others: [{ ...EXAMPLES.charged_twice.others[0], store: 'play_store' }] };
    const [second] = sub.others;
    const retrying = { ...second, state: 'grace', nextCharge: null, nextChargeAt: null };
    const pairs = {
      activeAndGrace: { ...sub, others: [retrying] },
      activeAndOnHold: { ...sub, others: [{ ...retrying, state: 'on_hold' }] },
      activeAndPaused: { ...sub, others: [{ ...retrying, state: 'paused' }] },
      endedAndActive: governingAs(sub, { state: 'expired' }),
      bothRenewalOff: governingAs({ ...sub, others: [{ ...second, autoRenew: false }] }, { autoRenew: false }),
      oneRenewalOff: governingAs(sub, { autoRenew: false }),
    };
    const planRows = {};
    for (const [name, pair] of Object.entries(pairs)) {
      planRows[name] = drawn(pair).rows[0];
      telemetry.drain();
    }
    const counted = ['Plan', '2 subscriptions', 'Windmill One'];
    assert.deepEqual(planRows, {
      activeAndGrace: counted,
      activeAndOnHold: counted,
      activeAndPaused: counted,
      endedAndActive: counted,
      bothRenewalOff: counted,
      oneRenewalOff: counted,
    });

    const ui = drawn(pairs.activeAndGrace);
    assert.deepEqual(ui.links.map((l) => [l.label, l.href]), [
      ['Manage', 'https://apps.apple.com/account/subscriptions'],
      ['Update payment', 'https://play.google.com/store/account/subscriptions'],
      ['Refunds', 'https://reportaproblem.apple.com'],
    ]);
    ui.links[1].click();
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'active', store: 'app_store', environment: 'production', twice: true } },
      { name: 'subscription_manage_opened', props: { store: 'play_store', from: 'plan', reason: 'update_payment' } },
    ]);
  }

  // 13. Sandbox — SANDBOX neutral tag instead of ACTIVE, a test purchase said so, NO Refunds link
  {
    const sub = EXAMPLES.sandbox_active_production_expired;
    const ui = drawn(sub);
    const amount = formatMoney(sub.governing.nextCharge.amount, sub.governing.nextCharge.currency);
    assert.deepEqual(ui.rows, [
      ['Plan', `Next charge ${amount} on ${shortDayMonth(sub.governing.nextChargeAt)}`, 'Windmill One'],
      ['Billed by Apple', 'Test purchase. No money is taken.', null],
    ]);
    assert.deepEqual(ui.tags.map((tag) => tag.label), ['SANDBOX']);
    assert.equal(ui.tags[0].tone, 'quiet');
    assert.deepEqual(ui.links.map((l) => l.label), ['Manage']);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'active', store: 'app_store', environment: 'sandbox', twice: false } },
    ]);

    const twice = drawn({ ...sub, others: [{ ...sub.governing, subscriptionId: 'second' }] });
    assert.deepEqual(twice.rows, [
      ['Plan', '2 subscriptions', 'Windmill One'],
      ['Billed by Apple', 'Test purchase. No money is taken.', null],
      ['Billed by Apple', 'Test purchase. No money is taken.', null],
    ]);
    telemetry.drain();
  }

  // 14. Unknown future state with windmillOne: false never renders a green ACTIVE tag
  {
    const unknown = {
      ...EXAMPLES.on_hold,
      windmillOne: false,
      governing: { ...EXAMPLES.on_hold.governing, state: 'pending_review', paymentFailedAt: null },
    };
    const ui = drawn(unknown);
    assert.deepEqual(ui.tags, []);
    assert.deepEqual(telemetry.drain(), [
      { name: 'plan_viewed', props: { state: 'other', store: 'app_store', environment: 'production', twice: false } },
    ]);
  }
});
