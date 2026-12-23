import test from 'node:test';
import assert from 'node:assert/strict';
import { endSession, fetchMe } from '../../../src/shell/auth/AuthClient.js';

test('a read of the account answers its session and the replica under each key the device\'s rails name, null where the server names none, and one that names no session is a blip', async (t) => {
  const user = { id: 'A', name: 'John Doe' };
  const pushedReplicaKeys = ['roadmapReplica', 'journalReplica', 'gymReplica'];
  const answers = [
    { user, session: 'ses_first', roadmapReplica: 'rp_00000000000000000000000000000001', journalReplica: null, otherReplica: 'rp_00000000000000000000000000000002' },
    { user, roadmapReplica: null, journalReplica: null, gymReplica: null },
  ];
  t.mock.method(globalThis, 'fetch', async () => ({ ok: true, status: 200, json: async () => answers.shift() }));

  assert.deepEqual([await fetchMe({ pushedReplicaKeys }), await fetchMe({ pushedReplicaKeys })], [
    { user, session: 'ses_first', pushedReplicas: { roadmapReplica: 'rp_00000000000000000000000000000001', journalReplica: null, gymReplica: null } },
    undefined,
  ]);
});

test('a session is ended by its id, one that ended before or that this browser can no longer prove is ended too, and any other answer leaves it owed', async (t) => {
  const asked = [], outcomes = {};
  let status;
  t.mock.method(globalThis, 'fetch', async (url, { method }) => {
    asked.push(`${method} ${new URL(url).pathname}`);
    return { ok: status < 300, status };
  });

  for (status of [204, 401, 404, 429, 500]) outcomes[status] = await endSession('ses_first').then(() => 'ended', (error) => `${error.code} ${error.status}`);

  assert.deepEqual({ asked: [...new Set(asked)], outcomes },
    { asked: ['DELETE /v1/sessions/ses_first'], outcomes: { 204: 'ended', 401: 'ended', 404: 'ended', 429: 'unreachable 429', 500: 'unreachable 500' } });
});
