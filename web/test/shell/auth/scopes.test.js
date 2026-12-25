import test from 'node:test';
import assert from 'node:assert/strict';

import { rowsAsked, rowsOpened, writtenScope } from '../../../src/shell/auth/scopes.js';

test('a scope opens the levels it names of each product, in the order they are shown, and nothing for a word this build does not know', () => {
  const opened = ['gym:delete  roadmap:read gym:read', 'roadmap:read roadmap:write roadmap:delete', 'openid offline_access roadmap:admin :read gym: journal:read', '']
    .map((scope) => rowsOpened(scope).map(({ product, levels }) => `${product}: ${levels.join(', ')}`));
  assert.deepEqual(opened, [['roadmap: read', 'gym: read, delete'], ['roadmap: read, write, delete'], [], []]);
});

test('a sign-in that names no scope asks for everything, one that names some asks for those alone, and what is allowed is written out in one order', () => {
  const written = ['', '   ', 'gym:delete openid roadmap:write gym:read', 'openid offline_access'].map((scope) => writtenScope(rowsAsked(scope)));
  assert.deepEqual(written, [
    'roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete',
    'roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete',
    'roadmap:write gym:read gym:delete',
    '',
  ]);
});
