import test from 'node:test';
import assert from 'node:assert/strict';

import { BrowserSyncEngine } from '../../../../src/platform/sync/engine.js';
import { registry } from '../../../../src/platform/sync/schema.js';
import { syncSession } from '../../../../src/platform/sync/session.js';
import { KG, LB, spellWeightsIn, weightUnit } from '../../../../src/products/gym/units.js';
import { createGymApi } from '../../../../src/products/gym/gymRuntime.js';
import { environment, until } from '../../../platform/sync/fakes.js';
import { browserWith, confirmed, elementsOf, gymAccount, loadScreen, renderHook, settle, textOf } from '../harness.mjs';

// Gym's section as Settings draws it over `engine` for the seat `auth` is: each row's label, purpose and what it says of its
// last change, the Select, the Switch and the units bar as the section hands them their props (a child component is not
// drawn here), and what the copy holds.
async function drawn(t, engine, auth = { status: 'signed-in', user: { id: 'A', name: 'Ann' } }) {
  const { GymSettingsSection } = await loadScreen('products/gym/settings/GymSettingsSection.jsx');
  const { Select } = await loadScreen('design-system/forms/Select.jsx');
  const { Switch } = await loadScreen('design-system/forms/Switch.jsx');
  const screen = renderHook(t, () => GymSettingsSection({ id: 'gym', title: 'Gym' }), { live: true, context: auth });
  await settle();
  const one = (type) => elementsOf(screen.tree).find((item) => item.type === type);
  const rows = () => elementsOf(screen.tree).filter((item) => item.type?.name === 'Row')
    .map(({ props }) => [props.label, props.description, props.note && textOf(props.note.props.children)].filter(Boolean).join(' · '));
  return {
    screen,
    words: () => (screen.tree ? rows() : null),
    select: () => one(Select).props,
    toggle: () => one(Switch).props,
    choose: async (value) => { one(Select).props.onChange(value); await settle(); },
    sound: async (on) => { one(Switch).props.onChange(on); await settle(); },
    units: () => elementsOf(screen.tree).find((item) => item.type?.name === 'SegmentedControl').props,
    unit: async (unit) => {
      elementsOf(screen.tree).find((item) => item.type?.name === 'SegmentedControl').props.onChange(unit);
      await settle();
    },
    stored: () => createGymApi(engine).preferences(),
  };
}

async function section(t, preferences, rows = [], auth = undefined) {
  const gym = await gymAccount(t, [...(preferences ? [confirmed('prefs', 'prefs', preferences)] : []), ...rows]);
  return { gym, ...await drawn(t, gym.engine, auth) };
}

test('the section draws Units, Default rest, Rest sound and the Notes door, and offers the routine editor’s rests', async (t) => {
  t.after(() => spellWeightsIn(KG));
  browserWith();
  const { screen, words, select, toggle, units } = await section(t, { units: 'kg', restSeconds: 135, restSound: false });
  assert.deepEqual({ id: screen.tree.props.id, purpose: screen.tree.props.purpose }, { id: 'gym', purpose: 'How the training log counts and rests.' });
  assert.deepEqual(words(), ['Units', 'Default rest · For movements on Default', 'Rest sound · A tone and a buzz when rest is up',
    'Notes · What you write for Coach.']);
  assert.deepEqual({ label: units().label, value: units().value, options: units().options.map((option) => option.label) },
    { label: 'Weight units', value: 'kg', options: ['kg', 'lb'] });
  assert.equal(elementsOf(screen.tree).find((item) => item.props.href)?.props.href, '/app/gym#/gym/notes', 'Notes opens in the gym\'s room');
  const { value, options, compact, labelledBy } = select();
  assert.deepEqual({ value, compact, labels: options.map((option) => option.label) },
    { value: '135', compact: true, labels: ['Off', '0:30', '1:00', '1:30', '2:00', '2:15', '2:30', '3:00', '4:00', '5:00'] },
    'a stored rest no routine offers is offered where it falls');
  assert.deepEqual({ checked: toggle().checked, label: toggle().label }, { checked: false, label: undefined });
  const named = (id) => elementsOf(screen.tree).find((item) => item.props.labelId === id)?.props.label;
  assert.deepEqual([named(labelledBy), named(toggle().labelledBy)], ['Default rest', 'Rest sound'], 'each control is named by its row');
});

test('a fresh copy reads Off and sound on, and a default chosen writes the rest alone, says Saved. for a beat, then rests', async (t) => {
  browserWith();
  const { gym, words, select, choose, stored } = await section(t, null);
  assert.deepEqual([select().value, select().options.map((option) => option.label)],
    ['off', ['Off', '0:30', '1:00', '1:30', '2:00', '2:30', '3:00', '4:00', '5:00']]);
  await choose('90');
  assert.deepEqual(gym.owed(), ['ready write prefs prefs restSeconds']);
  assert.deepEqual(await stored(), { units: 'kg', restSeconds: 90, restSound: true, confirmHaptic: true, confirmSound: false });
  assert.equal(select().value, '90');
  assert.deepEqual(words()[1], 'Default rest · For movements on Default · Saved.');
  await new Promise((resolve) => setTimeout(resolve, 1700));
  assert.deepEqual(words()[1], 'Default rest · For movements on Default');
  await choose('off');
  assert.deepEqual(gym.owed(), ['ready write prefs prefs restSeconds', 'ready write prefs prefs restSeconds']);
  assert.equal((await stored()).restSeconds, undefined, 'Off is no default rest');
});

test('Rest sound writes the sound alone and says Saved. under its own row', async (t) => {
  browserWith();
  const { gym, words, toggle, sound, stored } = await section(t, { units: 'lb', restSeconds: 120, confirmSound: true });
  t.after(() => spellWeightsIn(KG));
  await sound(false);
  assert.deepEqual(gym.owed(), ['ready write prefs prefs restSound']);
  assert.deepEqual(await stored(), { units: 'lb', restSeconds: 120, restSound: false, confirmHaptic: true, confirmSound: true });
  assert.equal(toggle().checked, false);
  assert.deepEqual(words(), ['Units · A backfill, a correction, a routine target — typed in kg.', 'Default rest · For movements on Default',
    'Rest sound · A tone and a buzz when rest is up · Saved.', 'Notes · What you write for Coach.']);
});

test('a default the browser cannot store returns to the stored rest and says so under its row until the next change', async (t) => {
  browserWith();
  const { gym, words, select, choose, stored } = await section(t, { restSeconds: 90 });
  gym.refuseWrites();
  await choose('120');
  assert.equal(select().value, '90');
  assert.equal((await stored()).restSeconds, 90);
  assert.equal(words()[1], 'Default rest · For movements on Default · That setting didn’t save — this device couldn’t store it.');
  await new Promise((resolve) => setTimeout(resolve, 1700));
  assert.equal(words()[1], 'Default rest · For movements on Default · That setting didn’t save — this device couldn’t store it.', 'it promises nothing and stays');
});

test('a refusal says its own sentence under the row that was refused', async (t) => {
  browserWith();
  const { gym, words, sound } = await section(t, { restSound: true });
  const commit = gym.engine.commit.bind(gym.engine);
  t.mock.method(gym.engine, 'commit', (scope, build) => commit(scope, (views) => build({ ...views, binding: '["rp_another","B"]' })));
  await sound(false);
  assert.equal(words()[2], 'Rest sound · A tone and a buzz when rest is up · That wasn’t saved — the account on this browser changed.');
});

test('a units save the device cannot keep reverts to the units the store holds, and says so under Units', async (t) => {
  t.after(() => spellWeightsIn(KG));
  browserWith();
  const { gym, words, units, unit, stored } = await section(t, { units: 'kg', restSeconds: 90 });
  await unit(LB);
  assert.equal(weightUnit(), 'lb');
  gym.refuseWrites();
  await unit(KG);
  assert.equal(weightUnit(), 'lb');
  assert.equal(units().value, 'lb');
  assert.equal((await stored()).units, 'lb');
  assert.equal(words()[0], 'Units · A backfill, a correction, a routine target — typed in kg. · That setting didn’t save — this device couldn’t store it.');
});

test('while a workout is open, Default rest names the workout that follows it', async (t) => {
  browserWith();
  const startedAt = Date.now() - 10 * 60_000;
  const { words } = await section(t, null, [confirmed('session', 'session_a', { startedAt, plan: { routine: 'Upper A', entries: [{ exerciseId: 'bench-press' }] } })]);
  assert.equal(words()[1], 'Default rest · For movements on Default · Upper A follows it');
});

test('an open workout whose every movement has a rest of its own follows no default, and Default rest names none', async (t) => {
  browserWith();
  const startedAt = Date.now() - 10 * 60_000;
  const { words } = await section(t, { restSeconds: 120 }, [confirmed('session', 'session_a', { startedAt,
    plan: { routine: 'Own rest', entries: [{ exerciseId: 'bench-press', restSeconds: 90 }, { exerciseId: 'pull-up', restSeconds: 60 }] } })]);
  assert.equal(words()[1], 'Default rest · For movements on Default');
});

test('a lapsed session’s section, over the account’s copy with nobody signed in, leaves the account’s Notes out', async (t) => {
  browserWith();
  const { words } = await section(t, { restSeconds: 120 }, [], { status: 'ghost', user: null });
  assert.deepEqual(words(), ['Units', 'Default rest · For movements on Default', 'Rest sound · A tone and a buzz when rest is up']);
});

test('a save still says Saved. when the tab draws its replica again before the save ends, a new api over the same binding', async (t) => {
  browserWith();
  const { gym, screen, words, select } = await section(t, { restSeconds: 90 });
  const session = syncSession.getSnapshot();
  let release;
  const held = new Promise((resolve) => { release = resolve; });
  const commit = gym.engine.commit.bind(gym.engine);
  t.mock.method(gym.engine, 'commit', async (...args) => { await held; return commit(...args); });
  select().onChange('120');
  syncSession.getSnapshot.mock.mockImplementation(() => ({ ...session, ready: false }));
  screen.redraw();
  assert.equal(screen.tree, null, 'no replica drawn, no section');
  syncSession.getSnapshot.mock.mockImplementation(() => session);
  screen.redraw();
  release();
  await settle();
  assert.deepEqual([select().value, words()[1]], ['120', 'Default rest · For movements on Default · Saved.']);
});

test('while a signed-in copy’s first pull runs, the section draws nothing and spells no unit, then draws the account’s', async (t) => {
  t.after(() => spellWeightsIn(KG));
  browserWith();
  spellWeightsIn(LB);
  const gym = await gymAccount(t, []);
  await gym.engine.write(null, (device) => {
    device.activeReplica.cursors['self/gym'] = { ...device.activeReplica.cursorOf('self/gym'), booted: false };
  }, ['self/gym']);
  const { screen, words } = await drawn(t, gym.engine);
  assert.deepEqual([screen.tree, weightUnit()], [null, 'lb']);
  await gym.engine.write(null, (device) => {
    device.activeReplica.putConfirmed('self/gym', { ...confirmed('prefs', 'prefs', { units: 'lb', restSeconds: 120 }), seq: 1 });
    device.activeReplica.cursors['self/gym'] = { ...device.activeReplica.cursorOf('self/gym'), booted: true };
  }, ['self/gym']);
  await settle();
  assert.deepEqual([words(), weightUnit()], [['Units · A backfill, a correction, a routine target — typed in kg.', 'Default rest · For movements on Default',
    'Rest sound · A tone and a buzz when rest is up', 'Notes · What you write for Coach.'], 'lb']);
});

test('signed out, the section runs on the browser’s own copy and leaves the account’s Notes out', async (t) => {
  browserWith();
  const env = environment();
  env.options.registry = registry;
  const engine = await BrowserSyncEngine.open(env.options);
  t.after(() => engine.close());
  t.mock.method(syncSession, 'getSnapshot', () => ({ engine, ready: true, signedIn: false, account: null, online: true, error: false }));
  assert.equal(engine.getSnapshot().state, 'anon');
  const { words, choose, stored } = await drawn(t, engine, { status: 'ghost', user: null });
  assert.deepEqual(words(), ['Units', 'Default rest · For movements on Default', 'Rest sound · A tone and a buzz when rest is up']);
  await choose('300');
  await until(() => engine.device.activeReplica.entries().length === 1);
  assert.equal((await stored()).restSeconds, 300);
  assert.deepEqual(engine.device.activeReplica.entries().map(({ intent }) => intent.d.map(({ t: type, f }) => [type, Object.keys(f)])),
    [[['prefs', ['restSeconds']]]]);
});

test('another tab’s sign-out leaves the section empty until the shell catches up, never the browser’s signed-out units', async (t) => {
  t.after(() => spellWeightsIn(KG));
  browserWith();
  const { gym, screen, select } = await section(t, { units: 'lb' });
  assert.equal(select().value, 'off');
  gym.engine.setOnline(false);
  await gym.engine.beginSignOut();
  assert.equal((await gym.engine.finishSignOut({ choice: 'keep' })).complete, true);
  await settle();
  assert.deepEqual([gym.engine.getSnapshot().state, screen.tree], ['anon', null]);
  assert.deepEqual(gym.engine.device.activeReplica.outbox, []);
});
