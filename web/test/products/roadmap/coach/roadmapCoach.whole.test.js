// A question about a whole roadmap, played through the page's Coach with a model that reads as the prompt tells it to
// (`packages/api-contract/roadmap/coach/prompt.md`): `get_tree` for the opening, the pages after it with only the fields the
// question needs, and the last reply kept for words. What it reads within a turn's limits, by the roadmap's size, the
// alphabet its words are in and the fields it asks for, and what the person is left with where a turn runs out.

import assert from 'node:assert/strict';
import test from 'node:test';
import { called, coachOver, committed, messageOf, openRoom, settle } from './coachRig.js';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { CoachProposal } from '../../../../src/products/roadmap/domain/conversation.js';
import { CreateRoadmap } from '../../../../src/products/roadmap/domain/roadmaps.js';
import { RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { ended, playedAi } from '../../../platform/agent/playedAi.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { roadmapRegistry } from '../domain/vectors.js';

// A roadmap of `count` steps, each waiting on the one before it, whose descriptions are of about 180 characters.
async function flying(t, count, alphabet) {
  const words = {
    latin: (n) => ({ label: `Practise crosswind landing, drill ${n}`, description: 'Fly the pattern with a steady crosswind and hold the centreline. '
      + `Write down what the wind did and how the rudder felt, then compare it with drill ${n} before you move on to the next one.` }),
    cyrillic: (n) => ({ label: `Посадка с боковым ветром, занятие ${n}`, description: 'Лети по кругу при ровном боковом ветре и держи осевую линию. '
      + `Запиши, что делал ветер и как вёл себя руль, затем сравни всё это с занятием ${n}, прежде чем перейти к следующему уроку.` }),
  }[alphabet];
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  t.after(() => a.close());

  const steps = Array.from({ length: count }, (_, n) => ({ key: `k${n}`, ...words(n) }));
  const links = steps.slice(1).map((_, n) => [`k${n}`, `k${n + 1}`]);
  const planted = committed(await a.runner.runAct(new CreateRoadmap('Learn to fly', { steps, links })));
  return { a, tree: planted.tree, first: planted.steps.k0 };
}

// A question about the whole of `tree`, asked of a model that reads a page a reply. It ends in words at the last page, or at
// the last reply a turn has where it `minds` that; `suggest` is the change it proposes, once it has read what it reads. What
// the person is left with, the replies the turn took and the bytes of its largest request.
async function asked(t, { a, tree }, { fields = null, minds = true, suggest = null }) {
  const sent = [];
  let read = 0;
  let suggested = false;
  const reply = async ({ request, onText }) => {
    sent.push(Buffer.byteLength(JSON.stringify(request)));
    const last = request.messages.at(-1);
    const page = last.role === 'tool' && !suggested ? JSON.parse(last.results[0].content) : null;
    read += page?.steps.length ?? 0;

    const out = minds && sent.length === limits.modelCalls;
    if (last.role !== 'tool' || (page?.nextCursor && !out)) {
      return ended('tool_calls', [called('get_tree', { treeId: tree, ...(page && { cursor: page.nextCursor }), ...(page && fields && { fields }) })]);
    }
    if (suggest && !suggested) {
      suggested = true;
      return ended('tool_calls', [called('propose_roadmap_change', { treeId: tree, changes: [suggest] })]);
    }
    await onText(`I read ${read} steps.`);
    return ended('completed', [{ text: `I read ${read} steps.` }]);
  };
  const { coach, profile, told } = coachOver(a, playedAi(Array.from({ length: 40 }, () => reply)));
  const { limits } = profile.of({ seat: 'bound', about: tree, writes: true });
  coach.enterRoom(await openRoom(t, a, tree));

  const turn = await coach.send({ question: 'Is my plan sound?', about: { treeId: tree } });
  await settle(coach);
  return { answer: messageOf(a, turn.coach), replies: sent.length, largest: Math.max(...sent), told };
}

test('a whole roadmap of 150, 300 and 1,200 steps is read by label and state in one turn, and with its prerequisites but for the end of the largest in Cyrillic', async (t) => {
  const played = [];
  for (const alphabet of ['latin', 'cyrillic']) {
    for (const count of [150, 300, 1_200]) {
      const roadmap = await flying(t, count, alphabet);
      for (const fields of [['label', 'state'], ['label', 'state', 'prerequisites']]) {
        const { answer, replies, largest } = await asked(t, roadmap, { fields });
        played.push(`${alphabet} ${count} ${fields.join('+')}: ${replies} replies, ${answer.state}, ${answer.text}`);
        assert.ok(largest < 512 * 1_024, `the AI service takes a request of 8 MiB, and the largest here is ${largest} bytes`);
      }
    }
  }
  assert.deepEqual(played, [
    'latin 150 label+state: 3 replies, completed, I read 150 steps.',
    'latin 150 label+state+prerequisites: 4 replies, completed, I read 150 steps.',
    'latin 300 label+state: 4 replies, completed, I read 300 steps.',
    'latin 300 label+state+prerequisites: 5 replies, completed, I read 300 steps.',
    'latin 1200 label+state: 9 replies, completed, I read 1200 steps.',
    'latin 1200 label+state+prerequisites: 12 replies, completed, I read 1200 steps.',
    'cyrillic 150 label+state: 4 replies, completed, I read 150 steps.',
    'cyrillic 150 label+state+prerequisites: 4 replies, completed, I read 150 steps.',
    'cyrillic 300 label+state: 5 replies, completed, I read 300 steps.',
    'cyrillic 300 label+state+prerequisites: 5 replies, completed, I read 300 steps.',
    'cyrillic 1200 label+state: 11 replies, completed, I read 1200 steps.',
    'cyrillic 1200 label+state+prerequisites: 12 replies, completed, I read 1041 steps.',
  ]);
});

test('a suggestion about a whole roadmap of 250 steps is read for, made and told in one turn', async (t) => {
  const roadmap = await flying(t, 250, 'latin');
  const { answer, replies } = await asked(t, roadmap, { fields: ['label', 'state', 'prerequisites'], suggest: { op: 'rename', nodeId: roadmap.first, label: 'Meet the wind' } });
  assert.deepEqual({ replies, state: answer.state, text: answer.text, proposals: roadmap.a.drawn(CoachProposal).map((proposal) => proposal.messageId.equals(answer.id)) },
    { replies: 5, state: 'completed', text: 'I read 250 steps.', proposals: [true] });
});

test('a turn whose model reads on past its last reply ends failed, with what it read recorded, and the next question is taken', async (t) => {
  const roadmap = await flying(t, 1_200, 'latin');
  const { answer, replies, told } = await asked(t, roadmap, { minds: false });
  const turn = told.events.find(([name]) => name === 'roadmap_coach_turn')[1];
  assert.deepEqual({ replies, state: answer.state, text: answer.text, calls: answer.calls.length, code: turn.code },
    { replies: 12, state: 'failed', text: '', calls: 12, code: 'model-call-limit' });

  const next = await asked(t, roadmap, { fields: ['label', 'state'] });
  assert.deepEqual([next.answer.state, next.answer.text], ['completed', 'I read 1200 steps.']);
});
