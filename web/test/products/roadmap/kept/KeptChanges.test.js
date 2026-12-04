import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { roadmapRegistry, scopesOf } from '../domain/vectors.js';
import { KeptChange, KeptPart, RoadmapNames, keptChanges } from '../../../../src/products/roadmap/kept/KeptChanges.js';

// The notices the domain's own case lists (landing-actions.json, read `cannotLand`): one of each reason and one the
// person is never shown as refused.
const vector = JSON.parse(readFileSync(new URL('../../../../../packages/api-contract/roadmap/domain/landing-actions.json', import.meta.url), 'utf8'))
  .find((entry) => entry.input.read === 'cannotLand');

test('each notice the domain lists is a kept change in the list’s words, named by what the device read of its own roadmap, and any other is handed back by its code', () => {
  const stamp = '1000:0:r_aaaaaaaaaaaa';
  const notices = [...vector.input.input.notices,
    { id: 'notice:g7/0', scope: 'tree/t_0000000000000002', code: 'scope-dead', at: 1800000000000,
      content: { d: [{ t: 'node', id: 'a', f: { description: ['Spot the shifts.', stamp] } }] } },
    { id: 'notice:g8/0', scope: 'tree/t_0000000000000001', code: 'scope-dead', at: 1800000000000,
      content: { d: [{ t: 'node', id: 'n8', f: { label: ['Read the wind', stamp], description: ['Spot the shifts.', stamp] } }] } }];
  const names = RoadmapNames.read([
    ['t_0000000000000001', [{ t: 'node', id: 'a', f: { label: ['Basics', stamp] } }, { t: 'meta', id: 'meta', f: { title: ['Sailing', stamp] } }]],
    ['t_0000000000000002', [{ t: 'node', id: 'a', f: { label: [' Other basics ', stamp] } }, { t: 'node', id: 'b', f: { label: ['  ', stamp] } }]],
  ]);
  assert.deepEqual(keptChanges(notices, roadmapRegistry, names), {
    kept: [
      new KeptChange({ id: 'notice:g1/0', reason: 'roadmapDeleted', title: 'Cargo', text: 'Cargo' }),
      new KeptChange({ id: 'notice:g2/0', reason: 'capFilled', title: 'Macros', text: 'Macros' }),
      new KeptChange({ id: 'notice:g3/1', reason: 'accessEnded', title: 'Basics', text: '' }),
      new KeptChange({ id: 'notice:g4/0', reason: 'noteTooLong', title: 'Basics', text: 'Both halves' }),
      new KeptChange({ id: 'notice:g7/0', reason: 'roadmapDeleted', title: 'Other basics', text: 'Spot the shifts.' }),
      new KeptChange({ id: 'notice:g8/0', reason: 'roadmapDeleted', title: 'Read the wind', text: 'Spot the shifts.' }),
    ],
    unexpected: [{ id: 'notice:g5/0', code: 'invalid' }],
  });
  assert.deepEqual(keptChanges(notices, roadmapRegistry).kept.map(({ title, worded }) => [title, worded]),
    [['Cargo', true], ['Macros', true], ['', false], ['', true], ['', true], ['Read the wind', true]], 'with no names read, a change is named only by its own words');
});

test('a record the carry-over set aside is a kept change, named by its own words or by what it belonged to, apart from every notice', () => {
  const label = 'Reef '.repeat(50).trim();
  const old = 't_0000000000000001';
  const kept = keptChanges([], roadmapRegistry, RoadmapNames.NONE, [
    { old, id: 'k1', reason: 'pastBound', subject: { t: 'subtask', id: 's1' }, values: { step: 'a', label, done: false }, named: 'Basics' },
    { old, id: 'k2', reason: 'roadmapDeleted', subject: { t: 'stepNote', id: 'a' }, values: { text: 'A long note' }, named: 'Basics' },
    { old, id: 'k3', reason: 'roadmapDeleted', subject: { t: 'progress', id: 'a' }, values: { mark: { status: 'complete' } }, named: 'Basics' },
  ]).kept;
  assert.deepEqual(kept, [
    new KeptChange({ id: 'carry:k1', reason: 'pastBound', title: label, text: label, carriedFrom: old }),
    new KeptChange({ id: 'carry:k2', reason: 'roadmapDeleted', title: 'Basics', text: 'A long note', carriedFrom: old }),
    new KeptChange({ id: 'carry:k3', reason: 'roadmapDeleted', title: 'Basics', text: '', carriedFrom: old }),
  ]);
  assert.deepEqual(kept.map((change) => [change.ledgerId, change.worded]), [['k1', true], ['k2', true], ['k3', false]]);
});

test('a kept notice reads as the list\u2019s parts, each with the words Copy takes: a sub-roadmap\u2019s steps with their notes and subtasks, a chat\u2019s messages by who said them, and an edit by the name it took', () => {
  const vector = JSON.parse(readFileSync(new URL('../../../../../packages/api-contract/roadmap/domain/carry-actions.json', import.meta.url), 'utf8'))
    .find((entry) => entry.input.read === 'keptNotice' && entry.name.startsWith('a kept notice reads as its parts'));
  const parts = KeptPart.read(scopesOf(vector), vector.input.input.notice);
  assert.deepEqual(parts.map((part) => ({ id: part.id, kind: part.kind, title: part.title, about: part.about, count: part.count, chat: part.chat, act: part.row.act, words: part.words, text: part.text })), [
    { id: 'notice:g1/0|t_00000000000000ee', kind: 'subroadmap', title: 'Sail solo', about: 'Learn to sail', count: 2, chat: true, act: 'addBack',
      words: [{ name: 'Tie a bowline', text: '' }, { name: 'Tie a cleat hitch', text: 'Practise on the dock.\n☐ Find a cleat' }],
      text: 'Tie a bowline\n\nTie a cleat hitch\nPractise on the dock.\n☐ Find a cleat' },
    { id: 'notice:g1/0|thread0000000001', kind: 'coachChat', title: 'Elsewhere', about: '', count: 2, chat: false, act: undefined,
      words: [{ name: 'You', text: 'Where now?' }, { name: 'Coach', text: 'Here.' }], text: 'You\nWhere now?\n\nCoach\nHere.' },
    { id: 'notice:g1/0|edits', kind: 'edits', title: 'Learn to sail', about: '', count: 1, chat: false, act: undefined,
      words: [{ name: 'Leave the dock at dawn', text: 'Renamed from Leave the dock.' }], text: 'Leave the dock at dawn\nRenamed from Leave the dock.' },
  ]);
});

test('a kept chat with no title of its own is titled by its first question, cut to forty characters', () => {
  const vector = JSON.parse(readFileSync(new URL('../../../../../packages/api-contract/roadmap/domain/carry-actions.json', import.meta.url), 'utf8'))
    .find((entry) => entry.input.read === 'keptNotice' && entry.name.startsWith('a kept notice reads as its parts'));
  const notice = JSON.parse(JSON.stringify(vector.input.input.notice)
    .replace('"title":["Elsewhere","7001:0:r_bbbbbbbbbbbb"]', '"title":["","7001:0:r_bbbbbbbbbbbb"]')
    .replace('"Where now?"', '"Where does a long passage plan start when the tide turns early?"'));
  const chat = KeptPart.read(scopesOf(vector), notice).find((part) => part.kind === 'coachChat');
  assert.equal(chat.title, 'Where does a long passage plan start whe…');
});
