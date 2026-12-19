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
  if (typeof node.type === 'function' && ['Section', 'Group', 'Row', 'ExternalLink'].includes(node.type.name)) return expand(node.type(node.props));
  return { ...node, props: { ...node.props, children: expand(node.props.children) } };
}

// Danger as drawn for `entitlementContext`, and its close asked: what the dialog holds from its top down to the deal's
// first heading (each part's tag and words, and a link's address), the tags of all it holds, and its store links.
function openClose(t, DangerSection, entitlementContext) {
  const context = {
    user: { id: 'u1', email: 'ada@example.com' },
    closeAccount: async () => {},
    ...entitlementContext,
  };
  const view = renderHook(t, () => DangerSection(), { context });
  const collapsed = expand(view.tree);
  assert.equal(elementsOf(collapsed).some((el) => el.type === 'a'), false, 'no store link before the close is asked');
  elementsOf(collapsed).find((el) => el.props?.className === 'wm-settings-danger-button').props.onClick();
  const asked = elementsOf(expand(view.tree)).find((el) => el.type?.name === 'CloseAccountDialog');
  const dialog = renderHook(t, () => asked.type(asked.props), { context });
  const parts = [expand(dialog.tree.props.children)].flat(Infinity).filter(React.isValidElement);
  const links = parts.filter((el) => el.type === 'a').map((el) => ({
    label: textOf(el),
    href: el.props.href,
    target: el.props.target,
    rel: el.props.rel,
    click: () => el.props.onClick?.(),
  }));
  const deal = parts.findIndex((el) => el.type === 'h3');
  const first = parts.slice(0, deal).map((el) => (el.type === 'a' ? [el.type, textOf(el), el.props.href] : [el.type, textOf(el)]));
  return { links, first, tags: parts.map((el) => el.type) };
}

test('Close account\'s dialog says first what the store goes on charging and where to cancel, before what happens on the server', async (t) => {
  const telemetry = installTelemetryHost(t);
  t.mock.timers.enable({ apis: ['Date'], now: EXAMPLES.active.governing.nextChargeAt - 10_000 });
  const { DangerSection } = await loadScreen('shell/settings/DangerSection.jsx');
  const OPENED = { name: 'settings_confirm', props: { act: 'close_account', step: 'opened' } };
  const APPLE = ['a', 'Cancel with Apple', 'https://apps.apple.com/account/subscriptions'];
  const GOOGLE_PLAY = ['a', 'Cancel with Google Play', 'https://play.google.com/store/account/subscriptions'];
  const governingAs = (body, fields) => ({ ...body, governing: { ...body.governing, ...fields } });
  const renewing = 'Closing your account doesn’t cancel Windmill One. Apple keeps renewing it until you cancel with Apple.';

  {
    const { governing } = EXAMPLES.active;
    const ui = openClose(t, DangerSection, { subscriptionStatus: 'ready', subscription: EXAMPLES.active });
    assert.deepEqual({ first: ui.first, tags: ui.tags }, {
      first: [
        ['p', `Closing your account doesn’t cancel Windmill One. Apple charges ${formatMoney(governing.nextCharge.amount, governing.nextCharge.currency)} on ${shortDayMonth(governing.nextChargeAt)} and keeps renewing until you cancel with Apple.`],
        APPLE,
      ],
      tags: ['p', 'a', 'h3', 'ul', 'h3', 'ul', 'p', 'label'],
    });
    assert.deepEqual(ui.links.map((l) => [l.label, l.href, l.target, l.rel]), [
      ['Cancel with Apple', 'https://apps.apple.com/account/subscriptions', '_blank', 'noopener noreferrer'],
    ]);
    ui.links[0].click();
    assert.deepEqual(telemetry.drain(), [
      OPENED,
      { name: 'account_close_store_link_shown', props: { store: 'app_store' } },
      { name: 'subscription_manage_opened', props: { store: 'app_store', from: 'close_account', reason: 'manage' } },
    ]);
  }

  const crossStore = { ...EXAMPLES.charged_twice, others: [{ ...EXAMPLES.charged_twice.others[0], store: 'play_store' }] };
  const failedOn = shortDayMonth(EXAMPLES.grace.governing.paymentFailedAt);
  const charging = [
    ['no amount', governingAs(EXAMPLES.active, { nextCharge: null }), [['p', renewing], APPLE], ['app_store']],
    ['grace', EXAMPLES.grace, [['p', `Closing your account doesn’t cancel Windmill One. Apple keeps retrying the ${failedOn} payment until you cancel with Apple.`], APPLE], ['app_store']],
    ['on hold', EXAMPLES.on_hold, [['p', `Closing your account doesn’t cancel Windmill One. Apple keeps retrying the ${failedOn} payment until you cancel with Apple.`], APPLE], ['app_store']],
    ['on hold, no date', governingAs(EXAMPLES.on_hold, { paymentFailedAt: null }), [['p', 'Closing your account doesn’t cancel Windmill One. Apple keeps retrying the payment until you cancel with Apple.'], APPLE], ['app_store']],
    ['two stores', crossStore, [['p', 'Closing your account doesn’t cancel Windmill One. Apple and Google Play keep charging until you cancel with each.'], APPLE, GOOGLE_PLAY], ['app_store', 'play_store']],
    ['twice on one store', EXAMPLES.charged_twice, [['p', renewing], APPLE], ['app_store']],
    ['paused', { ...EXAMPLES.on_hold, governing: { ...EXAMPLES.on_hold.governing, store: 'play_store', state: 'paused', paymentFailedAt: null } }, [GOOGLE_PLAY], ['play_store']],
  ];
  for (const [label, subscription, first, stores] of charging) {
    const ui = openClose(t, DangerSection, { subscriptionStatus: 'ready', subscription });
    assert.deepEqual(ui.first, first, label);
    assert.deepEqual(telemetry.drain(), [OPENED, ...stores.map((store) => ({ name: 'account_close_store_link_shown', props: { store } }))], label);
  }

  t.mock.timers.setTime(EXAMPLES.active.governing.nextChargeAt + 3 * 86_400_000);
  const late = openClose(t, DangerSection, { subscriptionStatus: 'ready', subscription: EXAMPLES.active });
  assert.deepEqual(late.first, [['p', renewing], APPLE], 'three days past the charge date, no charge is named on it');
  assert.deepEqual(telemetry.drain(), [OPENED, { name: 'account_close_store_link_shown', props: { store: 'app_store' } }]);
});

test('Close account\'s dialog names no store still charging where none is: renewal off says so, an unread plan says where to look, and the rest say nothing', async (t) => {
  const telemetry = installTelemetryHost(t);
  const { DangerSection } = await loadScreen('shell/settings/DangerSection.jsx');
  const OPENED = { name: 'settings_confirm', props: { act: 'close_account', step: 'opened' } };

  const renewalOff = openClose(t, DangerSection, { subscriptionStatus: 'ready', subscription: EXAMPLES.cancelled_access_continues });
  assert.deepEqual(renewalOff.first, [['p', 'Windmill One won’t renew, so Apple won’t charge again.']]);
  assert.deepEqual(telemetry.drain(), [OPENED]);

  const unread = openClose(t, DangerSection, { subscriptionStatus: 'error', subscription: null });
  assert.deepEqual(unread.first, [
    ['p', 'Closing your account doesn’t cancel a subscription. If you have Windmill One, cancel it with Apple.'],
    ['a', 'Cancel with Apple', 'https://apps.apple.com/account/subscriptions'],
  ]);
  unread.links[0].click();
  assert.deepEqual(telemetry.drain(), [
    OPENED,
    { name: 'subscription_manage_opened', props: { store: 'app_store', from: 'close_account', reason: 'manage' } },
  ]);

  const silentCases = [
    ['sandbox', { subscriptionStatus: 'ready', subscription: EXAMPLES.sandbox_active_production_expired }],
    ['expired', { subscriptionStatus: 'ready', subscription: EXAMPLES.expired_line_open }],
    ['revoked', { subscriptionStatus: 'ready', subscription: EXAMPLES.revoked_line_open }],
    ['free', { subscriptionStatus: 'ready', subscription: EXAMPLES.never_subscribed_line_closed }],
    ['held without a subscription', { subscriptionStatus: 'ready', subscription: EXAMPLES.owner_line_open }],
    ['loading', { subscriptionStatus: 'loading', subscription: null }],
  ];
  for (const [label, ctx] of silentCases) {
    const ui = openClose(t, DangerSection, ctx);
    assert.deepEqual({ first: ui.first, tags: ui.tags }, { first: [], tags: ['h3', 'ul', 'h3', 'ul', 'p', 'label'] }, label);
    assert.deepEqual(telemetry.drain(), [OPENED], label);
  }
});
