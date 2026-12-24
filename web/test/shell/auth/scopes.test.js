import test from 'node:test';
import assert from 'node:assert/strict';

import { consentSummary, readScope, summarizeScope } from '../../../src/shell/auth/scopes.js';

test('a scope is read into products and levels, in ladder order', () => {
  const read = readScope('gym:delete roadmap:read gym:read');
  assert.equal(read.accountWide, false);
  assert.deepEqual(read.products, [
    { product: 'gym', label: 'training log', levels: ['read', 'delete'] },
    { product: 'roadmap', label: 'roadmaps', levels: ['read'] },
  ]);
});

// Every token minted before scopes existed carries scope '' — the account-wide grant.
test('an empty scope is the account-wide grant, every level at the servers it is used at', () => {
  for (const stored of ['', '   ', undefined, null]) {
    assert.equal(readScope(stored).accountWide, true);
    assert.equal(summarizeScope(stored, ['roadmap']), 'roadmaps: read, write, delete');
    assert.equal(summarizeScope(stored, ['roadmap', 'gym']), 'roadmaps: read, write, delete · training log: read, write, delete');
  }
});

test('an unreadable scope reads as nothing, never as everything', () => {
  const read = readScope('nonsense roadmap:admin :read gym:');
  assert.equal(read.accountWide, false);
  assert.deepEqual(read.products, []);
  assert.equal(summarizeScope('nonsense', ['gym']), 'Nothing — this grant reaches no product');
});

test('the settings summary keeps every level, delete included, of the products the tool is connected to and no other', () => {
  const scope = 'gym:read gym:delete roadmap:read';
  assert.deepEqual([['roadmap', 'gym'], ['gym'], ['roadmap'], []].map((products) => summarizeScope(scope, products)), [
    'training log: read, delete · roadmaps: read', 'training log: read, delete', 'roadmaps: read', 'Nothing — this grant reaches no product',
  ]);
});

test('an unknown product is named rather than dropped', () => {
  assert.equal(summarizeScope('atlas:write', ['atlas']), 'atlas: write');
});

const drawn = (scope, products) => {
  const { groups, canDelete } = consentSummary(scope, products);
  return { drawn: groups.map(({ product, label, lines }) => [product, label, ...lines.map((line) => `${line.level}: ${line.label}`)]), canDelete };
};

test('the consent card draws every level of an empty scope, a line each, for each server signed in to and no other', () => {
  const roadmap = ['roadmap', 'roadmaps', 'read: See your roadmaps', 'write: Add to and change your roadmaps', 'delete: Delete from your roadmaps'];
  const gym = ['gym', 'training log', 'read: See your training log', 'write: Add to and change your training log', 'delete: Delete from your training log'];
  for (const stored of ['', '   ', undefined, null]) {
    assert.deepEqual(drawn(stored, ['gym']), { drawn: [gym], canDelete: true });
    assert.deepEqual(drawn(stored, ['roadmap', 'gym']), { drawn: [roadmap, gym], canDelete: true });
  }
});

test('the consent card draws a listed scope\'s levels of the server signed in to, and what it can delete is judged there alone', () => {
  const scope = 'roadmap:write gym:read roadmap:read gym:delete journal:read';
  assert.deepEqual(drawn(scope, ['roadmap']), { drawn: [['roadmap', 'roadmaps', 'read: See your roadmaps', 'write: Add to and change your roadmaps']], canDelete: false });
  assert.deepEqual(drawn(scope, ['gym']), { drawn: [['gym', 'training log', 'read: See your training log', 'delete: Delete from your training log']], canDelete: true });
});

test('the consent card draws nothing for an unreadable scope, a scope of another server or a sign-in no server serves, never everything', () => {
  const nothing = { drawn: [], canDelete: false };
  assert.deepEqual([drawn('nonsense roadmap:admin :read gym:', ['roadmap', 'gym']), drawn('gym:read gym:delete', ['roadmap']), drawn('', []), drawn('gym:read', [])],
    [nothing, nothing, nothing, nothing]);
});
