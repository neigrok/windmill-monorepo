import test from 'node:test';
import assert from 'node:assert/strict';
import { elementsOf, loadScreen, renderHook, textOf } from '../../gym/harness.mjs';
import { BoundaryFailure } from '../../../../src/products/roadmap/reportFailure.js';

// The dialog over a room whose device's copy takes the visibility it writes once `request` answers ok, and else does not.
async function shareRoom(t, { visibility = 'private', mine = true, treeId = 't_example', title = '', subtrees = false, request, copy } = {}) {
  const originalWindow = globalThis.window;
  const originalNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  const originalDocument = globalThis.document;
  globalThis.document = { addEventListener() {} };
  const calls = [];
  globalThis.window = { location: { origin: 'https://windmill.works' }, setTimeout: () => 0, addEventListener() {} };
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: {
    clipboard: { writeText: async (url) => { calls.push(['copy', url]); await copy?.(); } },
  } });
  t.after(() => {
    globalThis.window = originalWindow;
    globalThis.document = originalDocument;
    if (originalNavigator) Object.defineProperty(globalThis, 'navigator', originalNavigator);
    else delete globalThis.navigator;
  });
  const { ShareDialog } = await loadScreen('products/roadmap/share/ShareDialog.jsx');
  const writeVisibility = async (id, next) => {
    calls.push(['write', { visibility: next }]);
    const answer = request ? await request() : { ok: true };
    if (!answer.ok) throw new BoundaryFailure('The visibility was not written');
  };
  const props = { open: true, visibility, mine, treeId, title, subtrees, writeVisibility, onClose() {}, onStanceChange(next) {
    calls.push(['visibility', next]);
    props.visibility = next;
    room.redraw();
  } };
  const room = renderHook(t, () => ShareDialog(props));
  return { room, props, calls,
    button: () => elementsOf(room.tree).find((item) => item.type?.name === 'Button'),
    inputs: () => elementsOf(room.tree).filter((item) => item.type === 'input'),
    messages: (role) => elementsOf(room.tree).filter((item) => item.props.role === role).map(textOf),
  };
}

test('a private roadmap\'s owner publishes before copying, with explicit disclosure and duplicate protection', async (t) => {
  let resolve;
  const response = new Promise((done) => { resolve = done; });
  const view = await shareRoom(t, { visibility: 'private', request: () => response });
  assert.equal(view.button().props.children, 'Publish and copy link');
  assert.equal(elementsOf(view.room.tree).filter((item) => item.type === 'p').map(textOf)[0],
    'Publishing makes this roadmap public. Anyone can view and fork it, and it can appear in the public gallery.');
  const share = view.button().props.onClick;
  const pending = share();
  await share();
  assert.deepEqual(view.calls, [['write', { visibility: 'public' }]]);
  assert.equal(view.button().props.disabled, true);
  assert.deepEqual(view.messages('status'), []);
  resolve({ ok: true });
  await pending;
  assert.deepEqual(view.calls, [['write', { visibility: 'public' }], ['visibility', 'public'], ['copy', 'https://windmill.works/t/t_example']]);
  assert.deepEqual(view.messages('status'), ['Link copied.']);
  assert.equal(view.inputs()[0].props.value, 'https://windmill.works/t/t_example');
});

test('a roadmap whose steps own subtrees says who reads them with it, publishing or published, in the words canon gives publishing', async (t) => {
  const said = async (visibility, { mine = true, subtrees = true } = {}) => {
    const view = await shareRoom(t, { visibility, mine, title: 'My year', subtrees });
    return elementsOf(view.room.tree).filter((item) => item.type === 'p').map(textOf);
  };

  assert.deepEqual({
    private: await said('private'),
    public: await said('public'),
    publicRead: await said('public', { mine: false }),
    none: await said('private', { subtrees: false }),
  }, {
    private: ['Publishing makes My year public: anyone can view and fork it, subtrees included, and it can appear in the public gallery.'],
    public: ['My year is public: anyone can view and fork it, subtrees included, and it can appear in the public gallery.'],
    publicRead: ['My year is public: anyone can view and fork it, subtrees included, and it can appear in the public gallery.'],
    none: ['Publishing makes this roadmap public. Anyone can view and fork it, and it can appear in the public gallery.'],
  });
});

test('a write the device’s copy did not take never copies or claims success, and publishing can be retried', async (t) => {
  let fail = true;
  const view = await shareRoom(t, { request: () => fail
    ? { ok: false }
    : { ok: true } });
  await view.button().props.onClick();
  assert.deepEqual(view.calls, [['write', { visibility: 'public' }]]);
  assert.deepEqual(view.messages('status'), []);
  assert.deepEqual(view.messages('alert'), ['The visibility was not written. Try again.']);
  assert.deepEqual(view.inputs(), []);
  assert.equal(view.button().props.disabled, false);
  fail = false;
  await view.button().props.onClick();
  assert.deepEqual(view.messages('status'), ['Link copied.']);
  assert.deepEqual(view.messages('alert'), []);
});

for (const mine of [true, false]) {
  test(`public ${mine ? 'owner' : 'visitor'} copies without mutation`, async (t) => {
    const view = await shareRoom(t, { visibility: 'public', mine });
    await view.button().props.onClick();
    assert.deepEqual(view.calls, [['copy', 'https://windmill.works/t/t_example']]);
    assert.deepEqual(view.messages('status'), ['Link copied.']);
  });
}

test('clipboard failure preserves the public URL and retries copying without republishing', async (t) => {
  let denied = true;
  const view = await shareRoom(t, { copy: () => { if (denied) throw new Error('denied'); } });
  await view.button().props.onClick();
  assert.deepEqual(view.messages('status'), []);
  assert.deepEqual(view.messages('alert'), ['Could not copy the link. Select the link to copy it manually, or try again.']);
  assert.equal(view.inputs()[0].props.value, 'https://windmill.works/t/t_example');
  denied = false;
  await view.button().props.onClick();
  assert.deepEqual(view.calls, [['write', { visibility: 'public' }], ['visibility', 'public'],
    ['copy', 'https://windmill.works/t/t_example'], ['copy', 'https://windmill.works/t/t_example']]);
  assert.deepEqual(view.messages('status'), ['Link copied.']);
});

test('private visitors cannot publish or copy', async (t) => {
  const view = await shareRoom(t, { mine: false });
  assert.equal(view.button().props.disabled, true);
  await view.button().props.onClick();
  assert.deepEqual(view.calls, []);
  assert.deepEqual(view.inputs(), []);
});

// A visibility that is neither private nor public, unlisted among them, fails closed: the dialog reads it as private.
for (const visibility of ['unlisted', 'sideways']) {
  test(`an owner's roadmap whose visibility reads ${visibility} is offered Publish, as a private one is`, async (t) => {
    const view = await shareRoom(t, { visibility });
    assert.deepEqual([
      elementsOf(view.room.tree).filter((item) => item.type?.name === 'Button').map((item) => item.props.children),
      elementsOf(view.room.tree).filter((item) => item.type === 'p').map(textOf), view.inputs(),
    ], [['Publish and copy link'], ['Publishing makes this roadmap public. Anyone can view and fork it, and it can appear in the public gallery.'], []]);
  });

  test(`a visitor of a roadmap whose visibility reads ${visibility} cannot copy its link, as of a private one`, async (t) => {
    const view = await shareRoom(t, { visibility, mine: false });
    assert.deepEqual([view.button().props.disabled, elementsOf(view.room.tree).filter((item) => item.type === 'p').map(textOf), view.inputs()],
      [true, ['This roadmap is private. Only its owner can publish it.'], []]);
    await view.button().props.onClick();
    assert.deepEqual(view.calls, []);
  });
}

test('making private waits for confirmation and reports a retryable refusal', async (t) => {
  let fail = true;
  const view = await shareRoom(t, { visibility: 'public', request: () => fail
    ? { ok: false }
    : { ok: true } });
  const makePrivate = () => elementsOf(view.room.tree).find((item) => item.type?.name === 'Button' && item.props.children === 'Make private');
  await makePrivate().props.onClick();
  assert.equal(view.props.visibility, 'public');
  assert.deepEqual(view.messages('alert'), ['The visibility was not written. Try again.']);
  fail = false;
  await makePrivate().props.onClick();
  assert.equal(view.props.visibility, 'private');
  assert.deepEqual(view.inputs(), []);
  assert.deepEqual(view.messages('status'), ['Roadmap is private. Only you can view it.']);
});

test('leaving the tree during publication never updates the next tree or copies the old URL', async (t) => {
  let resolve;
  const response = new Promise((done) => { resolve = done; });
  const view = await shareRoom(t, { request: () => response });
  const pending = view.button().props.onClick();
  view.room.unmount();
  resolve({ ok: true });
  await pending;
  assert.deepEqual(view.calls, [['write', { visibility: 'public' }]]);
});

