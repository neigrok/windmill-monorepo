// `node variants.mjs`: rails vectors each changed in the one way a case needs, as the reference admits them.

import { readFileSync } from 'node:fs';

const reference = new URL('../../../../../../packages/api-contract/sync/reference/', import.meta.url);
const corpus = new URL('../../../../../../packages/api-contract/roadmap/sync/corpus/admit.json', import.meta.url);

const { CONSTANTS } = await import(new URL('core/constants.js', reference));
const { admit } = await import(new URL('server/admit.js', reference));
const { ServerState } = await import(new URL('server/state.js', reference));
const { railsRegistry, roadmapProduct } = await import(new URL('vectors/roadmap.js', reference));

const vectors = JSON.parse(readFileSync(corpus, 'utf8'));

function based(name) {
  const base = vectors.find((vector) => vector.name === name);
  if (!base) throw new Error(`the rails corpus has no vector «${name}»`);
  return structuredClone(base.input);
}

function expected(input) {
  const outcome = admit({
    state: new ServerState(input.state), registry: railsRegistry, product: roadmapProduct, origin: input.origin,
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

const cases = [
  { name: 'undoCreateSubtree of a subtree dead since its creation', input: undone },
  { name: 'createSubtree on a step that owns a subtree, past a guard that no longer holds', input: replayed },
];
process.stdout.write(JSON.stringify(cases.map((variant) => ({ ...variant, expect: expected(variant.input) }))));
