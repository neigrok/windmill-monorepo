import test from 'node:test';
import assert from 'node:assert/strict';

import { HttpTreeRepository } from '../../../../src/products/roadmap/persistence/HttpTreeRepository.js';
import { Opening } from '../../../../src/products/roadmap/model/Opening.js';
import { BoundaryFailure } from '../../../../src/products/roadmap/reportFailure.js';

const BASE = 'http://backend.test';

async function withFetch(handler, run) {
  const real = globalThis.fetch;
  const calls = [];
  globalThis.fetch = async (url, init) => {
    calls.push({ url, init });
    return handler(url, init);
  };
  try {
    return await run(calls);
  } finally {
    globalThis.fetch = real;
  }
}

const ok = (body) => ({ ok: true, status: 200, json: async () => body });
const status = (code, body = {}) => ({ ok: false, status: code, json: async () => body });

const SEEDED = {
  id: 't_1',
  title: 'Learn to sail',
  nodes: [
    { id: 'a', label: 'Rigging', prerequisites: [], status: 'complete' },
    { id: 'b', label: 'Tacking', prerequisites: ['a'], status: 'active' },
    { id: 'c', label: 'Solo sail', prerequisites: ['b'] },
  ],
};

test('a repository without a tree id refuses to exist — there is no default roadmap', () => {
  assert.throws(() => new HttpTreeRepository({ baseUrl: BASE }), /requires a treeId/);
});

// A request that fails to reach the server, under the page's visibility and the browser's belief about the network.
async function loseRequest({ visibility = 'visible', onLine = true, failure = new TypeError('Failed to fetch'), abortFirst = false } = {}) {
  const realNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  const realDocument = Object.getOwnPropertyDescriptor(globalThis, 'document');
  Object.defineProperty(globalThis, 'navigator', { value: { onLine }, configurable: true });
  Object.defineProperty(globalThis, 'document', { value: { visibilityState: visibility }, configurable: true });
  const reported = [];
  const wanted = new AbortController();
  if (abortFirst) wanted.abort();
  try {
    await withFetch((_url, init) => {
      assert.equal(init.signal, wanted.signal);
      throw failure;
    }, async () => {
      const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1', reportFailure: (operation) => reported.push(operation) });
      await assert.rejects(() => repo.loadProgress(SEEDED, { signal: wanted.signal }), (error) => error instanceof BoundaryFailure && error.cause === failure);
    });
    return reported;
  } finally {
    if (realNavigator) Object.defineProperty(globalThis, 'navigator', realNavigator);
    else delete globalThis.navigator;
    if (realDocument) Object.defineProperty(globalThis, 'document', realDocument);
    else delete globalThis.document;
  }
}

test('a read of the marks lost while the page is visible, online and still waiting reports', async () => {
  assert.deepEqual(await loseRequest(), ['roadmap-progress-load']);
});

test('a read of the marks lost offline, behind a hidden page, or aborted because nobody wants it reports nothing', async () => {
  const abort = Object.assign(new Error('The operation was aborted.'), { name: 'AbortError' });
  assert.deepEqual([
    await loseRequest({ onLine: false }),
    await loseRequest({ visibility: 'hidden' }),
    await loseRequest({ failure: abort }),
    await loseRequest({ abortFirst: true }),
  ], [[], [], [], []]);
});

test('loadProgress folds the server frame into the overlay to open at, credentialed', async () => {
  const body = {
    marks: [
      { node: 'a', status: 'complete', at: '900:0:r_phone', markedAt: 1700000000000 },
      { node: 'b', status: 'active', at: '910:0:r_phone', markedAt: 1700000600000 },
      { node: 'c', status: 'none', at: '920:0:r_phone', markedAt: 1700000700000 },
    ],
  };
  await withFetch(() => ok(body), async (calls) => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1' });
    assert.deepEqual(await repo.loadProgress(SEEDED), {
      completed: new Set(['a']),
      completedAt: { a: 1700000000000 },
      server: true,
      subtrees: new Map(),
    });
    assert.deepEqual(calls, [{ url: 'http://backend.test/v1/trees/t_1/progress', init: { credentials: 'include', signal: undefined } }]);
  });
});

test('loadProgress reads what the server says each subtree the steps own has come to, beside the marks or the seeds', async () => {
  const subtrees = [
    { node: 'a', tree: 't_a', done: 2, total: 2 },
    { node: 'b', tree: 't_b', done: 1, total: 3 },
    { node: 'c', tree: 't_c', done: 0, total: 0 },
    { node: 'd', tree: 't_d' },
    { tree: 't_e', done: 1, total: 1 },
    null,
  ];
  const told = new Map([
    ['a', Opening.owned({ id: 't_a', done: 2, total: 2, state: 'complete' })],
    ['b', Opening.owned({ id: 't_b', done: 1, total: 3, state: 'open' })],
    ['c', Opening.owned({ id: 't_c', done: 0, total: 0, state: 'open' })],
    ['d', Opening.owned({ id: 't_d' })],
  ]);
  await withFetch(() => ok({ marks: [{ node: 'b', status: 'complete', at: '900:0:r_phone', markedAt: 1700000000000 }], subtrees }), async () => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1' });
    assert.deepEqual(await repo.loadProgress(SEEDED), { completed: new Set(['b']), completedAt: { b: 1700000000000 }, server: true, subtrees: told });
  });
  await withFetch(() => ok({ marks: [], subtrees }), async () => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1' });
    assert.deepEqual(await repo.loadProgress(SEEDED), { completed: new Set(['a']), completedAt: {}, server: false, subtrees: told });
  });
});

test('loadProgress falls back to the document seeds when the server holds no marks', async () => {
  await withFetch(() => ok({ marks: [] }), async () => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1' });
    assert.deepEqual(await repo.loadProgress(SEEDED), {
      completed: new Set(['a']),
      completedAt: {},  // an authored seed status is nobody's mark, at no instant we know
      server: false,
      subtrees: new Map(),
    });
  });
});

test('a lone cleared register still reads as a real overlay, not as "the server knows nothing"', async () => {
  await withFetch(() => ok({ marks: [{ node: 'a', status: 'none', at: '900:0:r_a', markedAt: 1 }] }), async () => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1' });
    const overlay = await repo.loadProgress(SEEDED);
    assert.equal(overlay.server, true);           // NOT the seeds: 'a' was cleared on purpose
    assert.deepEqual(overlay.completed, new Set());
  });
});

test('loadActivity carries the cursor and the cap, and a miss is silence, not a throw', async () => {
  await withFetch(() => ok({ events: [{ id: 'e1', verb: 'added' }] }), async (calls) => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1' });
    assert.deepEqual(await repo.loadActivity({ since: 7, limit: 50 }), [{ id: 'e1', verb: 'added' }]);
    assert.deepEqual(calls, [{ url: 'http://backend.test/v1/trees/t_1/activity?since=7&limit=50', init: { credentials: 'include', signal: undefined } }]);
  });
  await withFetch(() => ok({}), async () => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1' });
    assert.deepEqual(await repo.loadActivity(), []);
  });
  await withFetch(() => status(500), async () => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1' });
    assert.deepEqual(await repo.loadActivity(), []);
  });
  await withFetch(() => { throw new Error('offline'); }, async () => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1' });
    assert.deepEqual(await repo.loadActivity(), []);
  });
});

// A repository's reads under one answer for every read, and what each reported.
async function answering(answer, run) {
  const reported = [];
  await withFetch(answer, async () => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1', reportFailure: (operation) => reported.push(operation) });
    await run(repo);
  });
  return reported;
}

const notJson = () => ({ ok: true, status: 200, json: async () => { throw new SyntaxError('Unexpected token <'); } });

test('marks that fail report and throw a judged failure, rather than opening on a false count', async () => {
  for (const answer of [() => status(500), notJson]) {
    const reported = await answering(answer, async (repo) => {
      await assert.rejects(() => repo.loadProgress(SEEDED), (error) => error instanceof BoundaryFailure);
    });
    assert.deepEqual(reported, ['roadmap-progress-load']);
  }
});

test('marks refused or lost unwatched throw without reporting', async () => {
  const reported = await answering(() => status(403), async (repo) => {
    await assert.rejects(() => repo.loadProgress(SEEDED), (error) => error instanceof BoundaryFailure);
  });
  assert.deepEqual(reported, []);
  const lost = await answering(() => { throw new TypeError('Failed to fetch'); }, async (repo) => {
    await assert.rejects(() => repo.loadProgress(SEEDED), (error) => error instanceof BoundaryFailure);
  });
  assert.deepEqual(lost, []);
});

test('an owner naming its operation reports the marks under it too', async () => {
  const reported = [];
  await withFetch(() => status(500), async () => {
    const repo = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1', operation: 'roadmap-export-load', reportFailure: (operation) => reported.push(operation) });
    await assert.rejects(() => repo.loadProgress(SEEDED), (error) => error instanceof BoundaryFailure);
  });
  assert.deepEqual(reported, ['roadmap-export-load']);
});

test('a failed activity read reports and costs only the feed, even a 200 that is not JSON', async () => {
  for (const answer of [() => status(500), notJson]) {
    const reported = await answering(answer, async (repo) => {
      assert.deepEqual(await repo.loadActivity(), []);
    });
    assert.deepEqual(reported, ['roadmap-activity-load']);
  }
  const refused = await answering(() => status(403), async (repo) => {
    assert.deepEqual(await repo.loadActivity(), []);
  });
  assert.deepEqual(refused, []);
});

test('loadProgress keeps the mark the server derives at the unset stamp on a step opening a completed roadmap, reporting nothing', async () => {
  const answer = {
    marks: [{ node: 'b', status: 'complete', at: '0:0:', markedAt: 1700000000000 }],
    subtrees: [{ node: 'b', tree: 't_b', done: 3, total: 3 }],
  };

  const reported = await answering(() => ok(answer), async (repo) => {
    assert.deepEqual(await repo.loadProgress(SEEDED), {
      completed: new Set(['b']),
      completedAt: { b: 1700000000000 },
      server: true,
      subtrees: new Map([['b', Opening.owned({ id: 't_b', done: 3, total: 3, state: 'complete' })]]),
    });
  });

  assert.deepEqual(reported, []);
});

test('loadProgress keeps every valid mark around an invalid legacy row and reports only static failure metadata', async () => {
  await withFetch(() => ok({ marks: [
    { node: 'a', status: 'complete', at: '5:0:server', markedAt: 5 },
    { node: 'private-invalid-node', status: 'complete', at: '0:1:' },
    { node: 'b', status: 'complete', at: '6:0:server', markedAt: 6 },
  ] }), async () => {
    const reports = [];
    const repository = new HttpTreeRepository({ baseUrl: BASE, treeId: 't_1',
      reportFailure: (operation, error, tags) => reports.push({ operation, error, tags }) });
    assert.deepEqual(await repository.loadProgress(SEEDED), { completed: new Set(['a', 'b']), completedAt: { a: 5, b: 6 }, server: true, subtrees: new Map() });
    assert.deepEqual(reports.map(({ operation, error, tags }) => ({ operation, message: error.message, stack: !!error.stack, tags })),
      [{ operation: 'roadmap-sync-progress-mark', message: 'Roadmap progress mark invalid', stack: true, tags: { lane: 'progress' } }]);
  });
});
