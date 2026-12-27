import test from 'node:test';
import assert from 'node:assert/strict';

import { browserWith, renderHook, settle } from '../../gym/harness.mjs';
import { navigationBrowser } from '../../../shell/navigationBrowser.mjs';
import { useEchoes } from '../../../../src/products/journal/echoes/useEchoes.js';
import { proseRuns } from '../../../../src/products/journal/links.js';

// A server that answers `pages`, and the device's bodies, which hold every passage served until `editBody` says otherwise.
function reading(t, { wide = false, pages = [] } = {}) {
  browserWith();
  const { localStorage } = window;
  const { browser } = navigationBrowser(t, { href: '/app/journal#/journal', install: false });
  globalThis.window = Object.assign(browser, { localStorage, setTimeout: () => 0 });
  globalThis.window.matchMedia = (media) => ({
    media,
    matches: media.includes('min-width') && wide,
    addEventListener() {},
    removeEventListener() {},
  });
  globalThis.PopStateEvent = class PopStateEvent { constructor(type) { this.type = type; } };

  const edits = new Map();
  const answer = { pages, isFloored: false, isHeld: false, refuses: false };
  const asked = { echoes: 0, posts: [] };
  const held = [];
  globalThis.fetch = async (url, { method = 'GET' } = {}) => {
    if (method === 'POST') {
      asked.posts.push(new URL(url, 'https://windmill.test').pathname);
      return { ok: !answer.refuses, status: answer.refuses ? 500 : 204, json: async () => ({}), text: async () => '' };
    }
    asked.echoes += 1;
    const body = answer.isFloored
      ? { floorWaived: false, pagesWritten: 3, pages: [] }
      : { floorWaived: true, pagesWritten: 30, pages: answer.pages };
    const reply = { ok: true, status: 200, json: async () => body };
    return answer.isHeld ? new Promise((resolve) => held.push(() => resolve(reply))) : reply;
  };

  return {
    answer,
    asked,
    bodyOf: (day) => edits.get(day)
      ?? answer.pages.flatMap(({ matches }) => matches).filter((match) => match.day === day).map(({ text }) => text).join(' '),
    editBody: (day, body) => edits.set(day, body),
    release: () => held.splice(0).forEach((resolve) => resolve()),
  };
}

const readerOn = (t, server, onFly) => renderHook(t, () => useEchoes({
  today: '2026-09-01', account: 'reader', bodyOf: server.bodyOf, onFly,
}));

const passages = (run, day) => run.log.pageOf(day)?.matches.map(({ text }) => text) ?? [];

test('the space beside the column is reserved on width alone, so no echo moves the page under a writer', async (t) => {
  const wide = readerOn(t, reading(t, { wide: true }));
  assert.equal(wide.log.marginOpen, true);
  await settle(8);
  assert.equal(wide.log.marginOpen, true);

  const echoed = [{ day: '2026-08-11', matches: [{ day: '2026-05-02', text: 'Older words.' }] }];
  const narrow = readerOn(t, reading(t, { pages: echoed }));
  await settle(8);
  assert.equal(narrow.log.marginOpen, false);
});

test('an echo leaves with the words it quotes and stays through an equivalent spelling', async (t) => {
  const quote = 'I remembered the cafe\u0301 by the river.';
  const server = reading(t, { pages: [{ day: '2026-08-11', matches: [{ day: '2026-05-02', text: quote }] }] });
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
  const run = readerOn(t, server);
  await settle(16);

  server.editBody('2026-05-02', `Before. ${quote}`.normalize('NFC'));
  t.mock.timers.tick(15000);
  await settle(16);
  assert.deepEqual(passages(run, '2026-08-11'), [quote]);

  server.editBody('2026-05-02', 'Before. I forgot the café.');
  t.mock.timers.tick(15000);
  await settle(16);
  assert.equal(run.log.pageOf('2026-08-11'), null);
  assert.equal(run.log.announce, null);
});

test('a walk lands on the passage as the page spells it now, and goes nowhere once its words are gone', async (t) => {
  const quote = 'I remembered the cafe\u0301 by the river.';
  const match = { day: '2026-05-02', text: quote };
  const server = reading(t, { pages: [{ day: '2026-08-11', matches: [match] }] });
  const flights = [];
  const run = readerOn(t, server, (target) => flights.push(target));
  await settle(16);

  const body = `e\u0301 before. ${quote} after.`.normalize('NFC');
  server.editBody(match.day, body);
  run.redraw();
  run.log.reread();
  await settle(16);
  run.log.walkTo('2026-08-11', match);
  const lit = proseRuns(body, { highlight: flights[0] }).filter((each) => each.marked).map((each) => each.text).join('');
  assert.deepEqual(flights, [{ day: match.day, lo: 10, hi: 45 }]);
  assert.equal(lit, quote.normalize('NFC'));
  assert.deepEqual(run.log.hops, ['2026-09-01', match.day]);
  assert.equal(run.log.openDay, match.day);

  run.log.backToTonight();
  assert.deepEqual(run.log.hops, []);
  assert.equal(run.log.openDay, null);

  flights.length = 0;
  server.editBody(match.day, 'The quoted words are gone.');
  run.log.walkTo('2026-08-11', match);
  assert.deepEqual(flights, []);
  assert.deepEqual(run.log.hops, []);
});

test('what was there when the room opened is no news, and what lands later is told once', async (t) => {
  const older = { day: '2026-05-02', text: 'Older words.' };
  const landed = { day: '2026-01-19', text: 'Oldest words.' };
  const server = reading(t, { pages: [{ day: '2026-08-11', matches: [older] }] });
  const run = readerOn(t, server);
  await settle(16);
  assert.equal(run.log.hasArrived('2026-08-11', older), false);
  assert.equal(run.log.announce, null);

  server.answer.pages = [{ day: '2026-08-11', matches: [older, landed] }];
  run.log.reread();
  await settle(16);
  const told = run.log.announce;
  assert.deepEqual(told, { day: '2026-08-11', count: 2 });
  assert.equal(run.log.hasArrived('2026-08-11', older), false);
  assert.equal(run.log.hasArrived('2026-08-11', landed), true);
  assert.equal(run.log.landingsOn('2026-08-11'), 1);

  run.log.reread();
  await settle(16);
  assert.equal(run.log.announce, told);
  assert.equal(run.log.landingsOn('2026-08-11'), 1);
});

test('a reply under the page floor draws nothing and does not make the next one news', async (t) => {
  const older = { day: '2026-05-02', text: 'Older words.' };
  const server = reading(t, { pages: [{ day: '2026-08-11', matches: [older] }] });
  server.answer.isFloored = true;
  const run = readerOn(t, server);
  await settle(16);
  assert.equal(run.log.pageOf('2026-08-11'), null);

  server.answer.isFloored = false;
  run.log.reread();
  await settle(16);
  assert.deepEqual(passages(run, '2026-08-11'), ['Older words.']);
  assert.equal(run.log.announce, null);
});

test('"Not useful" takes one passage off its page through every later read, and a refusal puts it back', async (t) => {
  const older = { day: '2026-05-02', text: 'Older words.' };
  const oldest = { day: '2026-01-19', text: 'Oldest words.' };
  const server = reading(t, { pages: [{ day: '2026-08-11', matches: [older, oldest] }] });
  const run = readerOn(t, server);
  await settle(16);

  run.log.retireMatch('2026-08-11', older);
  run.log.reread();
  await settle(16);
  assert.deepEqual(passages(run, '2026-08-11'), ['Oldest words.']);
  assert.deepEqual(server.asked.posts, ['/journal/v1/echoes/2026-08-11/2026-05-02/dismiss']);

  server.answer.refuses = true;
  run.log.retireMatch('2026-08-11', oldest);
  assert.equal(run.log.pageOf('2026-08-11'), null);
  await settle(16);
  assert.deepEqual(passages(run, '2026-08-11'), ['Oldest words.']);
  assert.equal(run.log.announce, null);
});

test('a signed-out seat asks for no echoes, opening or on the beat, until an account signs in', async (t) => {
  const server = reading(t);
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
  let account = null;
  const run = renderHook(t, () => useEchoes({ today: '2026-09-01', account, bodyOf: server.bodyOf }));
  const asked = [];
  const beat = async () => { t.mock.timers.tick(15000); await settle(8); asked.push(server.asked.echoes); };

  await settle(8);
  await beat();

  account = 'reader';
  run.redraw();
  await settle(8);
  asked.push(server.asked.echoes);
  await beat();

  account = null;
  run.redraw();
  await settle(8);
  await beat();

  assert.deepEqual(asked, [0, 1, 2, 2]);
});

test('a read that outlives a sign-out is dropped: it draws and tells nothing on another account', async (t) => {
  let account = 'alice';
  const server = reading(t);
  const run = renderHook(t, () => useEchoes({ today: '2026-09-01', account, bodyOf: server.bodyOf }));
  await settle(12);

  server.answer.pages = [{ day: '2026-08-11', matches: [{ day: '2026-05-02', text: 'Words of Alice.' }] }];
  server.answer.isHeld = true;
  run.log.reread();
  await settle(4);

  account = 'bob';
  server.answer.isHeld = false;
  const aliceWords = server.answer.pages;
  server.answer.pages = [];
  run.redraw();
  await settle(12);

  server.editBody('2026-05-02', aliceWords[0].matches[0].text);
  server.release();
  await settle(16);
  assert.equal(run.log.pageOf('2026-08-11'), null);
  assert.equal(run.log.announce, null);
});
