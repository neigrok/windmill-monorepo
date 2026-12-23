import test from 'node:test';
import assert from 'node:assert/strict';
import { fetchMe } from '../../../src/shell/auth/AuthClient.js';

test('a read of the account answers the replica under each key the device\'s rails name, null where the server names none', async (t) => {
  const user = { id: 'A', name: 'John Doe' };
  const pushedReplicaKeys = ['syncReplica', 'probeReplica', 'laterReplica'];
  const answered = { user, syncReplica: 'rp_00000000000000000000000000000001', probeReplica: 1, roadmapReplica: 'rp_00000000000000000000000000000002' };
  t.mock.method(globalThis, 'fetch', async () => ({ ok: true, status: 200, json: async () => answered }));

  assert.deepEqual(await fetchMe({ pushedReplicaKeys }),
    { user, pushedReplicas: { syncReplica: 'rp_00000000000000000000000000000001', probeReplica: null, laterReplica: null } });
});
