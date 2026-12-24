// `node variants.mjs`: rails vectors each changed in the one way a case needs, as the reference admits them.

import { readFileSync } from 'node:fs';

const reference = new URL('../../../../../../packages/api-contract/sync/reference/', import.meta.url);
const corpus = new URL('../../../../../../packages/api-contract/roadmap/sync/corpus/admit.json', import.meta.url);

const { CONSTANTS } = await import(new URL('core/constants.js', reference));
const { admit } = await import(new URL('server/admit.js', reference));
const { ServerState } = await import(new URL('server/state.js', reference));
const { roadmapRegistry, roadmapProduct } = await import(new URL('vectors/roadmap.js', reference));

const vectors = JSON.parse(readFileSync(corpus, 'utf8'));

function based(name) {
  const base = vectors.find((vector) => vector.name === name);
  if (!base) throw new Error(`the rails corpus has no vector «${name}»`);
  return structuredClone(base.input);
}

function expected(input) {
  const outcome = admit({
    state: new ServerState(input.state), registry: roadmapRegistry, product: roadmapProduct, origin: input.origin,
    intent: input.intent, serverNow: input.serverNow, limits: CONSTANTS,
  });
  return { result: outcome.result, state: outcome.state.toJSON() };
}

// The subtree dies after its creation, before the Undo: its tree record and its scope are dead.
const undone = based("undoCreateSubtree while the connection and the subtree are unchanged kills the subtree and clears the step's branch together");
const subtree = undone.intent.cmd.args.input.subtree;
const record = undone.state.rows['acct:A/roadmap'].find((row) => row.t === 'tree' && row.id === subtree);
record.life = ['dead', '2900:0:r_aaaaaaaaaaaa'];
delete record.f;
Object.assign(undone.state.scopes[`tree:${subtree}`], { state: 'dead', deadAt: 2900 });

// The replay's intent guards the holder's folder with a stamp it no longer holds.
const replayed = based('createSubtree on a step that owns a subtree answers that subtree');
replayed.intent.guard = [{ t: 'tree', id: 't_0000000000000001', field: 'folder', stamp: '1:0:r_aaaaaaaaaaaa' }];

// The intent that kills the root also moves thread0004, about a roadmap that stays, onto the root; it holds a message.
const moved = based("a root's death kills the conversations about it and about every subtree under it, with their messages, write fates and proposals, and its proposals in a conversation about all roadmaps");
moved.intent.d.push({ t: 'coachThread', id: 'thread0004', born: '2600:0:r_aaaaaaaaaaaa', f: { treeId: ['t_0000000000000001', '5000:0:r_aaaaaaaaaaaa'] } });
moved.state.rows['acct:A/roadmap'].push({
  t: 'coachMessage', id: 'message0004', life: ['alive', '2650:0:r_aaaaaaaaaaaa'], born: '2650:0:r_aaaaaaaaaaaa', seq: 1, rc: 100, ru: 100,
  f: { at: [2650, '2650:0:r_aaaaaaaaaaaa'], role: ['person', '2650:0:r_aaaaaaaaaaaa'], text: ['Reading plan', '2650:0:r_aaaaaaaaaaaa'], threadId: ['thread0004', '2650:0:r_aaaaaaaaaaaa'] },
});

// The dying root is opened from a step of a subtree under a roadmap that stays, by a pointer in his overlay of it.
const nested = based("a root's death spares a step of another roadmap that owns a subtree, whose pointer at the root is not read, and deletes a step there whose pointer opens it");
Object.assign(nested.state.scopes['tree:t_0000000000000008'], { seq: 2, counters: { node: 1 } });
nested.state.rows['tree:t_0000000000000008'].push({
  t: 'node', id: 'crate', life: ['alive', '2800:0:r_aaaaaaaaaaaa'], born: '2800:0:r_aaaaaaaaaaaa', seq: 2, rc: 200, ru: 200,
  f: { label: ['crate', '2800:0:r_aaaaaaaaaaaa'], ord: ['a0', '2800:0:r_aaaaaaaaaaaa'] },
});
nested.state.scopes['acct:A/overlay/t_0000000000000008'] = {
  kind: 'overlay', owner: 'A', state: 'alive', seq: 1, counters: {}, digest: '0'.repeat(64), governedBy: 'tree:t_0000000000000008',
};
nested.state.rows['acct:A/overlay/t_0000000000000008'] = [
  { t: 'pointer', id: 'crate', life: ['alive', '2900:0:r_aaaaaaaaaaaa'], f: { opens: ['t_0000000000000001', '2900:0:r_aaaaaaaaaaaa'] }, seq: 1, rc: 100, ru: 100 },
];

const cases = [
  { name: 'undoCreateSubtree of a subtree dead since its creation', input: undone },
  { name: 'createSubtree on a step that owns a subtree, past a guard that no longer holds', input: replayed },
  { name: 'a thread the dying root\'s intent moves onto it ends with its messages', input: moved },
  { name: 'a root\'s death deletes a step of a subtree under a roadmap that stays whose pointer opens it', input: nested },
];
process.stdout.write(JSON.stringify(cases.map((variant) => ({ ...variant, expect: expected(variant.input) }))));
