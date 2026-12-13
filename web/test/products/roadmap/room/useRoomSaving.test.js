import test from 'node:test';
import assert from 'node:assert/strict';
import { OFFLINE_GRACE_MS, SAVED_HOLD_MS, SAVING_DELAY_MS, deriveSyncStatus, useRoadmapSyncStatus as syncHook, useRoomSaving } from '../../../../src/products/roadmap/room/useRoomSaving.js';
import { provideReplicas, renderHook } from '../../gym/harness.mjs';
import { closuresIn } from '../sourceClosures.js';

import { registry } from '../../../../src/platform/sync/schema.js';
import { SyncReplicas, SyncSession } from '../../../../src/platform/sync/session.js';
import { StoreName } from '../../../../src/platform/sync/store.js';
import { getRoomStatus, registerRoomStatus } from '../../../../src/shell/roomStatus.js';
import { ANONYMOUS_OWNER, ANONYMOUS_OWNER_SHORT, SYNC_OFFLINE_SHORT, SYNC_STATUS } from '../../../../src/products/roadmap/copy.js';

const notices = await closuresIn('room/useRoomSaving.js');

function syncClock() {
  let now = 1000;
  let key = 0;
  const timers = new Map();
  return {
    now: () => now,
    setTimeout: (run, delay) => { timers.set(++key, { run, at: now + delay }); return key; },
    clearTimeout: (id) => timers.delete(id),
    advance: (ms) => {
      const end = now + ms;
      while (true) {
        const next = [...timers].sort((a, b) => a[1].at - b[1].at)[0];
        if (!next || next[1].at > end) break;
        timers.delete(next[0]);
        now = next[1].at;
        next[1].run();
      }
      now = end;
    },
    count: () => timers.size,
  };
}

function statusSession(overrides = {}) {
  let snapshot = Object.freeze({ phase: 'live', online: true, structurePending: 0, progressPending: 0,
    structureInFlight: 0, progressInFlight: 0, receiptVersion: 0, ...overrides });
  const listeners = new Set();
  return {
    statusSnapshot: () => snapshot,
    subscribeStatus: (handler) => { listeners.add(handler); handler(snapshot); return () => listeners.delete(handler); },
    change: (next) => { snapshot = Object.freeze({ ...snapshot, ...next }); for (const listener of listeners) listener(snapshot); },
    count: () => listeners.size,
  };
}

test('host sync timing delays Saving, holds Saved, and cleans up every clock and subscription', (t) => {
  const clock = syncClock();
  const session = statusSession();
  const hook = renderHook(t, () => syncHook(session, clock));
  assert.equal(hook.tree.state, null);
  session.change({ structurePending: 1 });
  clock.advance(SAVING_DELAY_MS - 1);
  assert.equal(hook.tree.state, null);
  clock.advance(1);
  assert.equal(hook.tree.state, 'saving');
  session.change({ structurePending: 0 });
  assert.equal(hook.tree.state, 'saved');
  clock.advance(SAVED_HOLD_MS - 1);
  assert.equal(hook.tree.state, 'saved');
  clock.advance(1);
  assert.equal(hook.tree.state, null);
  session.change({ phase: 'offline' });
  clock.advance(OFFLINE_GRACE_MS - 1);
  assert.equal(hook.tree.state, null);
  clock.advance(1);
  assert.equal(hook.tree.state, 'offline');
  hook.unmount();
  assert.deepEqual([session.count(), clock.count()], [0, 0]);
});

test('host sync refuses stale session readings, fast acks never flash Saving, and no session subscribes to nothing', (t) => {
  const clock = syncClock();
  const first = statusSession();
  const second = statusSession({ online: false });
  let session = first;
  const hook = renderHook(t, () => syncHook(session, clock));
  first.change({ progressPending: 1 });
  clock.advance(SAVING_DELAY_MS - 1);
  first.change({ progressPending: 0 });
  assert.equal(hook.tree.state, 'saved');
  session = second;
  hook.redraw();
  assert.equal(hook.tree.snapshot, second.statusSnapshot());
  assert.equal(hook.tree.state, 'offline');
  assert.deepEqual([first.count(), second.count()], [0, 1]);
  session = null;
  hook.redraw();
  assert.deepEqual({ ...hook.tree }, { snapshot: null, state: null });
  assert.deepEqual([first.count(), second.count(), clock.count()], [0, 0, 0]);
});

test('an eligible room publishes Offline inside the platform publish that goes offline, and yields when it lapses', (t) => {
  const platformSync = new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: Object.keys(registry.products) });
  provideReplicas(t, new SyncReplicas([platformSync]));

  const session = { ...statusSession(), treeId: 't_owned' };
  let status = 'signed-in';
  let owner = true;
  const nothing = () => {};
  const props = { treeId: session.treeId, syncSession: session, lapsed: false, phone: false,
    openSignInDoor: nothing, setBoardQuiet: nothing };
  const listening = platformSync.listeners.size;
  const view = renderHook(t, () => useRoomSaving({ ...props, owner, status }));
  assert.equal(getRoomStatus(), null);
  assert.equal(platformSync.listeners.size, listening + 1);
  platformSync.publish({ online: false });
  const atPlatformPublish = getRoomStatus();
  assert.deepEqual(atPlatformPublish, {
    line: SYNC_STATUS.offline, short: SYNC_OFFLINE_SHORT, icon: 'offline', narrow: 'icon', connectivity: 'offline',
  });
  session.change({ online: false });
  assert.deepEqual(getRoomStatus(), atPlatformPublish);
  status = 'ghost';
  view.redraw();
  assert.equal(platformSync.listeners.size, listening);
  assert.deepEqual(getRoomStatus(), { line: ANONYMOUS_OWNER, short: ANONYMOUS_OWNER_SHORT });
  owner = false;
  view.redraw();
  assert.equal(getRoomStatus(), null);
  platformSync.publish({ online: true });
  platformSync.publish({ online: false });
  assert.equal(getRoomStatus(), null);
  view.unmount();
});

test('a superseded room cannot publish Offline over the current room', (t) => {
  const platformSync = new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: Object.keys(registry.products) });
  provideReplicas(t, new SyncReplicas([platformSync]));

  const session = { ...statusSession(), treeId: 't_previous' };
  const nothing = () => {};
  const view = renderHook(t, () => useRoomSaving({ treeId: session.treeId, syncSession: session,
    owner: true, status: 'signed-in', lapsed: false, phone: false, openSignInDoor: nothing, setBoardQuiet: nothing }));
  const next = registerRoomStatus();
  next.publish({ line: ANONYMOUS_OWNER });
  platformSync.publish({ online: false });
  assert.deepEqual(getRoomStatus(), { line: ANONYMOUS_OWNER });
  view.unmount();
  next.release();
});

const live = Object.freeze({ phase: 'live', online: true, structurePending: 0, progressPending: 0, structureInFlight: 0, progressInFlight: 0 });
const facts = Object.freeze({ lastLiveAt: 10000, pendingSince: null, drainedAt: null });

test('offline grace includes load and reconnect and ends at the named boundary', () => {
  for (const phase of ['offline', 'syncing']) {
    const snapshot = { ...live, phase };
    assert.equal(deriveSyncStatus(snapshot, 10000, facts), null);
    assert.equal(deriveSyncStatus(snapshot, 10000 + OFFLINE_GRACE_MS - 1, facts), null);
    assert.equal(deriveSyncStatus(snapshot, 10000 + OFFLINE_GRACE_MS, facts), 'offline');
    assert.equal(deriveSyncStatus(snapshot, 10000 + OFFLINE_GRACE_MS + 1, facts), 'offline');
  }
  assert.equal(deriveSyncStatus(live, 10000 + OFFLINE_GRACE_MS + 1, facts), null);
});

test('browser offline is immediate, including at initial load', () => {
  assert.equal(deriveSyncStatus({ ...live, online: false }, 10000, facts), 'offline');
});

test('each pending and in-flight lane waits until the saving delay', () => {
  for (const field of ['structurePending', 'progressPending', 'structureInFlight', 'progressInFlight']) {
    const snapshot = { ...live, [field]: 1 };
    const pending = { ...facts, pendingSince: 10000 };
    assert.equal(deriveSyncStatus(snapshot, 10000, pending), null);
    assert.equal(deriveSyncStatus(snapshot, 10000 + SAVING_DELAY_MS - 1, pending), null);
    assert.equal(deriveSyncStatus(snapshot, 10000 + SAVING_DELAY_MS, pending), 'saving');
    assert.equal(deriveSyncStatus(snapshot, 10000 + SAVING_DELAY_MS + 1, pending), 'saving');
    assert.equal(deriveSyncStatus(snapshot, 11000, facts), null);
  }
});

test('saved holds only after live drain and clears at the hold boundary', () => {
  const drained = { ...facts, drainedAt: 10000 };
  assert.equal(deriveSyncStatus(live, 10000, drained), 'saved');
  assert.equal(deriveSyncStatus(live, 10000 + SAVED_HOLD_MS - 1, drained), 'saved');
  assert.equal(deriveSyncStatus(live, 10000 + SAVED_HOLD_MS, drained), null);
  assert.equal(deriveSyncStatus(live, 10000 + SAVED_HOLD_MS + 1, drained), null);
  assert.equal(deriveSyncStatus({ ...live, phase: 'syncing' }, 10001, drained), null);
  assert.equal(deriveSyncStatus({ ...live, structurePending: 1 }, 10001, drained), null);
});
