// An agent at the one address (docs/foundation/agents-gateway.md) as one meets it: the official SDK's client, with the SDK's
// own OAuth provider, told the address alone. Its person opens what it asks them to in Chromium, signed in to their account,
// and answers on the consent page.
//
// On the local stack: agents_stack.py. At any other Windmill, with a throwaway account's session in a file, {"token": "…"}:
//   npm ci --prefix web && npm ci --prefix tools/agents-e2e
//   WM_AGENTS_E2E_ORIGIN=https://… WM_AGENTS_E2E_SESSION=<file> node --test tools/agents-e2e/agents.e2e.mjs
// It reads the account's products, writes nothing to them and takes away each connection it made; the server forgets the
// names its agents registered after 30 days. Only a stack has a server to stop and rows to age, so those cases are skipped
// elsewhere.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { after, test } from 'node:test';
import { setTimeout as pause } from 'node:timers/promises';

import { UnauthorizedError } from '@modelcontextprotocol/sdk/client/auth.js';
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { StreamableHTTPClientTransport } from '@modelcontextprotocol/sdk/client/streamableHttp.js';
import { InMemoryOAuthClientProvider } from '@modelcontextprotocol/sdk/examples/client/simpleOAuthClientProvider.js';

const { chromium } = createRequire(new URL('../../web/package.json', import.meta.url))('playwright');

const ORIGIN = process.env.WM_AGENTS_E2E_ORIGIN;
const CONTROL = process.env.WM_AGENTS_E2E_CONTROL;
const SESSION = JSON.parse(readFileSync(process.env.WM_AGENTS_E2E_SESSION, 'utf8')).token;

// Where an agent on this computer hears its answer. Nothing listens there: the person's browser says what was brought.
const CALLBACK = 'http://127.0.0.1:18699/callback';
const BOTH = 'roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete';
const RESOURCE_DOCUMENT = '/.well-known/oauth-protected-resource/mcp';
const SERVER_DOCUMENT = '/.well-known/oauth-authorization-server';
const TURNED_AWAY = `POST /mcp 401 Bearer resource_metadata="${ORIGIN}${RESOURCE_DOCUMENT}"`;
// What an agent meets at every sign-in and renewal before it speaks to the server that issues its tokens.
const FOUND = [TURNED_AWAY, `GET ${RESOURCE_DOCUMENT} 200`, `GET ${SERVER_DOCUMENT} 200`];

const elsewhere = !CONTROL && 'only a stack can be told to do this';

const browser = await chromium.launch();
const person = await browser.newContext({ locale: 'en-US' });
person.setDefaultTimeout(20_000);
await person.addCookies([{ name: 'wm_session', value: SESSION, url: ORIGIN }]);
await person.route(`${CALLBACK}?*`, (route) => route.fulfill({ body: 'The agent has its answer.' }));
after(() => browser.close());

async function asPerson(method, path, body) {
  const headers = { Authorization: `Bearer ${SESSION}`, 'Content-Type': 'application/json' };
  const answer = await fetch(ORIGIN + path, { method, headers, body: JSON.stringify(body) });
  assert.ok(answer.ok, `${method} ${path} ${answer.status}`);
  return answer.status === 204 ? null : answer.json();
}

// The agent's row in Settings.
async function connection(agent) {
  const { grants } = await asPerson('GET', '/v1/oauth/grants');
  return grants.find(({ clientId }) => clientId === agent.id);
}

async function stack(act) {
  const answer = await fetch(CONTROL + act, { method: 'POST' });
  assert.equal(answer.status, 204, act);
}

// The person opens the address an agent asks them to, does `answer` on the page they are led to, and this is what their
// browser then brings the agent. One that leads them back by itself has asked them nothing.
async function opened(address, answer = () => {}) {
  const page = await person.newPage();
  const brought = page.waitForRequest((request) => request.url().startsWith(CALLBACK), { timeout: 45_000 });
  await Promise.all([brought, page.goto(address.href).then(() => answer(page))]);

  const { state, ...told } = Object.fromEntries(new URL((await brought).url()).searchParams);
  assert.equal(state, address.searchParams.get('state'));
  await page.close();
  return told;
}

// The code an agent gets for its tokens when its person turns the products in `off` off and allows the rest.
async function allow(address, ...off) {
  const { code } = await opened(address, async (page) => {
    for (const product of off) await page.getByRole('switch', { name: product }).press('Space');
    await page.getByRole('button', { name: 'Allow', exact: true }).click();
  });
  return code;
}

// The SDK's provider, with what one that lasts adds: a state of its own, and it lets go of what it is told is spent.
class Provider extends InMemoryOAuthClientProvider {
  state() {
    return randomUUID();
  }

  invalidateCredentials(what) {
    if (what === 'all') this.saveClientInformation(undefined);
    this.saveTokens(undefined);
  }
}

class Agent {
  constructor(t, name, scope) {
    this.name = name;
    this.met = [];         // every exchange of its own, but the stream it offers to hold, which the gateway declines
    this.faults = {};      // by path, what befalls its next request there: called with the one that sends it
    this.provider = new Provider(CALLBACK, { client_name: name, redirect_uris: [CALLBACK], scope }, (address) => { this.address = address; });
    t.after(async () => {
      await this.client?.close();
      if (this.id) await asPerson('DELETE', `/v1/oauth/grants/${this.id}`);
    });
  }

  get id() {
    return this.provider.clientInformation()?.client_id;
  }

  async send(url, init) {
    const { pathname } = new URL(url);
    const fault = this.faults[pathname] ?? ((sent) => sent());
    delete this.faults[pathname];

    const answer = await fault(() => fetch(url, init));
    const exchange = [init?.method ?? 'GET', pathname, answer.status, answer.headers.get('www-authenticate')];
    if (exchange[0] !== 'GET' || pathname !== '/mcp') this.met.push(exchange.filter(Boolean).join(' '));
    return answer;
  }

  async connect() {
    this.transport = new StreamableHTTPClientTransport(new URL(`${ORIGIN}/mcp`), {
      authProvider: this.provider, fetch: (url, init) => this.send(url, init) });
    this.client = new Client({ name: this.name, version: '1' });
    await this.client.connect(this.transport);
  }

  // `attempt` is turned away, and the address the agent then opens for its person is the answer.
  async asksToSignIn(attempt = () => this.connect()) {
    this.address = null;
    await assert.rejects(attempt, UnauthorizedError);
    return this.address;
  }

  async signIn(...off) {
    const code = await allow(await this.asksToSignIn(), ...off);
    await this.transport.finishAuth(code);
  }

  async tools() {
    const { tools } = await this.client.listTools();
    const count = (product) => tools.filter(({ name }) => name.startsWith(`${product}_`)).length;
    assert.equal(tools.length, count('roadmap') + count('gym'));
    return { roadmap: count('roadmap'), gym: count('gym') };
  }

  call(name) {
    return this.client.callTool({ name, arguments: {} });
  }

  // A disconnection reaches the products a moment after the person is told of it.
  async callsUntilTurnedAway(name, within) {
    for (const end = Date.now() + within; Date.now() < end; await pause(100)) {
      this.met = [];
      await this.call(name);
    }
  }
}

test('an agent nobody knows signs in by what its first answer tells it, and calls each product', async (t) => {
  const agent = new Agent(t, 'Big agent');

  const address = await agent.asksToSignIn();
  assert.deepEqual(agent.met, [...FOUND, 'POST /oauth/register 201']);

  await agent.transport.finishAuth(await allow(address));
  await agent.connect();
  assert.deepEqual(await agent.tools(), { roadmap: 19, gym: 24 });
  assert.ok(!(await agent.call('roadmap_list_trees')).isError);
  assert.ok(!(await agent.call('gym_list_routines')).isError);

  const { name, scope, products } = await connection(agent);
  assert.deepEqual({ name, scope, products }, { name: 'Big agent', scope: BOTH, products: ['roadmap', 'gym'] });
});

test('one allowed Gym alone is given its tools, and is told in words why it has no other', async (t) => {
  const agent = new Agent(t, 'Gym agent');
  await agent.signIn('Roadmap');
  await agent.connect();

  assert.deepEqual(await agent.tools(), { roadmap: 0, gym: 24 });

  agent.met = [];
  const { isError, content: [{ text }] } = await agent.call('roadmap_list_trees');
  assert.deepEqual({ isError, text }, { isError: true, text: 'roadmap_list_trees: this connection was not granted '
    + 'roadmap:read, so it cannot run this tool. Reconnect and approve that level.' });
  assert.deepEqual(agent.met, ['POST /mcp 200']);
});

// The consent page of today writes out what it allows. One from before it, open in a browser still, posts the nothing that
// the agent named.
test('one allowed with nothing named is given each product by name', async (t) => {
  const agent = new Agent(t, 'Plain agent');
  const { headers } = await fetch(await agent.asksToSignIn(), { redirect: 'manual' });
  const asked = Object.fromEntries(new URLSearchParams(headers.get('location').split('?')[1]));
  assert.equal(asked.scope, '');

  const { redirect } = await asPerson('POST', '/v1/oauth/decision', { ...asked, approve: true });
  await agent.transport.finishAuth(new URL(redirect).searchParams.get('code'));

  assert.equal(agent.provider.tokens().scope, BOTH);
  const { scope, products } = await connection(agent);
  assert.deepEqual({ scope, products }, { scope: BOTH, products: ['roadmap', 'gym'] });
});

test('one that asks for an old address is refused before anybody is asked', async (t) => {
  const agent = new Agent(t, 'Old agent');
  agent.provider.validateResourceURL = async () => new URL(`${ORIGIN}/roadmap/mcp`);

  assert.deepEqual(await opened(await agent.asksToSignIn()), {
    error: 'invalid_target', error_description: `access is granted to ${ORIGIN}/mcp alone` });
});

test('one that asks only for what Windmill does not have is refused before anybody is asked', async (t) => {
  const agent = new Agent(t, 'Strange agent', 'calendar:read');

  assert.deepEqual(await opened(await agent.asksToSignIn()), {
    error: 'invalid_scope', error_description: `a scope names any of ${BOTH}` });
});

// Two computers of a person's may hold tokens of one connection.
test('one signed in again for Gym alone is narrowed in the tokens it already had', async (t) => {
  const agent = new Agent(t, 'Narrowed agent');
  await agent.signIn();
  const first = agent.provider.tokens();
  agent.provider.saveTokens(undefined);
  await agent.signIn('Roadmap');

  agent.provider.saveTokens(first);
  await agent.connect();
  assert.deepEqual(await agent.tools(), { roadmap: 0, gym: 24 });
});

// An agent whose access token has just run out. It lives an hour, so a stack shortens this one's life to a few seconds, in
// which a product hears of it; elsewhere the agent holds one nobody knows, which it is told of in the same words.
async function runOut(t, name) {
  const agent = new Agent(t, name);
  await agent.signIn();
  if (CONTROL) await stack('/tokens/shorten');
  await agent.connect();
  assert.ok(!(await agent.call('gym_list_routines')).isError);

  if (CONTROL) await pause(3500);
  else agent.provider.saveTokens({ ...agent.provider.tokens(), access_token: 'one nobody knows' });
  agent.address = null;
  agent.met = [];
  return agent;
}

test('one whose access token runs out renews it and goes on, and nobody is asked', async (t) => {
  const agent = await runOut(t, 'Long agent');
  const first = agent.provider.tokens();

  assert.ok(!(await agent.call('gym_list_routines')).isError);
  assert.deepEqual(agent.met, [...FOUND, 'POST /oauth/token 200', 'POST /mcp 200']);
  assert.equal(agent.address, null);
  const renewed = agent.provider.tokens();
  assert.ok(renewed.access_token !== first.access_token && renewed.refresh_token !== first.refresh_token);
  assert.equal(renewed.scope, BOTH);
});

test('one disconnected in Settings is turned away at its next call and may be allowed again', async (t) => {
  const agent = new Agent(t, 'Quiet agent');
  await agent.signIn();
  await agent.connect();
  assert.ok(!(await agent.call('gym_list_routines')).isError);

  await asPerson('DELETE', `/v1/oauth/grants/${agent.id}`);
  const address = await agent.asksToSignIn(() => agent.callsUntilTurnedAway('gym_list_routines', 10_000));
  assert.deepEqual(agent.met, [...FOUND, 'POST /oauth/token 400', ...FOUND.slice(1)]);

  await agent.transport.finishAuth(await allow(address, 'Roadmap'));
  await agent.connect();
  assert.deepEqual(await agent.tools(), { roadmap: 0, gym: 24 });
});

test('one whose renewal finds the server being replaced waits for the new one, and nobody is asked', {
  skip: elsewhere }, async (t) => {
  const agent = await runOut(t, 'Waiting agent');

  agent.faults['/oauth/token'] = async (send) => {
    await stack('/server/stop');
    const [answer] = await Promise.all([send(), pause(2000).then(() => stack('/server/start'))]);
    return answer;
  };
  assert.ok(!(await agent.call('gym_list_routines')).isError);
  assert.deepEqual(agent.met, [...FOUND, 'POST /oauth/token 200', 'POST /mcp 200']);
  assert.equal(agent.address, null);
});

// Longer than the edge waits. The SDK's client opens the sign-in page whenever it cannot renew. The tokens it has it keeps, so
// it needs nobody at its next call.
test('one whose renewal finds the server gone for longer goes on by itself once it is back', {
  skip: elsewhere }, async (t) => {
  const agent = await runOut(t, 'Patient agent');

  agent.faults['/oauth/token'] = async (send) => {
    await stack('/server/stop');
    return send();
  };
  assert.ok(await agent.asksToSignIn(() => agent.call('gym_list_routines')));
  assert.deepEqual(agent.met, [...FOUND, 'POST /oauth/token 502']);

  await stack('/server/start');
  agent.address = null;
  agent.met = [];
  assert.ok(!(await agent.call('gym_list_routines')).isError);
  assert.deepEqual(agent.met, [...FOUND, 'POST /oauth/token 200', 'POST /mcp 200']);
  assert.equal(agent.address, null);
});

// Its refresh token is spent and the new pair is lost with the answer, so a person is asked once more.
test('one that never hears it was renewed is allowed again, as the same connection', async (t) => {
  const agent = await runOut(t, 'Unlucky agent');

  agent.faults['/oauth/token'] = async (send) => {
    await send();
    throw new TypeError('fetch failed');
  };
  await agent.asksToSignIn(() => agent.call('gym_list_routines'));
  agent.met = [];
  const address = await agent.asksToSignIn(() => agent.call('gym_list_routines'));
  assert.deepEqual(agent.met, [...FOUND, 'POST /oauth/token 400', ...FOUND.slice(1)]);

  const { grantedMs } = await connection(agent);
  await agent.transport.finishAuth(await allow(address));
  assert.ok(!(await agent.call('gym_list_routines')).isError);
  assert.equal((await connection(agent)).grantedMs, grantedMs);
});

test('one that signed in at an old address is asked to sign in again', { skip: elsewhere }, async (t) => {
  const agent = new Agent(t, 'Early agent');
  await agent.signIn();
  await stack('/tokens/bind-to-old-address');

  agent.met = [];
  await agent.asksToSignIn();
  assert.deepEqual(agent.met, [...FOUND, 'POST /oauth/token 400', ...FOUND.slice(1)]);
});
