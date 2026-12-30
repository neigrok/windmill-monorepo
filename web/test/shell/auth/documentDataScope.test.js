import test from 'node:test';
import assert from 'node:assert/strict';
import { DocumentDataScope } from '../../../src/shell/auth/documentDataScope.js';

// A replica's engine, whose store names `holder`, or nobody (null) while an account change is under way in it.
function store(holder) {
  return { holder, settledHolder() { return this.holder; } };
}

test('only a usable holder resolves startup; a hint cannot resolve a pending scope', () => {
  const scope = new DocumentDataScope();
  assert.deepEqual(scope.read.getSnapshot(), { epoch: 0, phase: 'pending', owner: null });
  assert.equal(scope.reconcile([null]), false);
  assert.equal(scope.reconcile([{ ...store({ kind: 'account', id: 'hint' }), restoring: Promise.resolve() }]), false);
  assert.equal(scope.reconcile([store({ kind: 'anonymous' })]), true);
  assert.deepEqual(scope.read.getSnapshot(), { epoch: 0, phase: 'ready', owner: { kind: 'anonymous' } });
});

test('a restored account answering again keeps the generation and the owner\'s identity', () => {
  const scope = new DocumentDataScope();
  scope.reconcile([store({ kind: 'account', id: 'A' })]);
  const before = scope.read.getSnapshot();
  scope.reconcile([store({ kind: 'account', id: 'A' })]);
  assert.equal(scope.read.getSnapshot(), before);
  assert.deepEqual(before, { epoch: 0, phase: 'ready', owner: { kind: 'account', id: 'A' } });
});

test('replacement and forced same-owner cleanup fence synchronously, with ticket-bound completion', () => {
  const observed = [];
  const scope = new DocumentDataScope({ invalidate: () => observed.push(scope.read.getSnapshot()) });
  const engine = store({ kind: 'account', id: 'A' });
  scope.reconcile([engine]);
  const first = scope.begin({ kind: 'account', id: 'B' });
  const second = scope.begin({ kind: 'account', id: 'A' });
  assert.equal(scope.reconcile([engine], first), false);
  engine.holder = null;
  assert.equal(scope.reconcile([engine], second), false);
  engine.holder = { kind: 'account', id: 'A' };
  assert.equal(scope.reconcile([engine], second), true);
  assert.deepEqual(observed, [{ epoch: 1, phase: 'changing', owner: { kind: 'account', id: 'B' } }, { epoch: 2, phase: 'changing', owner: { kind: 'account', id: 'A' } }]);
  assert.deepEqual(scope.read.getSnapshot(), { epoch: 2, phase: 'ready', owner: { kind: 'account', id: 'A' } });
});

test('the document\'s data is ready only once every replica has settled on the same owner', () => {
  const scope = new DocumentDataScope();
  const shared = store({ kind: 'account', id: 'A' });
  const rails = store(null);

  const settling = scope.reconcile([shared, rails]);
  rails.holder = { kind: 'anonymous' };
  const disagreeing = scope.reconcile([shared, rails]);
  rails.holder = { kind: 'account', id: 'A' };
  const agreeing = scope.reconcile([shared, rails]);

  assert.deepEqual({ settling, disagreeing, agreeing, snapshot: scope.read.getSnapshot() },
    { settling: false, disagreeing: false, agreeing: true, snapshot: { epoch: 0, phase: 'ready', owner: { kind: 'account', id: 'A' } } });
});
