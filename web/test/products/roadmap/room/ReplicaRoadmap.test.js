import test from 'node:test';
import assert from 'node:assert/strict';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { readFileSync } from 'node:fs';
import { roadmapRegistry, runRead } from '../domain/vectors.js';
import { CreateRoadmap, CreateSubtree } from '../../../../src/products/roadmap/domain/roadmaps.js';
import { CreateStep } from '../../../../src/products/roadmap/domain/steps.js';
import { Complete, SetPointer } from '../../../../src/products/roadmap/domain/progress.js';
import { RoadmapKind } from '../../../../src/products/roadmap/domain/kinds.js';
import { RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { HeldRoadmap, ReplicaRoadmap } from '../../../../src/products/roadmap/room/ReplicaRoadmap.js';
import { Opening } from '../../../../src/products/roadmap/model/Opening.js';

const committed = (outcome) => {
  assert.equal(outcome.kind, 'committed', JSON.stringify(outcome));
  return outcome.result;
};

test('a roadmap someone else owns reads as theirs: no pointer and no workspace, its subtrees as the server tells them or else unread, and its place from the roadmaps above it', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  try {
    const { tree, steps } = committed(await a.runner.runAct(new CreateRoadmap('My year', { steps: [
      { key: 'sail', label: 'Learn to sail' }, { key: 'book', label: 'Write the book' },
    ], links: [] })));
    const { subtree } = committed(await a.runner.runAct(new CreateSubtree(tree, steps.sail)));
    const knot = committed(await a.runner.runAct(new CreateStep(subtree, { label: 'Tie a bowline' }, [])));
    committed(await a.runner.runAct(Complete(subtree, knot)));
    committed(await a.runner.runAct(SetPointer(tree, steps.book, tree)));
    const held = (id) => new HeldRoadmap({ id, tree: a.engine.observe(RoadmapScopes.tree(id)).getSnapshot().drawn });

    const root = new ReplicaRoadmap(roadmapRegistry, tree, [held(tree)]);
    const sail = root.seed.nodes.find((step) => step.id === steps.sail).opening;
    assert.deepEqual({ state: root.state, mine: root.mine, workspace: root.workspace,
      sail: { treeId: sail.treeId, read: sail.read, owned: sail.owned, face: sail.face },
      book: root.seed.nodes.find((step) => step.id === steps.book) },
    { state: 'open', mine: false, workspace: {},
      sail: { treeId: subtree, read: false, owned: true, face: 'unread' },
      book: { id: steps.book, label: 'Write the book', icon: '', color: 'terracotta', order: 'a1',
        createdAt: { ms: 1_800_000_000_000, counter: 1, actor: 'r_000000000002' }, createdMs: 1_800_000_000_000, prerequisites: [],
        status: undefined, description: undefined, links: undefined, opens: undefined } });

    const told = Opening.owned({ id: subtree, done: 1, total: 2, state: 'open' });
    const toldOf = (word) => root.seedOf(tree, new Map([[steps.sail, word]])).nodes.find((step) => step.id === steps.sail).opening;
    const other = toldOf(Opening.owned({ id: 't_00000000000000ff', done: 1, total: 1, state: 'complete' }));
    assert.deepEqual({ same: toldOf(told) === told, other: { treeId: other.treeId, read: other.read, owned: other.owned, face: other.face } },
      { same: true, other: { treeId: subtree, read: false, owned: true, face: 'unread' } },
      'the server’s word stands on the step whose subtree it names, and a word of another subtree leaves it unread');

    assert.equal(new ReplicaRoadmap(roadmapRegistry, subtree, [held(subtree)]).state, 'waiting', 'where it stands waits for the roadmap above it');
    const inside = new ReplicaRoadmap(roadmapRegistry, subtree, [held(subtree), held(tree)]);
    assert.deepEqual({ state: inside.state, title: inside.seed.title, place: { ...inside.seed.place }, visibility: inside.seed.visibility,
      steps: inside.seed.nodes.map((step) => step.label) }, {
      state: 'open', title: 'Learn to sail', visibility: 'private', steps: ['Tie a bowline'],
      place: { root: tree, parent: { tree, step: steps.sail }, path: [{ tree, step: steps.sail, title: 'My year' }], depth: 1 },
    });
    assert.equal(new ReplicaRoadmap(roadmapRegistry, tree, [held(tree)], { listRead: false }).state, 'waiting',
      'a roadmap not in a list the device has not read may yet be the person’s own');
    assert.equal(new ReplicaRoadmap(roadmapRegistry, 't_00000000000000aa', [new HeldRoadmap({ id: 't_00000000000000aa' })]).state, 'missing');
  } finally {
    a.close();
  }
});

test('a roadmap’s counts are read once every roadmap its steps open is read, and each of theirs, a pointer back to itself included', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  try {
    const { tree, steps } = committed(await a.runner.runAct(new CreateRoadmap('My year', { steps: [
      { key: 'sail', label: 'Learn to sail' }, { key: 'book', label: 'Write the book' },
    ], links: [] })));
    const { subtree } = committed(await a.runner.runAct(new CreateSubtree(tree, steps.sail)));
    const { subtree: knots } = committed(await a.runner.runAct(new CreateSubtree(subtree, committed(await a.runner.runAct(new CreateStep(subtree, { label: 'Tie knots' }, []))))));
    committed(await a.runner.runAct(SetPointer(tree, steps.book, tree)));
    const records = (id) => a.engine.observe(RoadmapScopes.tree(id)).getSnapshot().drawn;
    const overlay = a.engine.observe(RoadmapScopes.overlay(tree)).getSnapshot().drawn;
    const listed = a.engine.observe(RoadmapScopes.account).getSnapshot().drawn.find((record) => record.t === 'tree' && record.id === tree);
    const root = new HeldRoadmap({ id: tree, tree: records(tree), overlay, record: listed });
    const held = (id, read) => new HeldRoadmap({ id, tree: read ? records(id) : [], read });
    const countsRead = (subtreeRead, knotsRead) => new ReplicaRoadmap(roadmapRegistry, tree, [root, held(subtree, subtreeRead), held(knots, knotsRead)]).countsRead;
    assert.deepEqual({ neither: countsRead(false, false), subtree: countsRead(true, false), both: countsRead(true, true) },
      { neither: false, subtree: false, both: true });
  } finally {
    a.close();
  }
});

test('of two kinds that wear one hue, the legend shows the one born first', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  try {
    const { tree } = committed(await a.runner.runAct(new CreateRoadmap('Learn to sail')));
    const scope = RoadmapScopes.tree(tree);
    const records = a.engine.observe(scope).getSnapshot().drawn;
    const build = records.find((record) => record.t === RoadmapKind.type && record.id === 'build');
    const twin = { ...build, id: 'twin', born: '1900000000000:0:r_other', f: { ...build.f, label: ['Make', build.f.label[1]] } };
    const read = new ReplicaRoadmap(roadmapRegistry, tree, [new HeldRoadmap({ id: tree, tree: [...records, twin] })]);
    assert.deepEqual(read.seed.kinds.map((kind) => kind.id), ['build', 'learn', 'milestone']);
  } finally {
    a.close();
  }
});

test('a roadmap a pull is still bringing waits without being read, and once read the domain reads it once while it stays the same', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  try {
    const { tree } = committed(await a.runner.runAct(new CreateRoadmap('My year', { steps: [{ key: 'sail', label: 'Learn to sail' }], links: [] })));
    const served = a.engine.observe(RoadmapScopes.tree(tree)).getSnapshot().drawn.map((record) => ({ ...record, ru: 1_800_000_000_000 }));
    let reads = 0;
    class Counted extends HeldRoadmap {
      copy(registry) {
        reads += 1;
        return super.copy(registry);
      }
    }
    const pulling = new Counted({ id: tree, tree: served, read: false });
    assert.deepEqual({ state: new ReplicaRoadmap(roadmapRegistry, tree, [pulling]).state, readable: pulling.readable, reads },
      { state: 'waiting', readable: false, reads: 0 });

    const whole = new Counted({ id: tree, tree: served, read: true });
    const first = new ReplicaRoadmap(roadmapRegistry, tree, [whole]);
    const second = new ReplicaRoadmap(roadmapRegistry, tree, [whole]);
    assert.deepEqual({ states: [first.state, second.state], titles: [first.seed.title, second.seed.title], same: first.account.trees.get(tree) === second.account.trees.get(tree), reads },
      { states: ['open', 'open'], titles: ['My year', 'My year'], same: true, reads: 1 });
  } finally {
    a.close();
  }
});

test('a held roadmap is readable exactly where the domain reads it as read, in every roadmap case of the replica corpus', () => {
  const cases = JSON.parse(readFileSync(new URL('../../../../../packages/api-contract/roadmap/domain/replica.json', import.meta.url), 'utf8'))
    .filter(({ input }) => input.operation === 'roadmap');
  const answers = cases.map(({ name, input }) => {
    const held = new HeldRoadmap({ id: input.id, record: input.listed ?? null, tree: input.tree, overlay: input.overlay?.drawn ?? [],
      queued: input.overlay?.queued ?? [], read: input.read, made: input.made ?? false });
    return { name, readable: held.readable, domain: held.tree(roadmapRegistry).read === 'loaded' };
  });
  assert.deepEqual(answers, cases.map(({ name, input }) => {
    const read = runRead(input).read === 'loaded';
    return { name, readable: read, domain: read };
  }));
  assert.equal(cases.length, 10);
});
