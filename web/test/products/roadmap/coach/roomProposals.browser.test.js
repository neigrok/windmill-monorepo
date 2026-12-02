// Coach's proposals in the roadmap room, in Chromium, on the room that reads the device's copy with Coach on, its engine
// syncing with the reference server and the AI service played (boards 07.1, 07.2, 08.1, 08.2, 10.2 and 10.3): a turn that
// proposes leaves a card, Review is Preview over the room beside a docked Coach and the review sheet below that width,
// and Apply, Reject and the Undo of an Apply are the person's own acts on the device's copy.

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { boardColumns } from '../browserFixture.js';
import { DESK, PHONE, TREE, ask, play, settled, startCoachRoom, told } from './coachRoomHost.js';

const room = await startCoachRoom();
after(() => room.stop());

const TABLET = { viewport: { width: 1024, height: 800 }, reducedMotion: 'reduce', timezoneId: 'UTC' };
// The boards' proposal of three changes: a supervised sail before the solo one, and the rigging rewritten as a checklist.
const THREE = { treeId: TREE, changes: [
  { op: 'add_step', ref: 'new:instructor', label: 'Sail with an instructor', kind: 'build', prerequisites: ['triangle'] },
  { op: 'connect', nodeId: 'solo', prerequisiteId: 'new:instructor' },
  { op: 'disconnect', nodeId: 'solo', prerequisiteId: 'triangle' },
  { op: 'describe', nodeId: 'rig', description: 'Halyards, sheets, rudder, then the bung: a checklist.' },
] };
const RESTING = ['locked: Leave the dock, Sail a triangle, Sail solo', 'upNext: Read the wind, Tie a bowline', 'done: Choose a sailing course, Name the boat parts, Rig the boat'];
// The Board with the proposal's new step standing in Locked, as a preview draws it and as Apply leaves it.
const WITH_THE_NEW_STEP = ['locked: Leave the dock, Sail a triangle, Sail with an instructor, Sail solo', RESTING[1], RESTING[2]];

const card = (page) => page.locator('.st-coach-proposal');
const cardSays = (page, at = 0) => card(page).nth(at).evaluate((element) => ({
  head: [...element.querySelectorAll('.st-coach-proposal-title, .st-coach-proposal-count')].map((line) => line.textContent),
  lines: [...element.querySelectorAll('.st-coach-change-title')].map((line) => line.textContent),
  more: element.querySelector('.st-coach-proposal-more')?.textContent ?? null,
  buttons: [...element.querySelectorAll('.st-coach-button')].map((button) => button.textContent),
  outcome: element.querySelector('.st-coach-proposal-outcome')?.textContent ?? null,
  thumbnail: element.querySelectorAll('.st-coach-proposal-thumb svg').length,
}));
const bar = (page) => page.locator('.st-coach-review-bar');
const sheet = (page) => page.locator('dialog.wm-sheet');

// Coach opened from the room's own door and asked once: it proposes, then answers.
async function proposed(page, proposal = THREE, { door = '[data-room-action="coach"]', answer = 'Add a supervised sail first.' } = {}) {
  if (await page.locator('.st-coach-input').count() === 0) await page.locator(door).click();
  await play(page, { calls: [{ name: 'propose_roadmap_change', input: proposal }] }, { text: answer });
  await ask(page, 'Is my plan realistic?');
  await page.locator('.st-coach-bubble--coach', { hasText: answer }).waitFor();
  await settled(page);
  await card(page).last().waitFor();
}

test('a turn that proposes leaves its card under the answer; docked, Review turns Preview on over the Board and the Graph with the review bar, the room takes no edit, and Esc, the bar\'s exit and the pressed Reviewing each end it', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  assert.deepEqual({ said: await cardSays(page), order: await page.locator('.st-coach-log > li').last().evaluate((message) => [...message.children].map((child) => child.className.split(' ')[0])) }, {
    said: { head: ['Learn to sail', '3 suggested changes'], lines: ['Add Sail with an instructor', 'Sail solo follows the new step', 'Rewrite Rig the boat’s description'],
      more: null, buttons: ['Reject', 'Review'], outcome: null, thumbnail: 1 },
    order: ['st-coach-bubble', 'st-coach-line', 'st-coach-proposal'],
  });

  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).waitFor();
  await page.locator('.st-board-card.is-proposed-added').waitFor();
  const previewed = {
    bar: await bar(page).evaluate((element) => [element.querySelector('p').textContent, [...element.querySelectorAll('button')].map((button) => button.getAttribute('aria-label') ?? button.textContent)]),
    seated: await bar(page).evaluate((element) => element.closest('.st-root') !== null && element.closest('.st-coach') === null),
    reviewing: await card(page).getByRole('button', { name: 'Reviewing' }).getAttribute('aria-pressed'),
    columns: await boardColumns(page),
    marks: await page.locator('.st-board-card.is-proposed:not(.is-proposed-kept)').evaluateAll((cards) => cards.map((each) => each.innerText.split('\n').slice(0, 2).join(' · '))),
  };

  // The keys and the doors that would change the roadmap do nothing, and no card opens its step.
  await page.locator('.st-board-card[data-step-id="wind"]').focus();
  for (const key of ['Enter', 'c', 'Delete', 'Meta+z']) await page.keyboard.press(key);
  await page.getByRole('button', { name: 'New step', exact: true }).first().click();
  const untouched = { dialogs: await page.getByRole('dialog').count(), step: await page.getByRole('article', { name: 'Read the wind', exact: true }).count(), bands: await page.locator('.st-board-toast').count(), columns: await boardColumns(page) };

  // Switching to the Graph keeps the preview: the scene is drawing the same proposal.
  await page.getByRole('button', { name: 'Graph', exact: true }).click();
  await page.waitForFunction(() => document.querySelector('.st-view-layer--board.is-active') === null);
  const onGraph = { bar: await bar(page).count(), drawn: await page.evaluate(() => window.previews) };

  await page.keyboard.press('Escape');
  await bar(page).waitFor({ state: 'detached' });
  const ended = { panel: await page.getByRole('complementary', { name: 'Coach', exact: true }).count(), drawn: await page.evaluate(() => window.previews.at(-1)), button: (await cardSays(page)).buttons };
  await page.getByRole('button', { name: 'Board', exact: true }).click();
  await page.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).waitFor({ state: 'detached' });
  const restored = { columns: await boardColumns(page), marks: await page.locator('.st-board-card.is-proposed').count() };

  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).getByRole('button', { name: 'Exit preview' }).click();
  await bar(page).waitFor({ state: 'detached' });
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await card(page).getByRole('button', { name: 'Reviewing' }).click();
  await bar(page).waitFor({ state: 'detached' });

  assert.deepEqual({ previewed, untouched, onGraph, ended, restored, events: await told(page, 'roadmap_proposal'), failures: page.failures }, {
    previewed: {
      bar: ['Previewing 3 changes', ['Exit preview', 'Reject', 'Apply']], seated: true, reviewing: 'true',
      columns: WITH_THE_NEW_STEP,
      marks: ['Sail with an instructor · New step', 'Sail solo · Changed', 'Rig the boat · Changed'],
    },
    untouched: { dialogs: 0, step: 0, bands: 0, columns: previewed.columns },
    onGraph: { bar: 1, drawn: [{ marks: [['rig', 'changed'], [await page.evaluate(() => window.previews[0].marks[1][0]), 'added']],
      links: await page.evaluate(() => window.previews[0].links) }] },
    ended: { panel: 1, drawn: 'cleared', button: ['Reject', 'Review'] },
    restored: { columns: RESTING, marks: 0 },
    events: ['roadmap_proposal_review_opened', 'roadmap_proposal_review_opened', 'roadmap_proposal_review_opened'],
    failures: [],
  });
  assert.deepEqual(onGraph.drawn[0].links.map((link) => link.split(' ')[1]).sort(), ['added', 'added', 'removed']);
});

test('in a 1280 window Coach docks beside a room in its tablet layout: Review previews the proposal on the columns that stand and on the Graph, a change in the railed column shows once that column stands, the bar sits clear of the Graph\'s camera, the room takes no edit, Esc restores it, and Apply lands with its Undo', async (t) => {
  const page = await room.ownersRoom(t, { ...DESK, viewport: { width: 1280, height: 900 } });
  await proposed(page);
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).waitFor();
  await page.locator('.st-board-card.is-proposed-added').waitFor();
  const marks = () => page.locator('.st-board-card.is-proposed:not(.is-proposed-kept)').evaluateAll((cards) => cards.map((each) => each.innerText.split('\n').slice(0, 2).join(' · ')));
  const previewed = {
    room: await page.evaluate(() => ({ width: document.querySelector('.st-root').clientWidth, columns: document.querySelectorAll('.st-board-columns-column').length, rails: document.querySelectorAll('.st-board-columns-rail').length })),
    bar: await bar(page).evaluate((element) => [element.querySelector('p').textContent, [...element.querySelectorAll('button')].map((button) => button.getAttribute('aria-label') ?? button.textContent)]),
    seated: await bar(page).evaluate((element) => element.closest('.st-root') !== null && element.closest('.st-coach') === null),
    marks: await marks(),
  };
  // Done is the rail, and its Show stands it up with the change it holds.
  await page.locator('.st-board-columns-show').click();
  await page.locator('.st-board-card.is-proposed', { hasText: 'Rig the boat' }).waitFor();
  const stood = await marks();
  await page.locator('.st-board-columns-show').click();
  await page.locator('.st-board-card.is-proposed-added').waitFor();

  await page.locator('.st-board-card[data-step-id="wind"]').focus();
  for (const key of ['Enter', 'c', 'Delete', 'Meta+z']) await page.keyboard.press(key);
  await page.getByRole('button', { name: 'New step', exact: true }).first().click();
  const untouched = { dialogs: await page.getByRole('dialog').count(), step: await page.getByRole('article', { name: 'Read the wind', exact: true }).count(), bands: await page.locator('.st-board-toast').count() };

  await page.getByRole('button', { name: 'Graph', exact: true }).click();
  await page.waitForFunction(() => document.querySelector('.st-view-layer--board.is-active') === null);
  await page.locator('.st-graph-camera').waitFor();
  const onGraph = { bar: await bar(page).count(), drawn: await page.evaluate(() => window.previews.filter((each) => each !== 'cleared').length),
    clear: await page.evaluate(() => {
      const seat = document.querySelector('.st-coach-review-bar').getBoundingClientRect();
      const camera = document.querySelector('.st-graph-camera').getBoundingClientRect();
      return seat.bottom <= camera.top || seat.right <= camera.left;
    }) };
  await page.keyboard.press('Escape');
  await bar(page).waitFor({ state: 'detached' });
  const ended = await page.evaluate(() => window.previews.at(-1));
  await page.getByRole('button', { name: 'Board', exact: true }).click();
  await page.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).waitFor({ state: 'detached' });
  const restored = await page.locator('.st-board-card.is-proposed').count();

  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).getByRole('button', { name: 'Apply', exact: true }).click();
  const band = page.locator('.st-board-toast');
  await band.filter({ hasText: 'Applied · 3 changes' }).waitFor();
  await card(page).locator('.st-coach-proposal-outcome', { hasText: 'Applied' }).waitFor();
  await page.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).waitFor();
  const applied = { band: await band.innerText(), bar: await bar(page).count() };
  await band.getByRole('button', { name: 'Undo', exact: true }).click();
  await card(page).locator('.st-coach-proposal-outcome', { hasText: 'Undone' }).waitFor();
  await page.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).waitFor({ state: 'detached' });

  assert.deepEqual({ previewed, stood, untouched, onGraph, ended, restored, applied, events: await told(page, 'roadmap_proposal'), failures: page.failures }, {
    previewed: { room: { width: 864, columns: 2, rails: 1 }, bar: ['Previewing 3 changes', ['Exit preview', 'Reject', 'Apply']], seated: true,
      marks: ['Sail with an instructor · New step', 'Sail solo · Changed'] },
    stood: ['Rig the boat · Changed'],
    untouched: { dialogs: 0, step: 0, bands: 0 },
    onGraph: { bar: 1, drawn: 1, clear: true }, ended: 'cleared', restored: 0,
    applied: { band: 'Applied · 3 changes\nUndo', bar: 0 },
    events: ['roadmap_proposal_review_opened', 'roadmap_proposal_review_opened', 'roadmap_proposal_decided {"decision":"applied","door":"review"}', 'roadmap_proposal_undone {"outcome":"undone"}'],
    failures: [],
  });
});

test('Apply lands whole as the person\'s own act: the card reads Applied, the band says how many changes and offers Undo, Undo takes all of it back and the card reads Undone, with nothing left to press', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).getByRole('button', { name: 'Apply', exact: true }).click();
  const band = page.locator('.st-board-toast');
  await band.filter({ hasText: 'Applied · 3 changes' }).waitFor();
  await card(page).locator('.st-coach-proposal-outcome', { hasText: 'Applied' }).waitFor();
  await page.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).waitFor();
  const applied = { band: await band.innerText(), card: await cardSays(page), bar: await bar(page).count(), columns: await boardColumns(page),
    row: await page.evaluate(() => Object.keys(window.engine.device.activeReplica.readDeviceRows?.('roadmap', 'applying') ?? {}).length) };

  await band.getByRole('button', { name: 'Undo', exact: true }).click();
  await card(page).locator('.st-coach-proposal-outcome', { hasText: 'Undone' }).waitFor();
  await band.filter({ hasText: 'Undone' }).waitFor();
  await page.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).waitFor({ state: 'detached' });
  assert.deepEqual({ applied, undone: { band: await band.innerText(), card: await cardSays(page), columns: await boardColumns(page) }, events: await told(page, 'roadmap_proposal'), failures: page.failures }, {
    applied: { band: 'Applied · 3 changes\nUndo', bar: 0, row: 0,
      card: { head: ['Learn to sail', '3 suggested changes'], lines: ['Add Sail with an instructor', 'Sail solo follows the new step', 'Rewrite Rig the boat’s description'],
        more: null, buttons: [], outcome: 'Applied', thumbnail: 1 },
      columns: WITH_THE_NEW_STEP },
    undone: { band: 'Undone', columns: RESTING,
      card: { head: ['Learn to sail', '3 suggested changes'], lines: ['Add Sail with an instructor', 'Sail solo follows the new step', 'Rewrite Rig the boat’s description'],
        more: null, buttons: [], outcome: 'Undone', thumbnail: 1 } },
    events: ['roadmap_proposal_review_opened', 'roadmap_proposal_decided {"decision":"applied","door":"review"}', 'roadmap_proposal_undone {"outcome":"undone"}'],
    failures: [],
  });
});

test('Reject on the card marks it rejected and writes nothing to the roadmap; a newer proposal makes an older pending card read replaced', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  await proposed(page, { treeId: TREE, changes: [{ op: 'rename', nodeId: 'wind', label: 'Read the wind twice' }] }, { answer: 'Or only this.' });
  const replaced = [await cardSays(page, 0), await cardSays(page, 1)].map((said) => [said.buttons, said.outcome]);
  await card(page).nth(1).getByRole('button', { name: 'Reject', exact: true }).click();
  await card(page).nth(1).locator('.st-coach-proposal-outcome', { hasText: 'Rejected' }).waitFor();
  assert.deepEqual({ replaced, rejected: [(await cardSays(page, 1)).buttons, (await cardSays(page, 1)).outcome], columns: await boardColumns(page), events: await told(page, 'roadmap_proposal'), failures: page.failures }, {
    replaced: [[[], 'A newer suggestion replaced this one. Nothing was applied.'], [['Reject', 'Review'], null]],
    rejected: [[], 'Rejected'], columns: RESTING,
    events: ['roadmap_proposal_decided {"decision":"rejected","door":"card"}'], failures: [],
  });
});

test('a proposal whose changes no longer fold is out of date as its review opens: the card and the bar say why, nothing is drawn on the room and nothing can be applied', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  // The step the proposal links from is deleted on this device after the suggestion, with no connection to confirm it.
  await page.evaluate((tree) => {
    window.connect(false);
    return window.engine.commit('tree/' + tree, [{ op: 'delete', t: 'node', id: 'triangle' }]);
  }, TREE);
  await page.locator('.st-board-card[data-step-id="triangle"]').waitFor({ state: 'detached' });
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await card(page).locator('.st-coach-proposal-outcome').waitFor();
  assert.deepEqual({
    card: [(await cardSays(page)).buttons, (await cardSays(page)).outcome],
    bar: await bar(page).evaluate((element) => [element.querySelector('p').textContent, [...element.querySelectorAll('button')].map((button) => button.getAttribute('aria-label') ?? button.textContent)]),
    marks: await page.locator('.st-board-card.is-proposed').count(), drawn: await page.evaluate(() => window.previews ?? []),
    events: await told(page, 'roadmap_proposal'), failures: page.failures,
  }, {
    card: [[], 'The roadmap changed since. Nothing was applied.'],
    bar: ['Sail a triangle was deleted after this suggestion. Ask Coach for a new one.', ['Exit preview']],
    marks: 0, drawn: [],
    events: ['roadmap_proposal_review_opened', 'roadmap_proposal_decided {"decision":"stale","door":"review"}'], failures: [],
  });
});

test('below the docking width Review opens the review sheet, the Graph and the Changes a tab apart, and its Apply lands with the band over Coach', async (t) => {
  const page = await room.ownersRoom(t, TABLET);
  await proposed(page);
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await sheet(page).waitFor();
  const opened = await sheet(page).evaluate((dialog) => ({
    head: [dialog.querySelector('h2').textContent, dialog.querySelector('.st-coach-review-count').textContent],
    tabs: [...dialog.querySelectorAll('[role="tab"]')].map((tab) => tab.textContent), graph: dialog.querySelectorAll('.st-coach-diff-name').length,
    foot: [...dialog.querySelectorAll('.st-coach-review-foot button')].map((button) => button.textContent),
  }));
  await sheet(page).getByRole('tab', { name: 'Changes' }).click();
  const changes = await sheet(page).locator('.st-coach-change-title').allInnerTexts();
  await sheet(page).getByRole('button', { name: 'Apply', exact: true }).click();
  await sheet(page).waitFor({ state: 'detached' });
  await page.locator('.st-board-toast', { hasText: 'Applied · 3 changes' }).waitFor();
  assert.deepEqual({ opened, changes, bar: await bar(page).count(), marks: await page.locator('.st-board-card.is-proposed').count(), card: (await cardSays(page)).outcome,
    events: await told(page, 'roadmap_proposal'), failures: page.failures }, {
    opened: { head: ['Learn to sail', '3 suggested changes'], tabs: ['Graph', 'Changes'], graph: 9, foot: ['Reject', 'Apply'] },
    changes: ['Sail with an instructor', 'Sail solo', 'Rig the boat'], bar: 0, marks: 0, card: 'Applied',
    events: ['roadmap_proposal_review_opened', 'roadmap_proposal_decided {"decision":"applied","door":"review"}'], failures: [],
  });
});

test('on a phone the card stands full width on the Coach page, its head opens the review sheet, and Reject there marks it rejected', async (t) => {
  const page = await room.ownersRoom(t, PHONE, { address: `#/app/${TREE}/coach` });
  await page.locator('.st-coach--page').waitFor();
  await proposed(page);
  const width = await card(page).evaluate((element) => [element.getBoundingClientRect().width, element.closest('.st-coach-log').getBoundingClientRect().width]);
  await card(page).locator('button.st-coach-proposal-head').click();
  await sheet(page).waitFor();
  await sheet(page).getByRole('button', { name: 'Reject', exact: true }).click();
  await sheet(page).waitFor({ state: 'detached' });
  await card(page).locator('.st-coach-proposal-outcome', { hasText: 'Rejected' }).waitFor();
  assert.deepEqual({ full: width[0] === width[1], card: [(await cardSays(page)).buttons, (await cardSays(page)).outcome], events: await told(page, 'roadmap_proposal'), failures: page.failures }, {
    full: true, card: [[], 'Rejected'],
    events: ['roadmap_proposal_review_opened', 'roadmap_proposal_decided {"decision":"rejected","door":"review"}'], failures: [],
  });
});

test('two tabs pressing Apply write once: one applies, the other finds it decided, and the roadmap holds the new step once', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  // The other tab reaches the conversation through History, which tags it with its roadmap and its pending changes.
  const second = await room.open(page.context(), { account: 'u_owner' });
  await second.locator('[data-room-action="coach"]').click();
  await second.getByRole('button', { name: 'History', exact: true }).click();
  const tagged = await second.locator('.st-coach-row-detail').innerText();
  await second.locator('.st-coach-row-open').click();
  await card(second).waitFor();
  for (const tab of [page, second]) {
    await tab.getByRole('button', { name: 'Review', exact: true }).click();
    await bar(tab).waitFor();
  }
  // The first tab's Apply is held on its way to the store until the second tab's has landed, so both are pressed over a
  // pending proposal whatever the two pages' pace.
  await page.evaluate(() => {
    const coach = window.pageCoach();
    const records = coach.records.bind(coach);
    coach.records = () => {
      const held = records();
      return Object.assign(Object.create(held), { act: async (action) => {
        if (action.constructor.name === 'ApplyProposal') await new Promise((reach) => { window.applyReaches = reach; });
        return held.act(action);
      } });
    };
  });
  await bar(page).getByRole('button', { name: 'Apply', exact: true }).click();
  await page.waitForFunction(() => typeof window.applyReaches === 'function');
  await bar(second).getByRole('button', { name: 'Apply', exact: true }).click();
  await card(second).locator('.st-coach-proposal-outcome', { hasText: 'Applied' }).waitFor();
  await page.evaluate(() => window.applyReaches());
  for (const tab of [page, second]) {
    await bar(tab).waitFor({ state: 'detached' });
    await card(tab).locator('.st-coach-proposal-outcome', { hasText: 'Applied' }).waitFor();
    await tab.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).waitFor();
  }
  const decided = [...await told(page, 'roadmap_proposal'), ...await told(second, 'roadmap_proposal')].filter((event) => event.startsWith('roadmap_proposal_decided')).sort();
  assert.deepEqual({ tagged, decided, steps: await page.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).count(), failures: [...page.failures, ...second.failures] }, {
    tagged: 'Learn to sail · 3 changes',
    decided: ['roadmap_proposal_decided {"decision":"applied","door":"review"}', 'roadmap_proposal_decided {"door":"review","code":"already-decided"}'], steps: 1, failures: [],
  });
});

test('an Apply the store fails reports roadmap-coach-apply once, writes nothing and leaves the review open', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await page.locator('.st-board-card.is-proposed-added').waitFor();
  await page.evaluate(() => {
    const coach = window.pageCoach();
    const records = coach.records.bind(coach);
    coach.records = () => Object.assign(Object.create(records()), { act: async () => { throw new Error('the store is closed'); } });
  });
  await bar(page).getByRole('button', { name: 'Apply', exact: true }).click();
  await page.waitForFunction(() => window.issues.length > 0);
  assert.deepEqual({ issues: await page.evaluate(() => window.issues), bar: await bar(page).count(), card: (await cardSays(page)).outcome, columns: (await boardColumns(page))[0],
    decided: (await told(page, 'roadmap_proposal')).filter((event) => event.startsWith('roadmap_proposal_decided')) }, {
    issues: ['roadmap-coach-apply'], bar: 1, card: null, columns: WITH_THE_NEW_STEP[0], decided: [],
  });
});

test('a card about another roadmap brings that roadmap up first, Coach open on its conversation, then opens its review there', async (t) => {
  const page = await room.ownersRoom(t);
  const other = 't_5a11000000000002';
  // A second roadmap of the owner's, and a conversation about it made in its own room.
  await page.evaluate(async (id) => {
    await window.engine.commit('self/roadmap', [{ op: 'create', t: 'tree', id }]);
    await window.engine.commit('tree/' + id, [{ op: 'write', t: 'meta', id: 'meta', f: { title: 'Learn to row' } },
      { op: 'create', t: 'node', id: 'oar', f: { label: 'Hold an oar', color: 'sky', ord: 'a0' } }], { atomic: true });
    for (let turn = 0; window.engine.device.activeReplica.outbox.some((entry) => entry.state !== 'acked'); turn++) {
      if (turn === 400) throw new Error('the second roadmap never reached the server');
      await new Promise((settle) => setTimeout(settle, 50));
    }
  }, other);
  const rowing = await room.open(page.context(), { account: 'u_owner', address: `#/app/${other}` });
  await proposed(rowing, { treeId: other, changes: [{ op: 'rename', nodeId: 'oar', label: 'Hold both oars' }] }, { answer: 'One oar is half a boat.' });
  await rowing.close();

  // From the room of Learn to sail the conversation is reached through History; its card names the other roadmap.
  const sailing = await room.open(page.context(), { account: 'u_owner' });
  await sailing.locator('[data-room-action="coach"]').click();
  await sailing.getByRole('button', { name: 'History', exact: true }).click();
  await sailing.locator('.st-coach-row-open', { hasText: 'Learn to row' }).click();
  await card(sailing).waitFor();
  const elsewhere = await cardSays(sailing);

  await sailing.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(sailing).waitFor();
  await sailing.locator('.st-board-card.is-proposed-changed').waitFor();
  assert.deepEqual({
    elsewhere,
    there: {
      hash: await sailing.evaluate(() => location.hash), roadmap: (await sailing.locator('.st-roadmap-context').innerText()).split('\n')[0],
      scope: await sailing.locator('.st-coach-scope').innerText(), bar: await bar(sailing).locator('p').innerText(),
      card: await cardSays(sailing), marked: await sailing.locator('.st-board-card.is-proposed-changed .st-board-card-title').innerText(),
    },
    events: await told(sailing, 'roadmap_proposal'), failures: sailing.failures,
  }, {
    elsewhere: { head: ['Learn to row', '1 suggested change'], lines: ['Rename Hold an oar to Hold both oars'], more: null, buttons: ['Reject', 'Review'], outcome: null, thumbnail: 0 },
    there: { hash: `#/app/${other}`, roadmap: 'Learn to row', scope: 'Learn to row', bar: 'Previewing 1 change',
      card: { head: ['Learn to row', '1 suggested change'], lines: ['Rename Hold an oar to Hold both oars'], more: null, buttons: ['Reject', 'Reviewing'], outcome: null, thumbnail: 1 },
      marked: 'Hold both oars' },
    events: ['roadmap_proposal_review_opened'], failures: [],
  });
});

test('while a turn runs, the field\'s step line names what Coach is doing by the ability in flight, in fixed words', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  await play(page, { calls: [{ name: 'find_nodes', input: { treeId: TREE, query: 'sail' } }] }, { calls: [{ name: 'propose_roadmap_change', input: THREE }], pause: true }, { text: 'Here is a plan.' });
  await ask(page, 'Is my plan realistic?');
  // The second round waits to be answered: the first round's call is the one the turn last began.
  await page.waitForFunction(() => window.pageCoach().getSnapshot().calling === 'find_nodes' && typeof window.aiResume === 'function');
  const searching = await page.locator('.st-coach-input').getAttribute('placeholder');
  await page.evaluate(() => window.aiResume());
  await page.waitForFunction(() => window.pageCoach().getSnapshot().calling === 'propose_roadmap_change' || window.pageCoach().getSnapshot().turn === null);
  await settled(page);
  assert.deepEqual({ searching, after: await page.locator('.st-coach-input').getAttribute('placeholder'), calling: await page.evaluate(() => window.pageCoach().getSnapshot().calling), failures: page.failures },
    { searching: 'Searching your roadmap…', after: 'Ask about your roadmap', calling: null, failures: [] });
});

// The device's rows naming an Apply that landed and is not settled yet.
const applyingRows = (page) => page.evaluate(() => Object.keys(window.engine.readDeviceRows('roadmap')).filter((key) => key.startsWith('applying:')).length);
const sent = (page) => page.waitForFunction(() => !window.engine.device.activeReplica.outbox.some((entry) => entry.state !== 'acked'), null, { timeout: 20000 });
const proposalsOnServer = () => room.serverRows('').filter((row) => row.t === 'coachProposal').map((row) => `${row.f?.state?.[0]}${row.f?.undone?.[0] ? ' undone' : ''}`);
// The Apply's own settle held until `window.settleApply()`, as a tab that closes before it settles leaves it.
const holdTheSettle = (page) => page.evaluate(() => {
  const coach = window.pageCoach();
  const records = coach.records.bind(coach);
  let held = false;
  coach.records = () => {
    const seat = records();
    return Object.assign(Object.create(seat), { act: async (action) => {
      if (action.constructor.name === 'SettleApplying' && !held) {
        held = true;
        await new Promise((settle) => { window.settleApply = settle; });
      }
      return seat.act(action);
    } });
  };
});

test('an Undo pressed before the Apply\'s settle has landed reads Undone on this device and on the server, and the settle that lands after it changes nothing', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).waitFor();
  await holdTheSettle(page);
  await bar(page).getByRole('button', { name: 'Apply', exact: true }).click();
  const band = page.locator('.st-board-toast');
  await band.filter({ hasText: 'Applied · 3 changes' }).waitFor();
  await page.waitForFunction(() => typeof window.settleApply === 'function');
  const unsettled = { card: (await cardSays(page)).outcome, rows: await applyingRows(page) };
  await band.getByRole('button', { name: 'Undo', exact: true }).click();
  await card(page).locator('.st-coach-proposal-outcome', { hasText: 'Undone' }).waitFor();
  await page.evaluate(() => window.settleApply());
  await page.waitForFunction(() => window.events.some(({ name }) => name === 'roadmap_proposal_undone'));
  await sent(page);
  assert.deepEqual({ unsettled, undone: { card: (await cardSays(page)).outcome, band: await band.innerText(), rows: await applyingRows(page), columns: await boardColumns(page) },
    server: proposalsOnServer(), events: await told(page, 'roadmap_proposal'), issues: await page.evaluate(() => window.issues), failures: page.failures }, {
    unsettled: { card: 'Applied', rows: 1 },
    undone: { card: 'Undone', band: 'Undone', rows: 0, columns: RESTING },
    server: ['applied undone'],
    events: ['roadmap_proposal_review_opened', 'roadmap_proposal_decided {"decision":"applied","door":"review"}', 'roadmap_proposal_undone {"outcome":"undone"}'],
    issues: [], failures: [],
  });
});

test('a row an Apply left applying, its tab gone before the settle, is settled as the room mounts on the seat, with Coach still closed', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).waitFor();
  await holdTheSettle(page);
  await bar(page).getByRole('button', { name: 'Apply', exact: true }).click();
  await page.locator('.st-board-toast', { hasText: 'Applied · 3 changes' }).waitFor();
  await page.waitForFunction(() => typeof window.settleApply === 'function');
  await sent(page);
  const left = { rows: await applyingRows(page), server: proposalsOnServer() };
  await page.reload();
  await page.locator('.st-roadmap-progress').waitFor({ timeout: 60000 });
  await page.waitForFunction(() => !Object.keys(window.engine.readDeviceRows('roadmap')).some((key) => key.startsWith('applying:')));
  await sent(page);
  assert.deepEqual({ left, mounted: { rows: await applyingRows(page), server: proposalsOnServer(), coach: await page.getByRole('complementary', { name: 'Coach', exact: true }).count(),
    columns: await boardColumns(page) }, issues: await page.evaluate(() => window.issues), failures: page.failures }, {
    left: { rows: 1, server: ['pending'] },
    mounted: { rows: 0, server: ['applied'], coach: 0, columns: WITH_THE_NEW_STEP },
    issues: [], failures: [],
  });
});

test('an Undo whose take-back throws says Couldn\'t undo in the band and reports roadmap-coach-apply-undo; the roadmap and the card stay applied', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).getByRole('button', { name: 'Apply', exact: true }).click();
  const band = page.locator('.st-board-toast');
  await band.filter({ hasText: 'Applied · 3 changes' }).waitFor();
  await page.evaluate(() => {
    const coach = window.pageCoach();
    const records = coach.records.bind(coach);
    coach.records = () => Object.assign(Object.create(records()), { undo: async () => { throw new Error('the store is closed'); } });
  });
  await band.getByRole('button', { name: 'Undo', exact: true }).click();
  await band.filter({ hasText: 'Couldn’t undo' }).waitFor();
  assert.deepEqual({ band: await band.innerText(), card: (await cardSays(page)).outcome, columns: await boardColumns(page), issues: await page.evaluate(() => window.issues),
    events: await told(page, 'roadmap_proposal'), failures: page.failures }, {
    band: 'Couldn’t undo', card: 'Applied', columns: WITH_THE_NEW_STEP, issues: ['roadmap-coach-apply-undo'],
    events: ['roadmap_proposal_review_opened', 'roadmap_proposal_decided {"decision":"applied","door":"review"}'], failures: [],
  });
});

test('an Undo that took the roadmap back marks the record again where its mark failed once, and reports roadmap-coach-apply-undo where it failed twice, telling no Undone', async (t) => {
  const page = await room.ownersRoom(t);
  const band = page.locator('.st-board-toast');
  // Each mark of an Undone throws while `window.marksFail` counts down.
  await page.evaluate(() => {
    const coach = window.pageCoach();
    const records = coach.records.bind(coach);
    window.marksTried = 0;
    coach.records = () => {
      const seat = records();
      return Object.assign(Object.create(seat), { act: async (action) => {
        if (action.constructor.name === 'ProposalUndone') {
          window.marksTried += 1;
          if (window.marksFail > 0) {
            window.marksFail -= 1;
            throw new Error('the store is closed');
          }
        }
        return seat.act(action);
      } });
    };
  });
  const appliedThenUndone = async (fails) => {
    await proposed(page);
    await page.getByRole('button', { name: 'Review', exact: true }).click();
    await bar(page).getByRole('button', { name: 'Apply', exact: true }).click();
    await band.filter({ hasText: 'Applied · 3 changes' }).waitFor();
    await page.evaluate((count) => { window.marksFail = count; window.marksTried = 0; }, fails);
    await band.getByRole('button', { name: 'Undo', exact: true }).click();
    await band.filter({ hasText: 'Undone' }).waitFor();
    await page.waitForFunction(() => window.marksTried === 2);
    await page.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).waitFor({ state: 'detached' });
    return { card: (await cardSays(page, -1)).outcome, tried: await page.evaluate(() => window.marksTried), issues: await page.evaluate(() => [...window.issues]) };
  };
  const once = await appliedThenUndone(1);
  const twice = await appliedThenUndone(2);
  assert.deepEqual({ once, twice, undone: (await told(page, 'roadmap_proposal')).filter((event) => event.startsWith('roadmap_proposal_undone')), failures: page.failures }, {
    once: { card: 'Undone', tried: 2, issues: [] },
    twice: { card: 'Applied', tried: 2, issues: ['roadmap-coach-apply-undo'] },
    undone: ['roadmap_proposal_undone {"outcome":"undone"}'], failures: [],
  });
});

test('the band\'s Undo pressed twice in one moment undoes once and tells one Undone', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).getByRole('button', { name: 'Apply', exact: true }).click();
  const band = page.locator('.st-board-toast');
  await band.filter({ hasText: 'Applied · 3 changes' }).waitFor();
  await page.evaluate(() => {
    const undo = [...document.querySelectorAll('.st-board-toast button')].find((button) => button.textContent === 'Undo');
    undo.click();
    undo.click();
  });
  await card(page).locator('.st-coach-proposal-outcome', { hasText: 'Undone' }).waitFor();
  await page.locator('.st-board-card-title', { hasText: 'Sail with an instructor' }).waitFor({ state: 'detached' });
  await page.waitForFunction(() => window.events.some(({ name }) => name === 'roadmap_proposal_undone'));
  await sent(page);
  assert.deepEqual({ card: (await cardSays(page)).outcome, columns: await boardColumns(page), events: await told(page, 'roadmap_proposal'), issues: await page.evaluate(() => window.issues), failures: page.failures }, {
    card: 'Undone', columns: RESTING,
    events: ['roadmap_proposal_review_opened', 'roadmap_proposal_decided {"decision":"applied","door":"review"}', 'roadmap_proposal_undone {"outcome":"undone"}'],
    issues: [], failures: [],
  });
});

test('a proposal whose picture cannot be built shows its recorded changes with nothing drawn, as one that no longer folds, and reports roadmap-coach-apply once; Coach and the room stand', async (t) => {
  const page = await room.ownersRoom(t);
  await page.evaluate(() => { window.previewThrows = true; });
  await proposed(page);
  const said = await cardSays(page);
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).waitFor();
  assert.deepEqual({ said, bar: await bar(page).evaluate((element) => [element.querySelector('p').textContent, [...element.querySelectorAll('button')].map((button) => button.getAttribute('aria-label') ?? button.textContent)]),
    marks: await page.locator('.st-board-card.is-proposed').count(), coach: await page.getByRole('complementary', { name: 'Coach', exact: true }).count(), columns: await boardColumns(page),
    issues: await page.evaluate(() => window.issues), failures: page.failures }, {
    said: { head: ['Learn to sail', '3 suggested changes'], lines: ['Add Sail with an instructor', 'Sail solo follows the new step', 'Rewrite Rig the boat’s description'],
      more: null, buttons: ['Reject', 'Review'], outcome: null, thumbnail: 0 },
    bar: ['The roadmap changed since. Nothing was applied.', ['Exit preview']],
    marks: 0, coach: 1, columns: RESTING, issues: ['roadmap-coach-apply'], failures: [],
  });
});

test('a proposal rejected on another device while Preview stands ends the drawing once the rejection arrives: the card and the bar say Rejected, and the room is as it was', async (t) => {
  const page = await room.ownersRoom(t);
  await proposed(page);
  await sent(page);
  const context = await room.browser.newContext(DESK);
  t.after(() => context.close());
  const second = await room.open(context, { account: 'u_owner' });
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  await bar(page).waitFor();
  await page.locator('.st-board-card.is-proposed-added').waitFor();
  await second.locator('[data-room-action="coach"]').click();
  await second.getByRole('button', { name: 'History', exact: true }).click();
  await second.locator('.st-coach-row-open').first().click();
  await card(second).getByRole('button', { name: 'Reject', exact: true }).click();
  await sent(second);
  // The host's engine has no live socket: the page pulls until the rejection has reached it.
  await page.waitForFunction(() => {
    window.engine.kickPull();
    return document.querySelector('.st-coach-proposal-outcome')?.textContent === 'Rejected';
  }, null, { polling: 500 });
  await page.locator('.st-board-card.is-proposed').first().waitFor({ state: 'detached' });
  assert.deepEqual({
    bar: await bar(page).evaluate((element) => [element.querySelector('p').textContent, [...element.querySelectorAll('button')].map((button) => button.getAttribute('aria-label') ?? button.textContent)]),
    card: [(await cardSays(page)).buttons, (await cardSays(page)).outcome], drawn: await page.evaluate(() => window.previews.at(-1)), columns: await boardColumns(page),
    events: await told(page, 'roadmap_proposal'), failures: page.failures,
  }, {
    bar: ['Rejected', ['Exit preview']], card: [[], 'Rejected'], drawn: 'cleared', columns: RESTING,
    events: ['roadmap_proposal_review_opened'], failures: [],
  });
});
