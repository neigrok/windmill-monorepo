import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import { fetchAllowance } from '../../../src/shell/billing/allowance.js';

// The pass door and the AI service as the test plays them over the page's fetch: each door answers by its path, from the
// contract's own bodies where the test names one, or with a proxy's page where it names `page`, and each request is kept
// with what it sent.
function play(t, { pass, allowance }) {
  const realFetch = global.fetch;
  t.after(() => { global.fetch = realFetch; });
  const requests = [];
  global.fetch = async (url, init) => {
    const { pathname } = new URL(url);
    requests.push({ door: `${init.method} ${pathname}`, credentials: init.credentials, authorization: init.headers.Authorization ?? null,
      body: init.body === undefined ? null : JSON.parse(init.body) });
    const answer = pathname === '/v1/ai/passes' ? pass : allowance;
    if (answer instanceof Error) throw answer;
    return { status: answer.status, json: async () => { if (answer.page) throw new SyntaxError('Unexpected token <'); return answer.body; } };
  };
  return requests;
}

function contract() {
  return JSON.parse(readFileSync(new URL('../../../../packages/api-contract/ai/wire/fixtures.json', import.meta.url)));
}

test('the allowance is the AI service\'s answer, read under a pass for the use it is given, a new pass each read', async (t) => {
  const free = contract().allowances.free;
  const requests = play(t, { pass: { status: 200, body: { pass: 'played-pass', expiresIn: 600_000 } }, allowance: { status: 200, body: free } });
  const reports = [];

  assert.deepEqual(await fetchAllowance({ name: 'gym.coach', version: 1 }, (...report) => reports.push(report)), { status: 'ready', allowance: free });
  assert.deepEqual(await fetchAllowance({ name: 'gym.coach', version: 1 }, (...report) => reports.push(report)), { status: 'ready', allowance: free });

  const asked = [
    { door: 'POST /v1/ai/passes', credentials: 'include', authorization: null, body: { client: 'web', use: 'gym.coach', version: 1 } },
    { door: 'GET /v1/allowance', credentials: 'omit', authorization: 'Bearer played-pass', body: null },
  ];
  assert.deepEqual(requests, [...asked, ...asked]);
  assert.deepEqual(reports, []);
});

test('a Windmill with no pass door runs no AI, so the allowance is disabled, and nothing is reported', async (t) => {
  const requests = play(t, { pass: { status: 404, body: null }, allowance: new Error('the allowance is not asked') });
  const reports = [];
  assert.deepEqual(await fetchAllowance({ name: 'gym.coach', version: 1 }, (...report) => reports.push(report)), { status: 'disabled', allowance: null });
  assert.deepEqual(requests.map((request) => request.door), ['POST /v1/ai/passes']);
  assert.deepEqual(reports, []);
});

test('a Windmill whose products name no AI use reads no allowance: it is disabled, and nothing is asked', async (t) => {
  const requests = play(t, { pass: new Error('the pass is not asked'), allowance: new Error('the allowance is not asked') });
  const reports = [];
  assert.deepEqual(await fetchAllowance(null, (...report) => reports.push(report)), { status: 'disabled', allowance: null });
  assert.deepEqual({ requests, reports }, { requests: [], reports: [] });
});

test('every other failure is an error; what the client could not read and an outage of either door are reported, under the door and its status', async (t) => {
  const fixtures = contract();
  const refused = (code) => fixtures.refusals.find((refusal) => refusal.body.code === code);
  const passed = { status: 200, body: { pass: 'played-pass', expiresIn: 600_000 } };
  const unasked = new Error('the allowance is not asked');
  const cases = [
    ['the service\'s ledger is unavailable', { pass: passed, allowance: refused('accounting_unavailable') }, []],
    ['the service limits the rate', { pass: passed, allowance: refused('rate_limited') }, []],
    ['the pass door is unavailable', { pass: { status: 503, body: { code: 'unavailable', error: 'AI is unavailable.' } }, allowance: unasked }, []],
    ['no connection', { pass: new TypeError('Failed to fetch'), allowance: new TypeError('Failed to fetch') }, []],
    ['the session lapsed', { pass: { status: 401, body: { code: 'unauthenticated', error: 'Sign in.' } }, allowance: unasked }, []],
    ['the service answers no allowance', { pass: passed, allowance: { status: 200, body: { status: 'ok' } } }, [['answer', 200]]],
    ['the service answers a refusal it names a defect', { pass: passed, allowance: refused('invalid_request') }, [['answer', 400]]],
    ['the pass door answers no pass', { pass: { status: 200, body: { token: 'played-pass' } }, allowance: unasked }, [['pass', 200]]],
    ['a proxy\'s page stands in for the pass door', { pass: { status: 502, page: true }, allowance: unasked }, [['pass', 502]]],
    ['the pass door fails with no refusal', { pass: { status: 500, body: { error: 'Internal error' } }, allowance: unasked }, [['pass', 500]]],
    ['a proxy\'s page stands in for the AI service', { pass: passed, allowance: { status: 502, page: true } }, [['answer', 502]]],
    ['the AI service fails with no refusal', { pass: passed, allowance: { status: 500, body: { error: 'Internal error' } } }, [['answer', 500]]],
  ];
  for (const [name, doors, expectedReports] of cases) {
    await t.test(name, async (t) => {
      play(t, doors);
      const reports = [];
      assert.deepEqual(await fetchAllowance({ name: 'gym.coach', version: 1 }, (...report) => reports.push(report)), { status: 'error', allowance: null });
      assert.deepEqual(reports, expectedReports);
    });
  }
});
