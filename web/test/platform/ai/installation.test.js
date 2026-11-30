import test from 'node:test';
import assert from 'node:assert/strict';
import { accessState } from '../../../src/platform/agent/turn.js';
import { AiClient } from '../../../src/platform/ai/client.js';
import { Installation } from '../../../src/platform/ai/installation.js';
import { HttpAiTransport } from '../../../src/platform/ai/wire.js';

// One browser's storage and Web Locks, as every tab of it shares them.
function browser(held = {}) {
  const kept = new Map(Object.entries(held));
  const queues = new Map();
  return {
    kept,
    storage: { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => { kept.set(key, value); } },
    locks: { request(name, options, run) {
      const turn = (queues.get(name) ?? Promise.resolve()).then(() => run({ name }));
      queues.set(name, turn.catch(() => {}));
      return turn;
    } },
  };
}

// A tab's Coach under a seat: the real client and transport over the installation, each request kept as the server sees it.
function tab({ storage, locks }, seat, serve) {
  const requests = [];
  const reports = [];
  const telemetry = { failure: (operation, error, kind) => reports.push(kind ? `${operation}:${kind}` : operation) };
  const fetch = async (url, options) => {
    requests.push({ path: new URL(url).pathname, credentials: options.credentials, headers: options.headers, ...(options.body === undefined ? {} : { body: options.body }) });
    return serve(new URL(url).pathname, options);
  };
  const installation = new Installation({ base: 'https://example.invalid', fetch, storage, locks, telemetry });
  const client = new AiClient({ telemetry, transport: new HttpAiTransport({ base: 'https://example.invalid', fetch, seat: () => seat, installation: installation.credential }) });
  const ask = (signal) => client.text({ callId: 'AAAAAAAAAAAAAAAAAAAAAA', request: {}, label: 'other', use: 'vector.coach', version: 1, signal, onText() {} });
  return { requests, reports, installation, client, ask };
}

const json = (status, body) => new Response(JSON.stringify(body), { status });
const answered = () => new Response('id: 1\nevent: ended\ndata: {"stop":"completed","message":{"role":"assistant","parts":[],"carry":""},"charged":"0","allowance":null}\n\n', { headers: { 'Content-Type': 'text/event-stream' } });

test('a signed-out question is issued one installation, asks the pass door with it and no cookie, and calls the AI service on the pass alone', async () => {
  const shared = browser();
  const coach = tab(shared, 'anon', (path) => (path === '/v1/ai/installations' ? json(201, { credential: 'A'.repeat(43), bound: false, allowance: {} })
    : path === '/v1/ai/passes' ? json(200, { pass: 'synthetic-pass', expiresIn: 600000 }) : answered()));
  const first = await coach.ask();
  const second = await coach.ask();
  assert.deepEqual({ events: [first.event, second.event], kept: [...shared.kept], reports: coach.reports, requests: coach.requests }, {
    events: ['ended', 'ended'],
    kept: [['windmill:ai-installation', 'A'.repeat(43)]],
    reports: [],
    requests: [
      { path: '/v1/ai/installations', credentials: 'omit', headers: { 'Content-Type': 'application/json' }, body: '{}' },
      { path: '/v1/ai/passes', credentials: 'omit', headers: { 'Content-Type': 'application/json', 'X-Windmill-Installation': 'A'.repeat(43) }, body: '{"client":"web","use":"vector.coach","version":1}' },
      { path: '/v1/calls/AAAAAAAAAAAAAAAAAAAAAA/text', credentials: 'omit', headers: { Authorization: 'Bearer synthetic-pass', 'Content-Type': 'application/json' }, body: '{}' },
      { path: '/v1/calls/AAAAAAAAAAAAAAAAAAAAAA/text', credentials: 'omit', headers: { Authorization: 'Bearer synthetic-pass', 'Content-Type': 'application/json' }, body: '{}' },
    ],
  });
});

test('a signed-out read issues nothing: with no installation the door is not asked, and with one it is asked on it alone', async () => {
  const allowance = { tier: 'anonymous', period: 'lifetime', limit: '0.25', used: '0', reserved: '0', remaining: '0.25', resetsAt: null, budgetResetsAt: null, code: 'ok',
    capabilities: { text: { large: 'medium', medium: 'medium', small: 'small' }, transcription: false } };
  const serve = (path) => (path === '/v1/ai/passes' ? json(200, { pass: 'synthetic-pass', expiresIn: 600000 }) : json(200, allowance));
  const fresh = tab(browser(), 'anon', serve);
  const holding = tab(browser({ 'windmill:ai-installation': 'A'.repeat(43) }), 'anon', serve);
  assert.deepEqual({
    fresh: [await fresh.client.allowance({ use: 'vector.coach', version: 1 }), fresh.requests, fresh.reports],
    holding: [await holding.client.allowance({ use: 'vector.coach', version: 1 }), holding.requests, holding.reports],
  }, {
    fresh: [{ failure: { source: 'pass', code: 'unauthenticated', admission: 'none', allowance: null } }, [], []],
    holding: [allowance, [
      { path: '/v1/ai/passes', credentials: 'omit', headers: { 'Content-Type': 'application/json', 'X-Windmill-Installation': 'A'.repeat(43) }, body: '{"client":"web","use":"vector.coach","version":1}' },
      { path: '/v1/allowance', credentials: 'omit', headers: { Authorization: 'Bearer synthetic-pass' } },
    ], []],
  });
});

test('two tabs asking at once issue one installation, and a browser without Web Locks issues without one', async () => {
  for (const locks of ['shared', 'none']) {
    const shared = browser();
    let issued = 0;
    const serve = async (path) => {
      if (path !== '/v1/ai/installations') return path === '/v1/ai/passes' ? json(200, { pass: 'synthetic-pass', expiresIn: 600000 }) : answered();
      const credential = String.fromCharCode(65 + issued++).repeat(43);
      await new Promise((resolve) => { setImmediate(resolve); });
      return json(201, { credential, bound: false, allowance: {} });
    };
    const tabs = locks === 'shared' ? [tab(shared, 'anon', serve), tab(shared, 'anon', serve)] : [tab({ ...shared, locks: null }, 'anon', serve)];
    const answers = await Promise.all(tabs.map((coach) => coach.ask()));
    assert.deepEqual({ answers: answers.map((answer) => answer.event), issued, kept: [...shared.kept],
      presented: tabs.map((coach) => coach.requests.find((request) => request.path === '/v1/ai/passes').headers['X-Windmill-Installation']) },
    { answers: tabs.map(() => 'ended'), issued: 1, kept: [['windmill:ai-installation', 'A'.repeat(43)]], presented: tabs.map(() => 'A'.repeat(43)) }, locks);
  }
});

test('an account\'s pass request carries the cookie with the installation the browser holds beside it, and is never issued one', async () => {
  const serve = (path) => (path === '/v1/ai/passes' ? json(200, { pass: 'synthetic-pass', expiresIn: 600000 }) : answered());
  const holding = tab(browser({ 'windmill:ai-installation': 'A'.repeat(43) }), 'bound', serve);
  const without = tab(browser(), 'bound', serve);
  await holding.ask();
  await without.ask();
  assert.deepEqual({ holding: holding.requests[0], without: without.requests[0], paths: without.requests.map((request) => request.path) }, {
    holding: { path: '/v1/ai/passes', credentials: 'include', headers: { 'Content-Type': 'application/json', 'X-Windmill-Installation': 'A'.repeat(43) }, body: '{"client":"web","use":"vector.coach","version":1}' },
    without: { path: '/v1/ai/passes', credentials: 'include', headers: { 'Content-Type': 'application/json' }, body: '{"client":"web","use":"vector.coach","version":1}' },
    paths: ['/v1/ai/passes', '/v1/calls/AAAAAAAAAAAAAAAAAAAAAA/text'],
  });
});

test('each refusal of the issue route ends in an access state Coach already has, and only a defect is reported', async () => {
  const cases = [
    { status: 429, code: 'installation_rate_limited', reads: 'unauthenticated', state: 'sign-in', reports: [] },
    { status: 503, code: 'anonymous_ai_unavailable', reads: 'anonymous_ai_unavailable', state: 'off', reports: [] },
    { status: 503, code: 'ai_accounting_unavailable', reads: 'unavailable', state: 'did-not-answer', reports: [] },
    { status: 503, code: 'unavailable', reads: 'unavailable', state: 'did-not-answer', reports: [] },
    { status: 400, code: 'invalid_client_address', reads: 'invalid_request', state: 'did-not-answer', reports: ['ai-installation:issue'] },
    { status: 409, code: 'installation_already_present', reads: 'invalid_request', state: 'did-not-answer', reports: ['ai-installation:issue'] },
    { status: 400, code: 'invalid_request', reads: 'invalid_request', state: 'did-not-answer', reports: ['ai-installation:issue'] },
    { status: 500, code: 'installation_rate_limited', reads: null, state: 'did-not-answer', reports: [] },
    { status: 502, code: undefined, reads: null, state: 'did-not-answer', reports: [] },
  ];
  for (const { status, code, reads, state, reports } of cases) {
    const shared = browser();
    const coach = tab(shared, 'anon', () => (code ? json(status, { error: 'Anonymous AI access could not be started.', code }) : new Response('<html>', { status })));
    const answer = await coach.ask();
    assert.deepEqual({ answer, state: accessState(answer.failure), reports: coach.reports, kept: [...shared.kept], paths: coach.requests.map((request) => request.path) },
      { answer: { failure: { source: 'pass', code: reads, admission: 'none', allowance: null } }, state, reports, kept: [], paths: ['/v1/ai/installations'] }, `${status} ${code}`);
  }
});

test('an issue the browser cannot read is a reported defect, and one that finds no connection reads as offline', async () => {
  const unreadable = tab(browser(), 'anon', () => json(201, { credential: 'short', bound: false, allowance: {} }));
  const bound = tab(browser(), 'anon', () => json(201, { credential: 'A'.repeat(43), bound: true, allowance: {} }));
  const lost = tab(browser(), 'anon', () => { throw new TypeError('synthetic network failure'); });
  const answers = { unreadable: await unreadable.ask(), bound: await bound.ask(), lost: await lost.ask() };
  assert.deepEqual({ answers, states: Object.values(answers).map((answer) => accessState(answer.failure)), reports: [unreadable.reports, bound.reports, lost.reports] }, {
    answers: {
      unreadable: { failure: { source: 'pass', code: 'invalid-answer', admission: 'none', allowance: null } },
      bound: { failure: { source: 'pass', code: 'invalid-answer', admission: 'none', allowance: null } },
      lost: { failure: { source: 'transport', code: null, admission: 'none', allowance: null } },
    },
    states: ['did-not-answer', 'did-not-answer', 'offline'],
    reports: [['ai-installation:issue'], ['ai-installation:issue'], []],
  });
});

test('a credential the backend refuses, or a copy the browser cannot read, is kept and never replaced by a fresh one', async () => {
  for (const { held, door, code, reports } of [
    { held: 'A'.repeat(43), door: [401, 'invalid_installation'], code: 'invalid_installation', reports: [] },
    { held: 'A'.repeat(43), door: [409, 'device_bound'], code: 'device_bound', reports: [] },
    { held: 'not a credential', door: null, code: 'invalid_installation', reports: ['ai-installation:storage'] },
  ]) {
    const shared = browser({ 'windmill:ai-installation': held });
    const coach = tab(shared, 'anon', () => json(door[0], { error: 'Sign in to continue.', code: door[1] }));
    const answer = await coach.ask();
    assert.deepEqual({ answer, state: accessState(answer.failure), kept: [...shared.kept], reports: coach.reports, paths: coach.requests.map((request) => request.path) },
      { answer: { failure: { source: 'pass', code, admission: 'none', allowance: null } }, state: 'sign-in', kept: [['windmill:ai-installation', held]], reports, paths: door ? ['/v1/ai/passes'] : [] }, held);
  }
});

test('a browser that cannot keep a credential is issued none, and one whose write fails asks with it and holds it while the page stays', async () => {
  const serve = (path) => (path === '/v1/ai/installations' ? json(201, { credential: 'A'.repeat(43), bound: false, allowance: {} })
    : path === '/v1/ai/passes' ? json(200, { pass: 'synthetic-pass', expiresIn: 600000 }) : answered());
  const blocked = tab({ storage: { getItem() { throw new DOMException('blocked', 'SecurityError'); }, setItem() {} }, locks: browser().locks }, 'anon', serve);
  const absent = tab({ storage: null, locks: browser().locks }, 'anon', serve);
  const full = tab({ storage: { getItem: () => null, setItem() { throw new DOMException('full', 'QuotaExceededError'); } }, locks: browser().locks }, 'anon', serve);
  const refused = { blocked: await blocked.ask(), absent: await absent.ask() };
  const asked = [(await full.ask()).event, (await full.installation.credential({ issue: true }))];
  assert.deepEqual({ refused, quiet: [blocked.requests, blocked.reports, absent.requests, absent.reports], asked, reports: full.reports, paths: full.requests.map((request) => request.path) }, {
    refused: { blocked: { failure: { source: 'pass', code: 'unauthenticated', admission: 'none', allowance: null } }, absent: { failure: { source: 'pass', code: 'unauthenticated', admission: 'none', allowance: null } } },
    quiet: [[], [], [], []],
    asked: ['ended', 'A'.repeat(43)],
    reports: ['ai-installation:storage'],
    paths: ['/v1/ai/installations', '/v1/ai/passes', '/v1/calls/AAAAAAAAAAAAAAAAAAAAAA/text'],
  });
});

test('Stop while the installation is issued stops the question without waiting for the network', async () => {
  const shared = browser();
  const stop = new AbortController();
  let entered;
  const waiting = new Promise((resolve) => { entered = resolve; });
  const coach = tab(shared, 'anon', (path, options) => new Promise((resolve, reject) => {
    options.signal.addEventListener('abort', () => reject(new DOMException('Stopped', 'AbortError')), { once: true });
    entered();
  }));
  const asking = coach.ask(stop.signal);
  await waiting;
  stop.abort();
  assert.deepEqual({ answer: await asking, kept: [...shared.kept], reports: coach.reports },
    { answer: { failure: { source: 'result', code: 'stopped', admission: 'none', allowance: null } }, kept: [], reports: [] });
});

test('a sign-in binds the installation the browser holds once, with the cookie; a bind that does not settle is reported and asked again', async () => {
  const bind = async (held, answers) => {
    const requests = [];
    const reports = [];
    const installation = new Installation({ base: 'https://example.invalid', ...browser(held), telemetry: { failure: (operation, error, kind) => reports.push(`${operation}:${kind}`) },
      fetch: async (url, options) => {
        requests.push({ path: new URL(url).pathname, credentials: options.credentials, headers: options.headers, body: options.body });
        const answer = answers.shift();
        if (answer === 'lost') throw new TypeError('synthetic network failure');
        return answer;
      } });
    const settled = [await installation.bind('account-a'), await installation.bind('account-a')];
    return { settled, requests: requests.length, sent: requests[0] ?? null, reports };
  };
  const holding = { 'windmill:ai-installation': 'A'.repeat(43) };
  const sent = { path: '/v1/ai/installations/bind', credentials: 'include', headers: { 'Content-Type': 'application/json', 'X-Windmill-Installation': 'A'.repeat(43) }, body: '{}' };
  assert.deepEqual({
    bound: await bind(holding, [json(200, { bound: true, allowance: {} })]),
    another: await bind(holding, [json(409, { error: 'Anonymous AI access could not be linked.', code: 'installation_bound' })]),
    unknown: await bind(holding, [json(401, { error: 'Anonymous AI access could not be linked.', code: 'invalid_installation' })]),
    none: await bind({}, []),
    failing: await bind(holding, [json(503, { error: 'Anonymous AI access could not be linked.', code: 'ai_accounting_unavailable' }), json(200, { bound: true, allowance: {} })]),
    unbound: await bind(holding, [json(200, { bound: false, allowance: {} }), json(401, { error: 'Sign in to continue.', code: 'unauthenticated' })]),
    off: await bind(holding, [json(503, { error: 'Anonymous AI access could not be linked.', code: 'anonymous_ai_unavailable' }), json(200, { bound: true, allowance: {} })]),
    lost: await bind(holding, ['lost', json(200, { bound: true, allowance: {} })]),
  }, {
    bound: { settled: [undefined, undefined], requests: 1, sent, reports: [] },
    another: { settled: [undefined, undefined], requests: 1, sent, reports: [] },
    unknown: { settled: [undefined, undefined], requests: 1, sent, reports: [] },
    none: { settled: [undefined, undefined], requests: 0, sent: null, reports: [] },
    failing: { settled: [undefined, undefined], requests: 2, sent, reports: ['ai-installation:bind'] },
    unbound: { settled: [undefined, undefined], requests: 2, sent, reports: ['ai-installation:bind', 'ai-installation:bind'] },
    off: { settled: [undefined, undefined], requests: 2, sent, reports: [] },
    lost: { settled: [undefined, undefined], requests: 2, sent, reports: [] },
  });
});
