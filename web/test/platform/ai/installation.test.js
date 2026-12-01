import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { accessState } from '../../../src/platform/agent/turn.js';
import { AiClient } from '../../../src/platform/ai/client.js';
import { Installation, installationOf } from '../../../src/platform/ai/installation.js';
import { HttpAiTransport } from '../../../src/platform/ai/wire.js';

// One browser's storage and Web Locks, as every tab of it shares them.
function browser(held = {}) {
  const kept = new Map(Object.entries(held));
  const queues = new Map();
  return {
    kept,
    storage: { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => { kept.set(key, value); }, removeItem: (key) => { kept.delete(key); } },
    locks: { request(name, options, run) {
      const turn = (queues.get(name) ?? Promise.resolve()).then(() => run({ name }));
      queues.set(name, turn.catch(() => {}));
      return turn;
    } },
  };
}

// A tab's Coach under a seat: the real client and transport over the installation, each request kept as the server sees it.
function tab({ storage, locks }, seat, serve, timers = globalThis) {
  const requests = [];
  const reports = [];
  const telemetry = { failure: (operation, error, kind) => reports.push(kind ? `${operation}:${kind}` : operation) };
  const fetch = async (url, options) => {
    requests.push({ path: new URL(url).pathname, credentials: options.credentials, headers: options.headers, ...(options.body === undefined ? {} : { body: options.body }) });
    return serve(new URL(url).pathname, options);
  };
  const installation = new Installation({ base: 'https://example.invalid', fetch, storage, locks, telemetry, timers });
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
    { status: 429, code: 'installation_rate_limited', reads: 'installation_rate_limited', state: 'sign-in', reports: [] },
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

test('a browser that cannot keep a credential is issued none, on any page load, and asks in the sign-in state under a code of its own', async () => {
  const serve = (path) => (path === '/v1/ai/installations' ? json(201, { credential: 'A'.repeat(43), bound: false, allowance: {} })
    : path === '/v1/ai/passes' ? json(200, { pass: 'synthetic-pass', expiresIn: 600000 }) : answered());
  const unreadable = () => { throw new DOMException('blocked', 'SecurityError'); };
  const full = () => { throw new DOMException('full', 'QuotaExceededError'); };
  const browsers = {
    blocked: { storage: { getItem: unreadable, setItem() {}, removeItem() {} }, locks: browser().locks },
    absent: { storage: null, locks: browser().locks },
    refusingWrites: { storage: { getItem: () => null, setItem: full, removeItem() {} }, locks: browser().locks },
  };
  const seen = {};
  for (const [name, shared] of Object.entries(browsers)) {
    const answers = [];
    const requests = [];
    const reports = [];
    for (let load = 0; load < 3; load += 1) {
      const coach = tab(shared, 'anon', serve);
      answers.push(await coach.ask(), await coach.ask());
      requests.push(...coach.requests);
      reports.push(...coach.reports);
    }
    seen[name] = { codes: [...new Set(answers.map((answer) => answer.failure.code))], states: [...new Set(answers.map((answer) => accessState(answer.failure)))], requests, reports };
  }
  const refused = { codes: ['installation-unkeepable'], states: ['sign-in'], requests: [], reports: [] };
  assert.deepEqual(seen, { blocked: refused, absent: refused, refusingWrites: refused });
});

test('a credential issued to a browser whose write then fails is not asked with, and the failed write is reported as storage', async () => {
  const kept = new Map();
  const storage = { getItem: (key) => kept.get(key) ?? null, removeItem: (key) => { kept.delete(key); },
    setItem: (key, value) => { if (key === 'windmill:ai-installation') throw new DOMException('full', 'QuotaExceededError'); kept.set(key, value); } };
  const coach = tab({ storage, locks: browser().locks }, 'anon', () => json(201, { credential: 'A'.repeat(43), bound: false, allowance: {} }));
  const answer = await coach.ask();
  assert.deepEqual({ answer, state: accessState(answer.failure), kept: [...kept], reports: coach.reports, paths: coach.requests.map((request) => request.path) },
    { answer: { failure: { source: 'pass', code: 'installation-unkeepable', admission: 'none', allowance: null } }, state: 'sign-in', kept: [], reports: ['ai-installation:storage'], paths: ['/v1/ai/installations'] });
});

test('Stop, or the seat changing as the engine changes it, while the installation is issued stops the question at once and leaves the issue running: the credential it brings is kept, and the next question asks with it', async () => {
  for (const cut of ['stop', 'seat']) {
    const shared = browser();
    let issued = 0;
    let release;
    const arriving = new Promise((resolve) => { release = resolve; });
    const aborted = [];
    const coach = tab(shared, 'anon', async (path, options) => {
      if (path !== '/v1/ai/installations') return path === '/v1/ai/passes' ? json(200, { pass: 'synthetic-pass', expiresIn: 600000 }) : answered();
      issued += 1;
      options.signal.addEventListener('abort', () => aborted.push('issue'), { once: true });
      await arriving;
      return json(201, { credential: 'A'.repeat(43), bound: false, allowance: {} });
    });
    const stop = new AbortController();
    const asking = coach.ask(stop.signal);
    while (issued === 0) await new Promise((resolve) => { setImmediate(resolve); });
    if (cut === 'seat') coach.client.clearPass();
    stop.abort();
    const cutShort = { answer: await asking, kept: [...shared.kept], aborted: [...aborted] };
    release();
    while (shared.kept.size === 0) await new Promise((resolve) => { setImmediate(resolve); });
    const next = await coach.ask();
    assert.deepEqual({ cutShort, next: next.event, issued, kept: [...shared.kept], reports: coach.reports,
      presented: coach.requests.filter((request) => request.path === '/v1/ai/passes').map((request) => request.headers['X-Windmill-Installation']) }, {
      cutShort: { answer: { failure: { source: 'result', code: 'stopped', admission: 'none', allowance: null } }, kept: [], aborted: [] },
      next: 'ended', issued: 1, kept: [['windmill:ai-installation', 'A'.repeat(43)]], reports: [], presented: ['A'.repeat(43)],
    }, cut);
  }
});

test('an issue is cut by its own thirty seconds alone, and reads as a lost connection', async () => {
  const timeouts = [];
  const timers = { setTimeout: (run, ms) => { timeouts.push({ run, ms }); return timeouts.length; }, clearTimeout() {} };
  const shared = browser();
  let asked;
  const reached = new Promise((resolve) => { asked = resolve; });
  const coach = tab(shared, 'anon', (path, options) => new Promise((resolve, reject) => {
    options.signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')), { once: true });
    asked();
  }), timers);
  const asking = coach.ask();
  await reached;
  const limits = timeouts.map((timeout) => timeout.ms);
  timeouts.find((timeout) => timeout.ms === 30_000).run();
  assert.deepEqual({ answer: await asking, limits, kept: [...shared.kept], reports: coach.reports },
    { answer: { failure: { source: 'transport', code: null, admission: 'none', allowance: null } }, limits: [30_000], kept: [], reports: [] });
});

// A page told who the browser is signed in as, over one browser's storage: the bind requests it sends and what it reports.
function signIns(shared, answers) {
  const requests = [];
  const reports = [];
  const installation = new Installation({ base: 'https://example.invalid', ...shared, telemetry: { failure: (operation, error, kind) => reports.push(`${operation}:${kind}`) },
    fetch: async (url, options) => {
      requests.push({ path: new URL(url).pathname, credentials: options.credentials, headers: options.headers, body: options.body });
      const answer = answers.shift();
      if (answer === 'lost') throw new TypeError('synthetic network failure');
      return answer;
    } });
  return { installation, requests, reports };
}

test('an account that arrives is bound the installation the browser holds, with the cookie, once: a settled bind is marked for every later page', async () => {
  const sent = { path: '/v1/ai/installations/bind', credentials: 'include', headers: { 'Content-Type': 'application/json', 'X-Windmill-Installation': 'A'.repeat(43) }, body: '{}' };
  const seen = {};
  for (const [name, answer] of Object.entries({
    bound: () => json(200, { bound: true, allowance: {} }),
    anotherAccounts: () => json(409, { error: 'Anonymous AI access could not be linked.', code: 'installation_bound' }),
    unknown: () => json(401, { error: 'Anonymous AI access could not be linked.', code: 'invalid_installation' }),
  })) {
    const shared = browser({ 'windmill:ai-installation': 'A'.repeat(43) });
    const page = signIns(shared, [answer()]);
    for (let read = 0; read < 3; read += 1) await page.installation.signedInAs('account-a');
    await page.installation.signedInAs(null);
    await page.installation.signedInAs('account-a');
    const later = signIns(shared, []);
    await later.installation.signedInAs('account-a');
    seen[name] = { requests: page.requests, reports: page.reports, kept: [...shared.kept], laterRequests: later.requests };
  }
  const settled = { requests: [sent], reports: [], kept: [['windmill:ai-installation', 'A'.repeat(43)], ['windmill:ai-installation:settled', '1']], laterRequests: [] };
  const none = signIns(browser(), []);
  await none.installation.signedInAs('account-a');
  assert.deepEqual({ seen, none: none.requests }, { seen: { bound: settled, anotherAccounts: settled, unknown: settled }, none: [] });
});

test('a bind the backend fails is reported once and not asked again while the account stays: the next sign-in asks again, and so does the next page', async () => {
  const failing = () => json(503, { error: 'Anonymous AI access could not be linked.', code: 'ai_accounting_unavailable' });
  const shared = browser({ 'windmill:ai-installation': 'A'.repeat(43) });
  const page = signIns(shared, [failing(), failing(), json(200, { bound: false, allowance: {} })]);
  for (let read = 0; read < 6; read += 1) await page.installation.signedInAs('account-a');
  const whileItStayed = { requests: page.requests.length, reports: [...page.reports] };
  await page.installation.signedInAs(null);
  await page.installation.signedInAs('account-a');
  const nextSignIn = { requests: page.requests.length, reports: [...page.reports] };
  const later = signIns(shared, [failing()]);
  await later.installation.signedInAs('account-a');
  assert.deepEqual({ whileItStayed, nextSignIn, nextPage: { requests: later.requests.length, reports: later.reports }, kept: [...shared.kept.keys()] }, {
    whileItStayed: { requests: 1, reports: ['ai-installation:bind'] },
    nextSignIn: { requests: 2, reports: ['ai-installation:bind', 'ai-installation:bind'] },
    nextPage: { requests: 1, reports: ['ai-installation:bind'] },
    kept: ['windmill:ai-installation'],
  });
});

test('a bind refused because the session ended, or by a server that keeps no installations, is quiet; one that finds no answer is asked again at the next read of the account', async () => {
  const seen = {};
  for (const [name, answers] of Object.entries({
    sessionEnded: [json(401, { error: 'Anonymous AI access could not be linked.', code: 'unauthenticated' })],
    noInstallations: [json(503, { error: 'Anonymous AI access could not be linked.', code: 'anonymous_ai_unavailable' })],
    lost: ['lost', json(200, { bound: true, allowance: {} })],
  })) {
    const shared = browser({ 'windmill:ai-installation': 'A'.repeat(43) });
    const page = signIns(shared, answers);
    for (let read = 0; read < 3; read += 1) await page.installation.signedInAs('account-a');
    seen[name] = { requests: page.requests.length, reports: page.reports, settled: shared.kept.has('windmill:ai-installation:settled') };
  }
  assert.deepEqual(seen, { sessionEnded: { requests: 1, reports: [], settled: false }, noInstallations: { requests: 1, reports: [], settled: false },
    lost: { requests: 2, reports: [], settled: true } });
});

test('a sign-in that lands while the first issue is under way binds the credential that issue brings', async () => {
  const shared = browser();
  let release;
  const arriving = new Promise((resolve) => { release = resolve; });
  let issued = 0;
  const coach = tab(shared, 'anon', async (path) => {
    if (path === '/v1/ai/installations') { issued += 1; await arriving; return json(201, { credential: 'A'.repeat(43), bound: false, allowance: {} }); }
    if (path === '/v1/ai/installations/bind') return json(200, { bound: true, allowance: {} });
    return path === '/v1/ai/passes' ? json(200, { pass: 'synthetic-pass', expiresIn: 600000 }) : answered();
  });
  const asking = coach.ask();
  while (issued === 0) await new Promise((resolve) => { setImmediate(resolve); });
  const binding = coach.installation.signedInAs('account-a');
  release();
  await Promise.all([asking, binding]);
  assert.deepEqual({ kept: [...shared.kept], bind: coach.requests.find((request) => request.path === '/v1/ai/installations/bind') }, {
    kept: [['windmill:ai-installation', 'A'.repeat(43)], ['windmill:ai-installation:settled', '1']],
    bind: { path: '/v1/ai/installations/bind', credentials: 'include', headers: { 'Content-Type': 'application/json', 'X-Windmill-Installation': 'A'.repeat(43) }, body: '{}' },
  });
});

test('a page holds one installation for an API base, which reads the browser\'s storage and fetch as they stand at each use', async (t) => {
  const page = installationOf('https://one-page.invalid');
  const kept = new Map([['windmill:ai-installation', 'A'.repeat(43)]]);
  const requests = [];
  for (const [name, value] of Object.entries({
    localStorage: { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => { kept.set(key, value); }, removeItem: (key) => { kept.delete(key); } },
    fetch: async (url, options) => { requests.push(`${options.credentials} ${url}`); return json(200, { bound: true, allowance: {} }); },
  })) {
    const previous = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
    t.after(() => { if (previous) Object.defineProperty(globalThis, name, previous); else delete globalThis[name]; });
  }
  await page.signedInAs('account-a');
  assert.deepEqual({ same: installationOf('https://one-page.invalid') === page, other: installationOf('https://another.invalid') === page, held: await page.credential(), requests, settled: kept.has('windmill:ai-installation:settled') },
    { same: true, other: false, held: 'A'.repeat(43), requests: ['include https://one-page.invalid/v1/ai/installations/bind'], settled: true });
});

test('nothing in the app constructs an installation but the page\'s one accessor', () => {
  const root = new URL('../../../src/', import.meta.url);
  const constructing = readdirSync(root, { recursive: true }).filter((path) => /\.jsx?$/.test(path))
    .filter((path) => /new Installation\(/.test(readFileSync(new URL(path, root), 'utf8')));
  assert.deepEqual(constructing, ['platform/ai/installation.js']);
});
