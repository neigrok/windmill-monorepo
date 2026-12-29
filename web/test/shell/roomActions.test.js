import test from 'node:test';
import assert from 'node:assert/strict';
import { Ellipsis } from 'lucide-react';
import { browserWith, elementsOf, findByClass, loadScreen, renderHook, textOf } from '../products/gym/harness.mjs';

const { RoomActions, getRoomActions, registerRoomActions, subscribeRoomActions, useRoomActions } = await loadScreen('shell/roomActions.jsx');

test('a room\'s actions stand from its publication until it releases them', (t) => {
  const Share = () => null;
  const share = () => {};
  const view = renderHook(t, useRoomActions, { live: true });
  assert.deepEqual(view.tree, []);
  const room = registerRoomActions();
  room.publish([{ id: 'share', label: 'Share log', icon: Share, onSelect: share }]);
  assert.deepEqual(view.tree, [{ id: 'share', label: 'Share log', icon: Share, labelled: false, overflow: false, onSelect: share }]);
  assert.equal(Object.isFrozen(getRoomActions()), true);
  assert.equal(Object.isFrozen(getRoomActions()[0]), true);
  room.release();
  assert.deepEqual(view.tree, []);
});

test('an action that says what it opens and whether that stands open notifies as either changes', () => {
  const Share = () => null;
  const share = () => {};
  const seen = [];
  const unsubscribe = subscribeRoomActions(() => seen.push(getRoomActions().map(({ popup, expanded }) => ({ popup, expanded }))));
  const room = registerRoomActions();
  room.publish([{ id: 'share', label: 'Share log', icon: Share, popup: 'dialog', expanded: false, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share log', icon: Share, popup: 'dialog', expanded: false, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share log', icon: Share, popup: 'dialog', expanded: true, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share log', icon: Share, popup: 'menu', expanded: true, onSelect: share }]);
  room.release();
  assert.deepEqual(seen, [[], [{ popup: 'dialog', expanded: false }], [{ popup: 'dialog', expanded: true }], [{ popup: 'menu', expanded: true }], []]);
  unsubscribe();
});

test('the same actions published again notify nobody, and a changed handler, label, overflow or key does', () => {
  const Share = () => null;
  const share = () => {};
  const seen = [];
  const unsubscribe = subscribeRoomActions(() => seen.push(getRoomActions().map(({ label, overflow, keys }) => ({ label, overflow, keys }))));
  const room = registerRoomActions();
  room.publish([{ id: 'share', label: 'Share log', icon: Share, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share log', icon: Share, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share log', icon: Share, onSelect: () => {} }]);
  room.publish([{ id: 'share', label: 'Share the log', icon: Share, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share the log', icon: Share, overflow: true, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share the log', icon: Share, overflow: true, onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share the log', icon: Share, overflow: true, keys: 'S', onSelect: share }]);
  room.publish([{ id: 'share', label: 'Share the log', icon: Share, overflow: true, keys: 'S', onSelect: share }]);
  room.release();
  assert.deepEqual(seen, [
    [],
    [{ label: 'Share log', overflow: false, keys: undefined }],
    [{ label: 'Share log', overflow: false, keys: undefined }],
    [{ label: 'Share the log', overflow: false, keys: undefined }],
    [{ label: 'Share the log', overflow: true, keys: undefined }],
    [{ label: 'Share the log', overflow: true, keys: 'S' }],
    [],
  ]);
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

// What a head draws of each element its RoomActions hands it: an icon, the labelled button, or a ⋯ and its rows.
function drawnOf(element) {
  if (element.type.name === 'Tooltip') {
    const button = element.props.children;
    return { icon: button.props.children.type.name, name: button.props['aria-label'], tooltip: element.props.label, tooltipKeys: element.props.keys,
      keys: button.props['aria-keyshortcuts'], action: button.props['data-room-action'], className: button.props.className };
  }
  if (element.props.className === 'wm-head-labelled') {
    const button = element.props.children;
    return { labelled: button.props.children, icon: button.props.icon.type.name, variant: button.props.variant, size: button.props.size,
      action: element.props['data-room-action'] };
  }
  return {
    menu: element.props.label,
    opener: element.props.opener ? 'head' : 'menu',
    rows: element.props.items.map(({ label, icon, keys, startsGroup }) => ({ label, icon: icon.type.name, keys, startsGroup })),
  };
}

// The ⋯ a menu's opener draws, open or shut: the same 32px pill wide and narrow.
function openerOf(menu, open) {
  const onClick = () => {};
  const tooltip = menu.props.opener({ 'aria-label': 'More actions', 'aria-haspopup': 'menu', 'aria-expanded': open, onClick, open });
  const button = tooltip.props.children;
  return { tooltip: tooltip.props.label, side: tooltip.props.side, hidden: tooltip.props.disabled, type: button.type,
    props: { ...button.props, onClick: button.props.onClick === onClick, children: button.props.children.type } };
}

const drawnOpener = (open) => ({ tooltip: 'More actions', side: 'bottom', hidden: open, type: 'button', props: {
  type: 'button', className: 'wm-head-action', 'data-room-actions-more': '', 'aria-label': 'More actions', 'aria-haspopup': 'menu',
  'aria-expanded': open, 'aria-pressed': undefined, onClick: true, children: Ellipsis,
} });

function headOf(t, actions) {
  const view = renderHook(t, () => RoomActions({ actions }));
  const [wide, narrow] = view.tree.props.children;
  return { wide: wide.props.children.flat().filter(Boolean), narrow: narrow.props.children };
}

function lease(chosen) {
  const Share = function Share() { return null; };
  const Sparkle = function Sparkle() { return null; };
  const Plus = function Plus() { return null; };
  const Activity = function Activity() { return null; };
  const Download = function Download() { return null; };
  const Keyboard = function Keyboard() { return null; };
  const choose = (id) => (opener) => chosen.push([id, opener]);
  return [
    { id: 'share', label: 'Share roadmap', icon: Share, labelled: false, overflow: false, onSelect: choose('share') },
    { id: 'activity', label: 'Activity', icon: Activity, labelled: false, overflow: true, keys: 'A', onSelect: choose('activity') },
    { id: 'coach', label: 'Coach', icon: Sparkle, labelled: false, overflow: false, keys: 'Meta+K', onSelect: choose('coach') },
    { id: 'export', label: 'Export', icon: Download, labelled: false, overflow: true, onSelect: choose('export') },
    { id: 'new-step', label: 'New step', icon: Plus, labelled: true, overflow: false, onSelect: choose('new-step') },
    { id: 'shortcuts', label: 'Keyboard shortcuts', icon: Keyboard, labelled: false, overflow: true, keys: '?', onSelect: choose('shortcuts') },
  ];
}

test('a ⋯ row says its detail and opens a page of choices, and its action hears which was chosen', (t) => {
  browserWith();
  const Move = function Move() { return null; };
  const Folder = function Folder() { return null; };
  const chosen = [];
  const { wide } = headOf(t, [{ id: 'folder', label: 'Move to folder', icon: Move, labelled: false, overflow: true, detail: 'Work',
    page: [{ id: 'work', label: 'Work', icon: Folder, checked: true }, { id: 'none', label: 'No folder', icon: Folder, checked: false, startsGroup: true }],
    onSelect: (...args) => chosen.push(args) }]);
  const [row] = wide[0].props.items;
  assert.deepEqual({ detail: row.detail, page: row.page.map(({ id, label, icon, checked, startsGroup }) => ({ id, label, icon: icon.type.name, checked, startsGroup })) }, {
    detail: 'Work',
    page: [{ id: 'work', label: 'Work', icon: 'Folder', checked: true, startsGroup: undefined }, { id: 'none', label: 'No folder', icon: 'Folder', checked: false, startsGroup: true }],
  });
  row.page[1].run();
  assert.deepEqual(chosen, [[null, 'none']]);
});

test('wide, the icons and the labelled button stand in published order and one ⋯ after them holds the overflow with its keys', (t) => {
  browserWith();
  const chosen = [];
  const { wide } = headOf(t, lease(chosen));
  assert.deepEqual(wide.map(drawnOf), [
    { icon: 'Share', name: 'Share roadmap', tooltip: 'Share roadmap', tooltipKeys: undefined, keys: undefined, action: 'share', className: 'wm-head-action' },
    { icon: 'Sparkle', name: 'Coach', tooltip: 'Coach', tooltipKeys: 'Meta+K', keys: 'Meta+K', action: 'coach', className: 'wm-head-action' },
    { labelled: 'New step', icon: 'Plus', variant: 'secondary', size: 'sm', action: 'new-step' },
    { menu: 'More actions', opener: 'head', rows: [
      { label: 'Activity', icon: 'Activity', keys: 'A', startsGroup: undefined },
      { label: 'Export', icon: 'Download', keys: undefined, startsGroup: undefined },
      { label: 'Keyboard shortcuts', icon: 'Keyboard', keys: '?', startsGroup: undefined },
    ] },
  ]);

  const more = wide[3];
  assert.deepEqual(openerOf(more, false), drawnOpener(false));
  assert.deepEqual(openerOf(more, true), drawnOpener(true), 'the tooltip steps aside while the list is open');

  wide[0].props.children.props.onClick({ currentTarget: 'the share icon' });
  wide[2].props.children.props.onClick({ currentTarget: 'the new step button' });
  for (const item of more.props.items) item.run();
  assert.deepEqual(chosen, [['share', 'the share icon'], ['new-step', 'the new step button'], ['activity', null], ['export', null], ['shortcuts', null]]);
});

test('wide, a lease with no overflow draws no ⋯: its icons and labelled button alone, as before', (t) => {
  browserWith();
  const chosen = [];
  const { wide, narrow } = headOf(t, lease(chosen).filter((action) => !action.overflow));
  assert.deepEqual(wide.map(drawnOf), [
    { icon: 'Share', name: 'Share roadmap', tooltip: 'Share roadmap', tooltipKeys: undefined, keys: undefined, action: 'share', className: 'wm-head-action' },
    { icon: 'Sparkle', name: 'Coach', tooltip: 'Coach', tooltipKeys: 'Meta+K', keys: 'Meta+K', action: 'coach', className: 'wm-head-action' },
    { labelled: 'New step', icon: 'Plus', variant: 'secondary', size: 'sm', action: 'new-step' },
  ]);
  assert.deepEqual(drawnOf(narrow), { menu: 'More actions', opener: 'head', rows: [
    { label: 'New step', icon: 'Plus', keys: undefined, startsGroup: undefined },
    { label: 'Coach', icon: 'Sparkle', keys: undefined, startsGroup: undefined },
    { label: 'Share roadmap', icon: 'Share', keys: undefined, startsGroup: undefined },
  ] });
});

test('narrow, one ⋯ holds the head\'s verbs nearest the seat first, a hairline, then the overflow in order with no key marks', async (t) => {
  browserWith();
  const chosen = [];
  const { narrow } = headOf(t, lease(chosen));
  assert.deepEqual(openerOf(narrow, false), drawnOpener(false), 'narrow, the ⋯ is the wide head\'s 32px pill');
  assert.deepEqual(openerOf(narrow, true), drawnOpener(true));
  assert.deepEqual(drawnOf(narrow), { menu: 'More actions', opener: 'head', rows: [
    { label: 'New step', icon: 'Plus', keys: undefined, startsGroup: undefined },
    { label: 'Coach', icon: 'Sparkle', keys: undefined, startsGroup: undefined },
    { label: 'Share roadmap', icon: 'Share', keys: undefined, startsGroup: undefined },
    { label: 'Activity', icon: 'Activity', keys: undefined, startsGroup: true },
    { label: 'Export', icon: 'Download', keys: undefined, startsGroup: false },
    { label: 'Keyboard shortcuts', icon: 'Keyboard', keys: undefined, startsGroup: false },
  ] });

  const { Menu } = await loadScreen('design-system/core/Menu.jsx');
  const menu = renderHook(t, () => Menu(narrow.props));
  findByClass(menu.tree, 'wm-head-action')[0].props.onClick({ detail: 1 });
  const list = findByClass(menu.tree, 'wm-menu-list')[0];
  assert.deepEqual(elementsOf(list).filter((element) => ['menuitem', 'separator'].includes(element.props.role))
    .map((element) => (element.props.role === 'separator' ? '—' : textOf(element))),
  ['New step', 'Coach', 'Share roadmap', '—', 'Activity', 'Export', 'Keyboard shortcuts']);
  assert.equal(findByClass(list, 'wm-menu-key').length, 0);

  for (const item of narrow.props.items) item.run();
  assert.deepEqual(chosen, [['new-step', null], ['coach', null], ['share', null], ['activity', null], ['export', null], ['shortcuts', null]]);
});

test('an icon\'s tooltip steps aside from its press until the pointer leaves it, so what the press opens stands clear', (t) => {
  browserWith();
  const chosen = [];
  const view = renderHook(t, () => RoomActions({ actions: lease(chosen) }));
  const icon = (index) => view.tree.props.children[0].props.children.flat().filter(Boolean)[index];
  const hidden = () => [0, 1].map((index) => icon(index).props.disabled);
  assert.deepEqual(hidden(), [false, false]);
  icon(0).props.children.props.onClick({ currentTarget: 'the share icon' });
  assert.deepEqual(hidden(), [true, false], 'Share\'s tooltip stands aside, Coach\'s does not');
  icon(0).props.children.props.onMouseLeave();
  assert.deepEqual(hidden(), [false, false]);
  assert.deepEqual(chosen, [['share', 'the share icon']]);
});

test('an icon says what it opens and whether it stands open, pressed while it does, and the ⋯ is pressed while a row it holds stands open', (t) => {
  browserWith();
  const Share = function Share() { return null; };
  const Sparkle = function Sparkle() { return null; };
  const Activity = function Activity() { return null; };
  const headWith = ({ share, coach, activity }) => headOf(t, [
    { id: 'share', label: 'Share roadmap', icon: Share, popup: 'dialog', expanded: share, onSelect() {} },
    { id: 'coach', label: 'Coach', icon: Sparkle, keys: 'Meta+K', expanded: coach, onSelect() {} },
    { id: 'activity', label: 'Activity', icon: Activity, overflow: true, keys: 'A', expanded: activity, onSelect() {} },
  ]);
  const stated = ({ wide, narrow }) => ({
    icons: wide.slice(0, 2).map((tooltip) => ({ popup: tooltip.props.children.props['aria-haspopup'], expanded: tooltip.props.children.props['aria-expanded'],
      tooltipAside: tooltip.props.disabled })),
    wide: openerOf(wide[2], false).props['aria-pressed'],
    narrow: openerOf(narrow, false).props['aria-pressed'],
  });
  assert.deepEqual(stated(headWith({ share: false, coach: false, activity: false })), {
    icons: [{ popup: 'dialog', expanded: false, tooltipAside: false }, { popup: undefined, expanded: false, tooltipAside: false }], wide: false, narrow: false,
  });
  assert.deepEqual(stated(headWith({ share: true, coach: false, activity: false })), {
    icons: [{ popup: 'dialog', expanded: true, tooltipAside: true }, { popup: undefined, expanded: false, tooltipAside: false }], wide: false, narrow: true,
  }, 'narrow, the ⋯ holds Share too');
  assert.deepEqual(stated(headWith({ share: false, coach: true, activity: true })), {
    icons: [{ popup: 'dialog', expanded: false, tooltipAside: false }, { popup: undefined, expanded: true, tooltipAside: true }], wide: true, narrow: true,
  });
  const plain = headOf(t, lease([]));
  assert.deepEqual({ popup: plain.wide[0].props.children.props['aria-haspopup'], expanded: plain.wide[0].props.children.props['aria-expanded'],
    pressed: openerOf(plain.wide[3], false).props['aria-pressed'] }, { popup: undefined, expanded: undefined, pressed: undefined },
  'an action that says nothing of what it opens draws no state');
});

test('a room may hear its ⋯ open, wide or narrow, while its lease stands, and a room that asked nothing hears nothing', (t) => {
  browserWith();
  const heard = [];
  const room = registerRoomActions();
  room.publish(lease([]), { onOverflow: () => heard.push('opened') });
  const { wide, narrow } = headOf(t, getRoomActions());
  wide[3].props.onOpen();
  narrow.props.onOpen();
  room.publish(lease([]));
  wide[3].props.onOpen();
  room.release();
  const next = registerRoomActions();
  next.publish(lease([]), { onOverflow: () => heard.push('the next room') });
  room.publish(lease([]), { onOverflow: () => heard.push('the room that left') });
  narrow.props.onOpen();
  next.release();
  assert.deepEqual(heard, ['opened', 'opened', 'the next room']);
});

test('a pressed icon\'s tooltip comes back as focus leaves it, and an icon that says what stands open sets it aside just while that stands', (t) => {
  browserWith();
  const Share = function Share() { return null; };
  const plain = [{ id: 'share', label: 'Share log', icon: Share, onSelect() {} }];
  const view = renderHook(t, () => RoomActions({ actions: plain }));
  const icon = () => view.tree.props.children[0].props.children.flat().filter(Boolean)[0];
  icon().props.children.props.onClick({ currentTarget: 'the icon' });
  assert.equal(icon().props.disabled, true, 'a press sets it aside');
  icon().props.children.props.onBlur();
  assert.equal(icon().props.disabled, false, 'Tab away brings it back');

  const stated = (expanded) => [{ id: 'share', label: 'Share roadmap', icon: Share, popup: 'dialog', expanded, onSelect() {} }];
  let actions = stated(false);
  const head = renderHook(t, () => RoomActions({ actions }));
  const share = () => head.tree.props.children[0].props.children.flat().filter(Boolean)[0];
  share().props.children.props.onClick({ currentTarget: 'the share icon' });
  actions = stated(true);
  head.redraw();
  assert.equal(share().props.disabled, true, 'aside while its popover stands');
  actions = stated(false);
  head.redraw();
  assert.equal(share().props.disabled, false, 'back as its popover closes, though focus came back to it from the keyboard');
});
