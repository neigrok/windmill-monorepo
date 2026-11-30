import test from 'node:test';
import assert from 'node:assert/strict';

import { gymMoment } from '../../../../src/products/gym/gymRuntime.js';
import {
  browserWith, confirmed, elementsOf, findByClass, gymAccount, loadScreen, renderHook, roomLog, settle, textOf,
} from '../harness.mjs';

const TODAY = gymMoment(Date.now()).today.text;

// The account's weigh-ins as the server confirmed them.
const weighIns = (entries) => entries.map(({ dateLocal, weightKg, recordedAt }) => confirmed('weighin', dateLocal, { kg: weightKg, recordedAt }));

const quietLog = () => roomLog();

const sheetOf = (tree) => elementsOf(tree).find((each) => typeof each.type === 'function' && each.type.name === 'WeighInSheet');
const chartOf = (tree) => elementsOf(tree).find((each) => typeof each.type === 'function' && each.type.name === 'DotChart');

// The log drawn whole, and the rail's chart drawn from the same weigh-ins.
const drawnLog = (LogList, props) => { const screen = LogList(props); return screen.type(screen.props); };
const tableOf = (tree) => elementsOf(tree).find((each) => each.type?.name === 'LogTable').props;
const weighInBands = (tree) => tableOf(tree).bands.filter((band) => band.kind === 'weigh-in');

// The rail's chart over the account's weigh-ins, and the days it hands back when a dot is picked.
async function chartRoom(t, { live = false } = {}) {
  const { BodyweightChart, useBodyweight } = await loadScreen('products/gym/bodyweight/Bodyweight.jsx');
  const picked = [];
  const screen = renderHook(t, () => BodyweightChart({ weights: useBodyweight(quietLog()), onPick: (day) => picked.push(day) }), { live });
  await settle();
  return { screen, picked };
}

test('the log weaves a weigh-in into its table: on a day with no workout, a band of its own', async (t) => {
  browserWith();
  await gymAccount(t, weighIns([{ dateLocal: TODAY, weightKg: 82.4, recordedAt: 1 }]));
  const { LogList } = await loadScreen('products/gym/Log.jsx');
  const screen = renderHook(t, () => drawnLog(LogList, { log: quietLog() }), { live: true });
  await settle();
  assert.deepEqual(weighInBands(screen.tree), [{ kind: 'weigh-in', day: TODAY, weightKg: 82.4, changeKg: null, sinceDays: null }]);
});

test('the shell bar’s Weigh in opens one sheet beside Add past workout, and the saved weight lands in the table', async (t) => {
  const now = Date.now();
  t.mock.timers.enable({ apis: ['Date'], now });
  browserWith();
  const gym = await gymAccount(t);
  const { LogList } = await loadScreen('products/gym/Log.jsx');
  const { getRoomActions } = await loadScreen('shell/roomActions.jsx');
  const unconfirmed = renderHook(t, () => drawnLog(LogList, { log: quietLog() }), { live: true });
  await settle();
  assert.deepEqual(getRoomActions().map(({ id, label, labelled }) => ({ id, label, labelled })),
    [{ id: 'weigh-in', label: 'Weigh in', labelled: false }, { id: 'past-workout', label: 'Add past workout', labelled: true }], 'a log share waits for an account the shell has settled');
  unconfirmed.unmount();
  const screen = renderHook(t, () => drawnLog(LogList, { log: quietLog(), signedIn: true }), { live: true });
  await settle();
  assert.deepEqual(getRoomActions().map(({ id }) => id), ['share-log', 'weigh-in', 'past-workout']);
  assert.equal(sheetOf(screen.tree), undefined);
  getRoomActions().find((action) => action.id === 'weigh-in').onSelect();
  const sheet = sheetOf(screen.tree);
  assert.equal(sheet.props.fixedDate ?? null, null, 'a new weigh-in defaults to today and allows another date');
  assert.equal(sheet.props.onDelete ?? null, null, 'nothing to delete yet');
  assert.equal(await sheet.props.onSave({ dateLocal: TODAY, weightKg: 82.4, recordedAt: 7 }), null);
  // The whole day is written again, stamped by the log's own clock at the moment it took the number.
  assert.deepEqual(gym.owed(), [`ready put weighin ${TODAY} kg recordedAt`]);
  await settle();
  assert.equal(sheetOf(screen.tree), undefined, 'the sheet closes on a landed write');
  assert.deepEqual(weighInBands(screen.tree), [{ kind: 'weigh-in', day: TODAY, weightKg: 82.4, changeKg: null, sinceDays: null }]);
  getRoomActions().find((action) => action.id === 'weigh-in').onSelect();
  assert.equal(elementsOf(screen.tree).filter((each) => each.type?.name === 'WeighInSheet').length, 1);
  sheetOf(screen.tree).props.onClose();
  assert.equal(sheetOf(screen.tree), undefined);
  screen.unmount();
  assert.deepEqual(getRoomActions(), [], 'the log’s verbs leave the shell bar with it');
});

test('a refused save shows the log’s own sentence in the sheet and leaves it open', async (t) => {
  browserWith();
  const gym = await gymAccount(t);
  const { LogList } = await loadScreen('products/gym/Log.jsx');
  const { getRoomActions } = await loadScreen('shell/roomActions.jsx');
  const screen = renderHook(t, () => drawnLog(LogList, { log: quietLog() }), { live: true });
  await settle();
  getRoomActions().find((action) => action.id === 'weigh-in').onSelect();
  // Another tab signed this account out under the open sheet: the log refuses the write, in its words.
  const commit = gym.engine.commit.bind(gym.engine);
  t.mock.method(gym.engine, 'commit', (scope, build) => commit(scope, (views) => build({ ...views, binding: '["rp_another","B"]' })));
  const refused = await sheetOf(screen.tree).props.onSave({ dateLocal: TODAY, weightKg: 82.4, recordedAt: 7 });
  assert.equal(refused, 'That wasn’t saved — the account on this browser changed.');
  assert.notEqual(sheetOf(screen.tree), undefined);
  assert.deepEqual(gym.owed(), []);
});

test('the sheet: a plain decimal field with no hint, a date defaulting to today, refusals one at a time on Save', async (t) => {
  browserWith();
  const { WeighInSheet } = await loadScreen('products/gym/bodyweight/Bodyweight.jsx');
  const saved = [];
  const screen = renderHook(t, () => WeighInSheet({ onSave: async (write) => { saved.push(write); return null; }, onClose: () => {} }));

  const input = findByClass(screen.tree, 'gym-weigh-input')[0];
  assert.equal(input.props.inputMode, 'decimal');
  assert.equal(input.props.type, 'text');
  assert.equal(findByClass(screen.tree, 'gym-weigh-hint').length, 0, 'both separators read; the field shows what was typed');
  assert.equal(findByClass(screen.tree, 'gym-weigh-date-input')[0].props.type, 'date');
  assert.equal(findByClass(screen.tree, 'gym-weigh-date-input')[0].props.value, TODAY);
  assert.equal(findByClass(screen.tree, 'gym-weigh-date-input')[0].props.max, TODAY, 'the picker’s range ends today');
  assert.equal(findByClass(screen.tree, 'gym-rungs').length, 0, 'no ladder');
  assert.equal(findByClass(screen.tree, 'gym-weigh-delete').length, 0, 'nothing to delete from a new weigh-in');

  findByClass(screen.tree, 'gym-weigh-save')[0].props.onClick();
  await settle();
  assert.equal(textOf(findByClass(screen.tree, 'gym-weigh-refusal')[0]), 'That is not a number yet.');
  assert.deepEqual(saved, []);

  findByClass(screen.tree, 'gym-weigh-input')[0].props.onChange({ target: { value: '82,4,1' } });
  assert.equal(findByClass(screen.tree, 'gym-weigh-refusal').length, 0, 'typing clears the refusal');
  findByClass(screen.tree, 'gym-weigh-save')[0].props.onClick();
  await settle();
  assert.equal(textOf(findByClass(screen.tree, 'gym-weigh-refusal')[0]), 'One decimal point only.');

  findByClass(screen.tree, 'gym-weigh-input')[0].props.onChange({ target: { value: '482' } });
  findByClass(screen.tree, 'gym-weigh-save')[0].props.onClick();
  await settle();
  assert.equal(textOf(findByClass(screen.tree, 'gym-weigh-refusal')[0]), 'Between 20 and 400 kg — check the number.');

  findByClass(screen.tree, 'gym-weigh-input')[0].props.onChange({ target: { value: '82,4' } });
  const tomorrow = new Date(); tomorrow.setDate(tomorrow.getDate() + 1);
  findByClass(screen.tree, 'gym-weigh-date-input')[0].props.onChange({ target: { value: gymMoment(tomorrow.getTime()).today.text } });
  assert.equal(findByClass(screen.tree, 'gym-weigh-refusal').length, 0, 'changing the date clears the refusal');
  findByClass(screen.tree, 'gym-weigh-save')[0].props.onClick();
  await settle();
  assert.equal(textOf(findByClass(screen.tree, 'gym-weigh-refusal')[0]), 'A weigh-in is not a forecast — today or earlier.');
  assert.deepEqual(saved, [], 'a forecast never reaches the log');

  findByClass(screen.tree, 'gym-weigh-date-input')[0].props.onChange({ target: { value: '2026-08-20' } });
  findByClass(screen.tree, 'gym-weigh-save')[0].props.onClick();
  await settle();
  assert.equal(saved.length, 1);
  assert.equal(saved[0].dateLocal, '2026-08-20');
  assert.equal(saved[0].weightKg, 82.4);
  assert.equal(saved[0].recordedAt, undefined, 'the commit supplies its own timestamp');
});

test('a unit change converts an edited field without changing its kilogram amount on Save', async (t) => {
  browserWith();
  const { WeighInSheet } = await loadScreen('products/gym/bodyweight/Bodyweight.jsx');
  const saved = [];
  let unit = 'kg';
  const screen = renderHook(t, () => WeighInSheet({ unit, fixedDate: '2026-08-20',
    onSave: async (write) => { saved.push(write); return null; }, onClose: () => {},
  }));
  const input = () => findByClass(screen.tree, 'gym-weigh-input')[0];
  input().props.onChange({ target: { value: '80' } });
  unit = 'lb';
  screen.redraw();
  assert.equal(input().props.value, '176.4');
  assert.equal(input().props['aria-label'], 'Bodyweight in lb');
  await findByClass(screen.tree, 'gym-weigh-save')[0].props.onClick();
  assert.deepEqual(saved, [{ dateLocal: '2026-08-20', weightKg: 80 }]);
});

test('the same sheet from a dot: the date fixed, the number prefilled, and a delete that is one press', async (t) => {
  browserWith();
  const { WeighInSheet } = await loadScreen('products/gym/bodyweight/Bodyweight.jsx');
  const deleted = [];
  const screen = renderHook(t, () => WeighInSheet({
    entry: { dateLocal: '2026-08-20', weightKg: 82.45, recordedAt: 1 },
    fixedDate: '2026-08-20',
    onSave: async () => null,
    onDelete: (dateLocal) => { deleted.push(dateLocal); },
    onClose: () => {},
  }));
  assert.equal(findByClass(screen.tree, 'gym-weigh-input')[0].props.value, '82.45');
  assert.equal(findByClass(screen.tree, 'gym-weigh-date-input').length, 0, 'the date is fixed to that day');
  assert.equal(textOf(findByClass(screen.tree, 'gym-weigh-date-fixed')[0]), 'Thu 20 Aug');
  assert.equal(textOf(findByClass(screen.tree, 'gym-weigh-delete')[0]), 'Delete weigh-in');

  // No question in front of an act the window can take back, and Save never leaves to make room for one.
  findByClass(screen.tree, 'gym-weigh-delete')[0].props.onClick();
  await settle();
  assert.deepEqual(deleted, ['2026-08-20']);
  assert.equal(findByClass(screen.tree, 'gym-confirm').length, 0);
  assert.equal(findByClass(screen.tree, 'gym-weigh-save').length, 1);
});

test('the chart: a dot per weigh-in in the stated window, its caption and gap, and a dot opening its weigh-in', async (t) => {
  browserWith();
  const today = new Date();
  const daysAgo = (days) => { const day = new Date(today); day.setDate(day.getDate() - days); return gymMoment(day.getTime()).today.text; };
  await gymAccount(t, weighIns([
    { dateLocal: daysAgo(120), weightKg: 84, recordedAt: 1 },
    { dateLocal: daysAgo(30), weightKg: 83.1, recordedAt: 2 },
    { dateLocal: daysAgo(2), weightKg: 82.4, recordedAt: 3 },
  ]));
  const { screen, picked } = await chartRoom(t);
  assert.equal(textOf(findByClass(screen.tree, 'gym-section-title')[0]), 'Bodyweight');
  const chart = chartOf(screen.tree);
  assert.equal(chart.props.points.length, 2, 'the 90-day window by default');
  assert.equal(findByClass(screen.tree, 'gym-weight-chart-caption').map(textOf)[0], 'last 90 days · 2 weigh-ins');
  assert.equal(chart.props.joins(chart.props.points[0], chart.props.points[1]), false, 'the gap is named, and the line breaks');
  assert.equal(chart.props.domain.to, new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime());

  const tabs = elementsOf(screen.tree).find((each) => each.type?.name === 'Tabs');
  assert.deepEqual(tabs.props.tabs, [{ value: '90', label: '90 days' }, { value: 'all', label: 'All' }]);
  tabs.props.onChange('all');
  assert.equal(chartOf(screen.tree).props.points.length, 3);
  assert.equal(findByClass(screen.tree, 'gym-weight-chart-caption').map(textOf)[0], 'the whole series · 3 weigh-ins');
  chartOf(screen.tree).props.onPick(chartOf(screen.tree).props.points[1]);
  assert.deepEqual(picked, [daysAgo(30)]);
});

test('a served row dated after the device’s local today is never in the table and never a dot', async (t) => {
  browserWith();
  const forecast = { dateLocal: '2031-01-05', weightKg: 70, recordedAt: 9 };
  await gymAccount(t, weighIns([{ dateLocal: TODAY, weightKg: 82.4, recordedAt: 1 }, forecast]));
  const { LogList } = await loadScreen('products/gym/Log.jsx');
  const log = renderHook(t, () => drawnLog(LogList, { log: quietLog(), hash: '#/gym/log?only=bodyweight' }), { live: true });
  await settle();
  assert.deepEqual(weighInBands(log.tree).map((band) => band.day), [TODAY]);
  const { screen } = await chartRoom(t);
  assert.deepEqual(chartOf(screen.tree).props.points.map((point) => point.dateLocal), [TODAY]);
  elementsOf(screen.tree).find((each) => each.type?.name === 'Tabs').props.onChange('all');
  assert.deepEqual(chartOf(screen.tree).props.points.map((point) => point.dateLocal), [TODAY]);
});

test('the weight history with nothing to draw says so in words and draws no frame', async (t) => {
  browserWith();
  await gymAccount(t);
  const { LogList } = await loadScreen('products/gym/Log.jsx');
  const log = renderHook(t, () => drawnLog(LogList, { log: quietLog(), hash: '#/gym/log?only=bodyweight' }), { live: true });
  await settle();
  assert.deepEqual(findByClass(log.tree, 'gym-log-empty').flatMap((block) => elementsOf(block).filter((each) => each.type === 'p').map(textOf)),
    ['No weigh-ins yet.', 'Weigh in from the log and the number lands here.']);
  const { screen } = await chartRoom(t);
  assert.equal(chartOf(screen.tree), undefined);
});

for (const renderAfterMidnight of ['changing the window', 'resuming the tab', 'the active tab reaches midnight']) {
  test(`an offline chart follows the real local day after midnight when ${renderAfterMidnight}`, async (t) => {
    const automatic = renderAfterMidnight === 'the active tab reaches midnight';
    t.mock.timers.enable({ apis: automatic ? ['Date', 'setTimeout'] : ['Date'], now: new Date(2027, 0, 15, 23, 59).getTime() });
    const browser = browserWith();
    navigator.onLine = false;
    const gym = await gymAccount(t, [
      confirmed('weighin', '2026-10-18', { kg: 80, recordedAt: 1 }),
      confirmed('weighin', '2027-01-15', { kg: 81, recordedAt: 2 }),
      confirmed('weighin', '2027-01-16', { kg: 82, recordedAt: 3 }),
    ]);
    const { screen } = await chartRoom(t, { live: true });
    const snapshot = gym.engine.observe('self/gym').getSnapshot();
    const chart = () => {
      const { points, domain } = chartOf(screen.tree).props;
      return { to: domain.to, days: points.map((point) => point.dateLocal) };
    };
    assert.deepEqual(chart(), { to: new Date(2027, 0, 15).getTime(), days: ['2026-10-18', '2027-01-15'] });

    if (automatic) t.mock.timers.tick(120_000);
    else {
      browser.hide();
      t.mock.timers.setTime(new Date(2027, 0, 16, 0, 1).getTime());
      if (renderAfterMidnight === 'resuming the tab') browser.show();
      else {
        const tabs = () => elementsOf(screen.tree).find((each) => typeof each.type === 'function' && each.type.name === 'Tabs');
        tabs().props.onChange('all');
        tabs().props.onChange('90');
      }
    }

    assert.equal(gym.engine.observe('self/gym').getSnapshot(), snapshot, 'no sync update caused this render');
    assert.deepEqual(chart(), { to: new Date(2027, 0, 16).getTime(), days: ['2027-01-15', '2027-01-16'] });
  });
}

for (const outcome of ['commits', 'fails']) {
  test(`a stalled weigh-in delete hides both the dot and log reading until it ${outcome}`, async (t) => {
    t.mock.timers.enable({ apis: ['Date'], now: new Date(2027, 0, 15, 12).getTime() });
    browserWith();
    const entry = { dateLocal: '2027-01-15', weightKg: 80, recordedAt: 1 };
    const gym = await gymAccount(t, weighIns([entry]));
    const { useTrainingLog } = await loadScreen('products/gym/useTrainingLog.js');
    const { BodyweightChart, useBodyweight } = await loadScreen('products/gym/bodyweight/Bodyweight.jsx');
    const { LogList } = await loadScreen('products/gym/Log.jsx');
    const room = renderHook(t, () => {
      const log = useTrainingLog();
      const weights = useBodyweight(log);
      return { log, screen: BodyweightChart({ weights }), logScreen: drawnLog(LogList, { log }), weights };
    }, { live: true });
    await settle();
    const drawn = () => {
      const band = weighInBands(room.tree.logScreen)[0];
      return { days: chartOf(room.tree.screen)?.props.points.map((point) => point.dateLocal) ?? [],
        latest: band ? { dateLocal: band.day, weightKg: band.weightKg, recordedAt: entry.recordedAt } : null,
        stance: room.tree.weights.weights.stance, quiet: findByClass(room.tree.screen, 'gym-quiet').map(textOf) };
    };
    const shown = { days: [entry.dateLocal], latest: entry, stance: 'holding', quiet: [] };
    const hidden = { days: [], latest: null, stance: 'holding', quiet: [] };
    assert.deepEqual(drawn(), shown);

    let release;
    let entered;
    const gate = new Promise((resolve) => { release = resolve; });
    const started = new Promise((resolve) => { entered = resolve; });
    const transact = gym.engine.store.transact.bind(gym.engine.store);
    const stalled = t.mock.method(gym.engine.store, 'transact', async (...args) => {
      entered();
      await gate;
      if (outcome === 'fails') throw new DOMException('storage refused', 'QuotaExceededError');
      return transact(...args);
    });
    tableOf(room.tree.logScreen).editor.removeWeighIn(entry.dateLocal);
    try {
      await started;
      assert.deepEqual(gym.owed(), [], 'the delete has not reached durable storage');
      assert.deepEqual([room.tree.log.transient.text, room.tree.log.transient.action.label], ['Weigh-in deleted.', 'Undo']);
      assert.equal(sheetOf(room.tree.screen), undefined);
      assert.deepEqual(drawn(), hidden);
    } finally {
      release();
      await settle();
      stalled.mock.restore();
    }

    if (outcome === 'commits') {
      assert.deepEqual(gym.owed(), [`held delete weighin ${entry.dateLocal}`]);
      assert.deepEqual(drawn(), hidden);
      await room.tree.log.transient.action.run();
      await settle();
      assert.equal(room.tree.log.transient, null);
    } else {
      assert.equal(room.tree.log.held.length, 0);
      assert.equal(room.tree.log.transient.text, 'That weigh-in wasn’t deleted — this device couldn’t store it.');
      assert.equal(room.tree.log.transient.action, null);
    }
    assert.deepEqual(gym.owed(), []);
    assert.deepEqual(drawn(), shown, 'Undo or a failed commit restores the dot and reading together');
  });
}
