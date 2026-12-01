import test from 'node:test';
import assert from 'node:assert/strict';
import { loadScreen, renderHook } from '../products/gym/harness.mjs';

const { getRoomActions, registerRoomActions, subscribeRoomActions, useRoomActions } = await loadScreen('shell/roomActions.jsx');

test('a room\'s actions stand from its publication until it releases them', (t) => {
  const Share = () => null;
  const share = () => {};
  const view = renderHook(t, useRoomActions, { live: true });
  assert.deepEqual(view.tree, []);
  const room = registerRoomActions();
  room.publish([{ id: 'share', label: 'Share log', icon: Share, onSelect: share }]);
  assert.deepEqual(view.tree, [{ id: 'share', label: 'Share log', icon: Share, labelled: false, onSelect: share }]);
  assert.equal(Object.isFrozen(getRoomActions()), true);
  assert.equal(Object.isFrozen(getRoomActions()[0]), true);
  room.release();
  assert.deepEqual(view.tree, []);
});

test('the same actions published again notify nobody, and a changed handler or label does', () => {
  const Share = () => null;
  const share = () => {};
  const seen = [];
  const unsubscribe = subscribeRoomActions(() => seen.push(getRoomActions().map((action) => action.label)));
  const room = registerRoomActions();
  room.publish([{ id: 'share', label: 'Share log', icon: Share, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share log', icon: Share, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share log', icon: Share, onSelect: () => {} }]);
  room.publish([{ id: 'share', label: 'Share the log', icon: Share, onSelect: share }]);
  room.release();
  assert.deepEqual(seen, [[], ['Share log'], ['Share log'], ['Share the log'], []]);
  unsubscribe();
});

test('a room that left cannot publish over or release the next room\'s actions', () => {
  const Icon = () => null;
  const first = registerRoomActions();
  first.publish([{ id: 'one', label: 'One', icon: Icon, onSelect() {} }]);
  const second = registerRoomActions();
  second.publish([{ id: 'two', label: 'Two', icon: Icon, labelled: true, onSelect() {} }]);
  first.publish([{ id: 'stale', label: 'Stale', icon: Icon, onSelect() {} }]);
  first.release();
  assert.deepEqual(getRoomActions().map(({ id, labelled }) => ({ id, labelled })), [{ id: 'two', labelled: true }]);
  second.release();
  assert.deepEqual(getRoomActions(), []);
});
