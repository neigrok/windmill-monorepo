import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import React from 'react';

import { elementsOf, loadScreen, renderHook, settle, textOf } from '../../products/gym/harness.mjs';
import { formatMoney, shortDayMonth } from '../../../src/shell/settings/format.js';

// The page's host: its window, the event intake, and the pass door and the AI service the meter reads, the pass door
// answering a pass unless the test names its answer and the service answering by `allowanceHandler`.
function installHost(t, allowanceHandler, { pass = { status: 200, body: { pass: 'played-pass', expiresIn: 600_000 } } } = {}) {
  const realFetch = global.fetch;
  const realWindow = globalThis.window;
  const realNavigator = globalThis.navigator;
  t.after(() => {
    global.fetch = realFetch;
    globalThis.window = realWindow;
    globalThis.navigator = realNavigator;
  });
  const events = [];
  const listeners = new Map();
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
    addEventListener: (type, fn) => listeners.set(type, [...(listeners.get(type) ?? []), fn]),
    removeEventListener: (type, fn) => listeners.set(type, (listeners.get(type) ?? []).filter((each) => each !== fn)),
  };
  global.fetch = async (url, init) => {
    const { pathname } = new URL(url);
    if (pathname === '/v1/events') {
      const parsed = JSON.parse(init.body);
      for (const entry of parsed.events) events.push({ name: entry.name, props: entry.props });
      return { ok: true, status: 204 };
    }
    if (pathname === '/v1/ai/passes') {
      assert.deepEqual(JSON.parse(init.body), { client: 'web', use: 'gym.coach', version: 1 });
      return { status: pass.status, json: async () => pass.body };
    }
    assert.equal(pathname, '/v1/allowance');
    assert.equal(init.headers.Authorization, 'Bearer played-pass');
    const { status, body } = await allowanceHandler();
    return { status, json: async () => body };
  };
  return {
    events,
    flush: () => { const fn = pendingFlush; pendingFlush = null; fn?.(); },
    focus: () => (listeners.get('focus') ?? []).forEach((fn) => fn()),
  };
}

// The contract's allowance of `name`, its amounts and reset as the test gives them.
function allowance(name, fields = {}) {
  const fixtures = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/ai/wire/fixtures.json', import.meta.url)));
  return { ...fixtures.allowances[name], ...fields };
}

// The section as drawn, its own parts opened; the tools' and the keys' groups, which read their own servers, left as they are.
function expand(node) {
  if (node == null || typeof node !== 'object') return node;
  if (Array.isArray(node)) return node.map(expand);
  if (!React.isValidElement(node)) return node;
  if (['ConnectedTools', 'ApiKeys'].includes(node.type?.name)) return node;
  if (typeof node.type === 'function') return expand(node.type(node.props));
  return { ...node, props: { ...node.props, children: expand(node.props.children) } };
}

test('AI & connections draws no meter where this Windmill runs no AI, and its purpose names only the tools', async (t) => {
  installHost(t, async () => assert.fail('the allowance is not asked'), { pass: { status: 404, body: null } });
  const { AiSection } = await loadScreen('shell/settings/AiSection.jsx');
  const view = renderHook(t, () => AiSection(), { context: { user: { id: 'account-A' } } });
  assert.equal(textOf(expand(view.tree)).includes('Checking…'), true);
  await settle();
  const drawn = expand(view.tree);
  assert.equal(elementsOf(drawn).some((el) => el.props?.role === 'meter' || el.props?.className === 'wm-settings-group'), false);
  assert.equal(textOf(drawn).includes('The tools that reach your account.'), true);
  assert.equal(textOf(drawn).includes('AI allowance'), false);
  view.unmount();
});

test('the allowance shows unavailable + Retry on error (never $0) and emits plan_retry on retry', async (t) => {
  let attempt = 0;
  const host = installHost(t, async () => {
    attempt += 1;
    if (attempt === 1) return { status: 503, body: { code: 'accounting_unavailable', allowance: null } };
    return { status: 200, body: allowance('one_subscription', { used: '2.4', reserved: '0', remaining: '4.6', resetsAt: 1798970400000 }) };
  });

  const { AiSection } = await loadScreen('shell/settings/AiSection.jsx');
  const view = renderHook(t, () => AiSection(), { context: { user: { id: 'account-A' } } });
  await settle();

  const errDom = expand(view.tree);
  const errText = textOf(errDom);
  assert.equal(errText.includes('Allowance unavailable'), true);
  assert.equal(errText.includes('$0'), false);
  const retryBtn = elementsOf(errDom).find((el) => el.type === 'button');
  assert.equal(textOf(retryBtn), 'Retry');

  retryBtn.props.onClick();
  host.flush();
  await settle();
  assert.deepEqual(host.events, [{ name: 'plan_retry', props: { section: 'allowance' } }]);

  const readyDom = expand(view.tree);
  const meter = elementsOf(readyDom).find((el) => el.props?.role === 'meter');
  assert.ok(meter);
  const expectedText = `${formatMoney(4.6, 'USD')} left of ${formatMoney(7, 'USD')}`;
  assert.equal(meter.props['aria-valuenow'], 4.6);
  assert.equal(meter.props['aria-valuemin'], 0);
  assert.equal(meter.props['aria-valuemax'], 7);
  assert.equal(meter.props['aria-valuetext'], expectedText);
  assert.equal(textOf(readyDom).includes(expectedText), true);
  assert.equal(textOf(readyDom).includes(`Until ${shortDayMonth(1798970400000)}. Hand editing and on-device search never spend it.`), true);
  const fill = elementsOf(readyDom).find((el) => el.props?.className === 'wm-settings-fill');
  assert.equal(fill.props.style.width, `${(4.6 / 7) * 100}%`);
  view.unmount();
});

test('the allowance shows its Resets date for free calendar month, handles $0 with no danger color, and refreshes on focus', async (t) => {
  let remaining = '0';
  let calls = 0;
  const host = installHost(t, async () => {
    calls += 1;
    const spent = remaining === '0';
    return { status: 200, body: allowance(spent ? 'subject_exhausted' : 'free', { used: spent ? '0.5' : '0', reserved: '0', remaining, resetsAt: 1793491200000 }) };
  });

  const { AiSection } = await loadScreen('shell/settings/AiSection.jsx');
  const view = renderHook(t, () => AiSection(), { context: { user: { id: 'account-A' } } });
  await settle();
  assert.equal(calls, 1);

  const zeroDom = expand(view.tree);
  assert.equal(textOf(zeroDom).includes(`${formatMoney(0, 'USD')} left of ${formatMoney(0.5, 'USD')}`), true);
  assert.equal(textOf(zeroDom).includes(`Resets ${shortDayMonth(1793491200000)}. Hand editing and on-device search never spend it.`), true);
  const fill = elementsOf(zeroDom).find((el) => el.props?.className === 'wm-settings-fill');
  assert.equal(fill.props.style.width, '0%');
  const hasDanger = elementsOf(zeroDom).some((el) => /danger|failed/.test(`${el.props?.className ?? ''} ${JSON.stringify(el.props?.style ?? {})}`));
  assert.equal(hasDanger, false);

  remaining = '0.5';
  host.focus();
  await settle();
  assert.equal(calls, 2);
  assert.equal(textOf(expand(view.tree)).includes(`${formatMoney(0.5, 'USD')} left of ${formatMoney(0.5, 'USD')}`), true);
  view.unmount();
});

test('the allowance resets to checking and refetches when the signed-in account changes', async (t) => {
  const resolvers = [];
  installHost(t, () => new Promise((resolve) => { resolvers.push(resolve); }));
  const { AiSection } = await loadScreen('shell/settings/AiSection.jsx');
  const authContext = { user: { id: 'account-A' } };
  const view = renderHook(t, () => AiSection(), { context: authContext });
  await settle();

  resolvers[0]({ status: 200, body: allowance('one_subscription', { used: '0', reserved: '0', remaining: '7' }) });
  await settle();
  assert.equal(textOf(expand(view.tree)).includes(`${formatMoney(7, 'USD')} left of ${formatMoney(7, 'USD')}`), true);

  authContext.user = { id: 'account-B' };
  view.redraw();
  assert.equal(textOf(expand(view.tree)).includes('Checking…'), true);
  await settle();
  assert.equal(resolvers.length, 2);
  assert.equal(textOf(expand(view.tree)).includes('Checking…'), true);

  resolvers[1]({ status: 200, body: allowance('free', { used: '0', reserved: '0', remaining: '0.5' }) });
  await settle();
  assert.equal(textOf(expand(view.tree)).includes(`${formatMoney(0.5, 'USD')} left of ${formatMoney(0.5, 'USD')}`), true);
  view.unmount();
});

test('while the store retries a payment and the allowance shown is the free one, the meter\'s note says so and that Talk waits, and no other note changes', async (t) => {
  const served = { body: allowance('free', { used: '0.18', reserved: '0', remaining: '0.32', resetsAt: 1793491200000 }) };
  installHost(t, async () => ({ status: 200, body: served.body }));
  const subscriptions = Object.fromEntries(JSON.parse(readFileSync(
    new URL('../../../../packages/api-contract/subscriptions/subscription.json', import.meta.url), 'utf8')).examples
    .map(({ name, body }) => [name, body]));
  const resets = `Resets ${shortDayMonth(1793491200000)}. Hand editing and on-device search never spend it.`;
  const { AiSection } = await loadScreen('shell/settings/AiSection.jsx');

  const noteFor = async (name) => {
    const view = renderHook(t, () => AiSection(), { context: { user: { id: 'account-A' }, subscriptionStatus: 'ready', subscription: subscriptions[name] } });
    await settle();
    const note = textOf(elementsOf(expand(view.tree)).find((el) => el.props?.className === 'wm-settings-meter-note'));
    view.unmount();
    return note;
  };

  const notes = {};
  for (const name of ['grace', 'on_hold', 'active', 'never_subscribed_line_closed']) notes[name] = await noteFor(name);
  served.body = allowance('one_subscription', { resetsAt: 1793491200000 });
  notes.graceOnWindmillOneAllowance = await noteFor('grace');
  served.body = allowance('one_owner', { resetsAt: 1793491200000 });
  notes.graceOnHeldAllowance = await noteFor('grace');
  assert.deepEqual(notes, {
    grace: 'Free allowance until Apple takes the payment. Talk waits too.',
    on_hold: resets,
    active: resets,
    never_subscribed_line_closed: resets,
    graceOnWindmillOneAllowance: `Until ${shortDayMonth(1793491200000)}. Hand editing and on-device search never spend it.`,
    graceOnHeldAllowance: resets,
  });
});
