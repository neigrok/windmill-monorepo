import test from 'node:test';
import assert from 'node:assert/strict';
import { LABELS, LINK_COPIED, ROADMAP_VERBS } from '../../../../src/products/roadmap/copy.js';
import { closuresIn } from '../sourceClosures.js';

const verbs = await closuresIn('room/useHeadVerbs.js');
const icons = Object.fromEntries(['Activity', 'Download', 'GitFork', 'Keyboard', 'Plus', 'Settings2', 'Share2', 'Sparkle'].map((name) => [name, name]));

// What the room publishes through the head's lease as it stands, each action as the head reads it.
function published(room) {
  const leased = [];
  const select = new Proxy({}, { get: (_, id) => `select:${id}` });
  const publish = verbs.effectWith('lease.current.publish(actions', {
    ...icons, ROADMAP_VERBS, LABELS, t: (key) => key, select,
    lease: { current: { publish: (actions, { onOverflow }) => leased.push(...actions, { onOverflow }) } },
    standing: true, shareable: true, owner: true, coachOn: false, canTend: true, canAddStep: true, forkable: false,
    activityEnabled: true, pointerFine: true, shareOpen: false, coachOpen: false, tendOpen: false, feedVisible: false, ...room,
  });
  publish();
  const heard = leased.pop();
  assert.deepEqual(heard, { onOverflow: 'select:more' }, 'the room hears its ⋯ open');
  return leased.map(({ id, label, icon, labelled, overflow, keys, popup, expanded, onSelect }) => ({ id, label, icon, labelled, overflow, keys, popup, expanded, onSelect }));
}

const plain = { labelled: undefined, overflow: undefined, keys: undefined, popup: undefined, expanded: undefined };
const share = { ...plain, id: 'share', label: ROADMAP_VERBS.shareRoadmap, icon: 'Share2', popup: 'dialog', expanded: false, onSelect: 'select:share' };
const askAI = { ...plain, id: 'askAI', label: ROADMAP_VERBS.askAI, icon: 'Sparkle', keys: 'Meta+K', expanded: false, onSelect: 'select:askAI' };
const coach = { ...plain, id: 'coach', label: 'roadmap.coach.title', icon: 'Sparkle', keys: 'Meta+K', expanded: false, onSelect: 'select:coach' };
const newStep = { ...plain, id: 'newStep', label: LABELS.newStep, icon: 'Plus', labelled: true, onSelect: 'select:newStep' };
const fork = { ...plain, id: 'fork', label: ROADMAP_VERBS.fork, icon: 'GitFork', labelled: true, onSelect: 'select:fork' };
const activity = { ...plain, id: 'activity', label: ROADMAP_VERBS.activity, icon: 'Activity', overflow: true, keys: 'A', expanded: false, onSelect: 'select:activity' };
const exporting = { ...plain, id: 'export', label: ROADMAP_VERBS.export, icon: 'Download', overflow: true, onSelect: 'select:export' };
const settings = { ...plain, id: 'settings', label: ROADMAP_VERBS.roadmapSettings, icon: 'Settings2', overflow: true, onSelect: 'select:settings' };
const shortcuts = { ...plain, id: 'shortcuts', label: ROADMAP_VERBS.keyboardShortcuts, icon: 'Keyboard', overflow: true, keys: '?', onSelect: 'select:shortcuts' };
const standingOpen = (action) => ({ ...action, expanded: true });

test('an owner\'s head carries Share, ✦ and New step, with Activity, Export, Roadmap settings and Keyboard shortcuts behind its ⋯', () => {
  assert.deepEqual(published({}), [share, askAI, newStep, activity, exporting, settings, shortcuts]);
  assert.deepEqual(published({ coachOn: true, canTend: false }), [share, coach, newStep, activity, exporting, settings, shortcuts],
    'where Coach is on, ✦ summons it in Ask AI\'s place');
  assert.deepEqual(published({ canTend: false }), [share, newStep, activity, exporting, settings, shortcuts], 'with neither, no ✦');
  assert.deepEqual(published({ pointerFine: false }), [share, askAI, newStep, activity, exporting, settings],
    'Keyboard shortcuts stands only where a keyboard or a mouse may be');
  assert.deepEqual(published({ canAddStep: false, activityEnabled: false, shareable: false }), [askAI, settings, shortcuts],
    'a roadmap the Board has not read offers no New step or Export, a subtree no Share, and Activity only where it can open');
});

test('Share says it opens a dialog, and Share, ✦ and Activity each say whether what they opened stands open', () => {
  assert.deepEqual(published({ shareOpen: true, tendOpen: true, feedVisible: true }),
    [standingOpen(share), standingOpen(askAI), newStep, standingOpen(activity), exporting, settings, shortcuts]);
  assert.deepEqual(published({ coachOn: true, coachOpen: true }), [share, standingOpen(coach), newStep, activity, exporting, settings, shortcuts]);
  assert.deepEqual(published({ owner: false, canTend: false, canAddStep: false, activityEnabled: false, forkable: true, coachOn: true, coachOpen: true, shareOpen: true }),
    [standingOpen(coach), standingOpen(share), fork], 'a reader\'s too');
});

test('a visitor\'s head carries Share and the labelled Fork, Coach\'s ✦ before them where Coach is on, and nothing stands while the roadmap loads', () => {
  const visitor = { owner: false, canTend: false, canAddStep: false, activityEnabled: false, forkable: true };
  assert.deepEqual(published(visitor), [share, fork]);
  assert.deepEqual(published({ ...visitor, coachOn: true }), [coach, share, fork], 'a reader reaches Coach from the head as an owner does');
  assert.deepEqual(published({ ...visitor, coachOn: true, canTend: true }), [coach, share, fork], 'Ask AI is never a reader\'s');
  assert.deepEqual(published({ ...visitor, forkable: false, shareable: false }), []);
  assert.deepEqual(published({ standing: false }), []);
  assert.deepEqual(published({ ...visitor, standing: false }), []);
});

test('each verb tells one roadmap_verb, head from its own control and more from a row, Coach tells only its opening, and the ⋯ tells its opening from the head', () => {
  for (const [anchor, door] of [['the head control', 'head'], [null, 'more']]) {
    for (const owner of [true, false]) {
      const calls = [];
      const room = {
        owner, boardActive: owner, breakpoint: owner ? 'desktop' : 'phone',
        coach: { summon: (entry, options) => calls.push(['coach', entry, { ...options }]) },
        openShare: (from) => calls.push(['share dialog', from]),
        copyLink: () => calls.push(['copy link']),
        openTend: () => calls.push(['ask AI']),
        newStep: (from) => calls.push(['new step', from]),
        openFork: () => calls.push(['fork']),
        openActivity: () => calls.push(['activity']),
        exportRoadmap: () => calls.push(['export']),
        openShortcuts: () => calls.push(['shortcuts']),
      };
      const select = verbs.callback('select', {
        latest: { current: room },
        track: (name, props) => calls.push([name, { ...props }]),
        requestNavigation: ({ key, run }) => run({ navigate: (href) => calls.push([key, href]) }),
        ROADMAP_SETTINGS: '/app/settings#roadmap',
      })();
      for (const id of ['share', 'coach', 'askAI', 'newStep', 'fork', 'activity', 'export', 'settings', 'shortcuts']) select[id](anchor);
      if (anchor) select.more();
      const told = (verb) => ['roadmap_verb', { verb, door, view: owner ? 'board' : 'graph', band: owner ? 'desktop' : 'phone' }];
      assert.deepEqual(calls, [
        told('share'), owner ? ['share dialog', anchor] : ['copy link'],
        ['coach', door, anchor ? { opener: anchor } : {}],
        told('askAI'), ['ask AI'],
        told('newStep'), ['new step', anchor],
        told('fork'), ['fork'],
        told('activity'), ['activity'],
        told('export'), ['export'],
        told('settings'), ['head:settings', '/app/settings#roadmap'],
        told('shortcuts'), ['shortcuts'],
        ...(anchor ? [told('more')] : []),
      ]);
    }
  }
});

test('a visitor\'s Share copies the link, treats a clipboard refusal as an outcome and discards stale successes', async () => {
  for (const outcome of ['done', 'failed', 'left']) {
    const calls = [];
    const shareRequestRef = { current: 0 };
    const copy = verbs.callback('copyLink', {
      treeId: 'sail', LINK_COPIED, shareRequestRef, currentTreeIdRef: { current: 'sail' },
      graphViewRef: { current: true },
      treeShareUrl: (id) => `https://windmill.test/t/${id}`,
      navigator: { clipboard: { writeText: async (url) => {
        calls.push(['copy', url]);
        if (outcome === 'failed') throw new Error('denied');
        if (outcome === 'left') shareRequestRef.current += 1;
      } } },
      showToast: (message, props) => calls.push(['toast', message, { ...props }]),
      track: (name, props) => calls.push(['event', name, { ...props }]),
    });
    await copy();
    assert.deepEqual(calls, [
      ['copy', 'https://windmill.test/t/sail'],
      outcome === 'failed'
        ? ['event', 'roadmap_graph_toast', { act: 'link', outcome: 'failed' }]
        : ['event', 'link_copy', {}],
      ...(outcome === 'done' ? [
        ['toast', 'Link copied', { surface: 'graph', act: 'link', holdMs: 6000 }],
        ['event', 'roadmap_graph_toast', { act: 'link', step: 'shown' }],
      ] : []),
    ]);
  }
});

test('Export uses displayed nodes through a held deletion and reports unexpected download failure', () => {
  const original = { id: 'sail', title: 'Learn to sail', kinds: [{ id: 'sky', label: 'Learn' }], nodes: [{ id: 'wind' }, { id: 'dock' }] };
  const displayed = [{ id: 'dock' }];
  const completed = new Set(['dock']);
  for (const failed of [false, true]) {
    const calls = [];
    const error = new Error('download failed');
    const exportRoadmap = verbs.callback('exportRoadmap', {
      projectionRef: { current: original }, boardTree: { nodes: displayed }, completed,
      buildRoadmapExport: (tree, progress) => {
        assert.deepEqual({ ...tree }, { ...original, nodes: displayed });
        assert.equal(progress.completed, completed);
        return { name: 'sail.md', text: 'plan' };
      },
      downloadExport: (file) => {
        calls.push(['download', file]);
        if (failed) throw error;
      },
      reportRoadmapFailure: (operation, failure) => calls.push(['failure', operation, failure]),
      track: (name, props) => calls.push(['event', name, { ...props }]),
    });
    exportRoadmap();
    assert.deepEqual(calls, [
      ['download', { name: 'sail.md', text: 'plan' }],
      ...(failed ? [['failure', 'roadmap-export', error]] : []),
      ['event', 'roadmap_export', { outcome: failed ? 'failed' : 'done', door: 'more' }],
    ]);
  }
});

test('Export without a projection or displayed tree reports a failed outcome without an Issue', () => {
  for (const [projection, boardTree] of [[null, { nodes: [] }], [{ id: 'sail' }, null]]) {
    const calls = [];
    const exportRoadmap = verbs.callback('exportRoadmap', {
      projectionRef: { current: projection }, boardTree,
      buildRoadmapExport: () => assert.fail('unavailable exports must not build'),
      downloadExport: () => assert.fail('unavailable exports must not download'),
      reportRoadmapFailure: () => assert.fail('unavailable projections are expected'),
      track: (name, props) => calls.push([name, { ...props }]),
    });
    exportRoadmap();
    assert.deepEqual(calls, [['roadmap_export', { outcome: 'failed', door: 'more' }]]);
  }
});

test('Activity hands the desktop Board to the Graph, keeps the tablet\'s and the phone\'s view, and toggles closed', () => {
  for (const breakpoint of ['desktop', 'tablet', 'phone']) {
    const calls = [];
    const scope = {
      requestNavigation: ({ run }) => run({}),
      activityEnabled: true, feedVisible: false, breakpoint, boardActive: true,
      switchView: (view, options) => calls.push(['view', view, options.keepFocus]),
      setSelectedId: (id) => calls.push(['select', id]), showActivity: () => calls.push('open'),
      closeActivity: () => calls.push('close'),
      track: (name, props) => calls.push([name, { ...props }]),
    };
    const open = (overrides) => verbs.callback('openActivity', { ...scope, ...overrides });
    open()('key');
    assert.deepEqual(calls, [
      ['roadmap_verb', { verb: 'activity', door: 'key', view: 'board', band: breakpoint }],
      ...(breakpoint === 'desktop' ? [['view', 'tree', true]] : []), ['select', null], 'open',
    ]);
    calls.length = 0;
    open()();
    assert.deepEqual(calls, [...(breakpoint === 'desktop' ? [['view', 'tree', true]] : []), ['select', null], 'open'], 'the head\'s row tells its own verb');
    calls.length = 0;
    open({ feedVisible: true })();
    assert.deepEqual(calls, ['close']);
    calls.length = 0;
    open({ activityEnabled: false })();
    assert.deepEqual(calls, []);
  }
});

test('Activity closes back to the head\'s control that holds it', () => {
  const calls = [];
  const close = verbs.callback('closeActivity', {
    hideActivity: () => calls.push('hide'),
    requestAnimationFrame: (frame) => frame(),
    focusRoomAction: (id) => calls.push(['focus', id]),
  });
  close();
  assert.deepEqual(calls, ['hide', ['focus', 'activity']]);
});

test('an Activity row opens its step and closes Activity, keeping the way back to the Graph', () => {
  for (const canvasView of [false, true]) {
    const calls = [];
    const graphStepReturnRef = { current: false };
    const open = verbs.callback('openActivityStep', {
      requestNavigation: ({ run }) => run({}),
      hideActivity: () => calls.push(['close']), canvasView, graphStepReturnRef,
      address: { open: (id, source) => calls.push(['step', id, source]) },
    });
    open('course');
    assert.deepEqual(calls, [['close'], ['step', 'course', 'activity']]);
    assert.equal(graphStepReturnRef.current, canvasView);
  }
});
