import test from 'node:test';
import assert from 'node:assert/strict';
import { Contract } from '../../../../platform/domain-kit/vectors.js';
import { ProposalPreview } from '../../../../../src/products/roadmap/coach/proposal/ProposalPreview.js';
import { layoutTree } from '../../../../../src/products/roadmap/layout/index.js';
import BubbleLayoutEngine from '../../../../../src/products/roadmap/layout/BubbleLayoutEngine.js';
import { SkillTree } from '../../../../../src/products/roadmap/model/SkillTree.js';

// The room's tree of a review vector's roadmap, and the review the domain reads of it.
function vectorNamed(start) {
  const vector = Contract.vectors('roadmap/domain/proposal-review.json').find((each) => each.name.startsWith(start));
  const [given] = vector.input.given.trees;
  const tree = new SkillTree({ id: given.id, title: given.meta.title, nodes: given.nodes.map((node) => ({
    id: node.id, label: node.label, color: node.color, order: node.ord,
    prerequisites: given.edges.filter((edge) => edge.to === node.id).map((edge) => edge.from),
  })) });
  return { tree, review: vector.expect.review, completed: new Set(given.marks.map((mark) => mark.node)) };
}

const seats = (positions) => Object.fromEntries([...positions].map(([id, seat]) => [id, { x: seat.x, y: seat.y }]));

test('ProposalPreview: the board\'s three rows read as the union, each step and link with its mark', () => {
  const { tree, review } = vectorNamed('the board\'s three rows');
  const preview = new ProposalPreview({ review, tree, engine: new BubbleLayoutEngine() });
  assert.deepEqual({
    marks: [...preview.marks],
    links: preview.links,
    graph: preview.graph.nodes.map((node) => [node.id, node.label, node.prerequisites]),
    board: preview.board.tree.nodes.map((node) => [node.id, node.prerequisites]),
    boardMarks: [...preview.board.marks],
    completed: [...preview.board.completed],
    states: [...preview.states],
  }, {
    marks: [['b', 'changed'], ['n_new', 'added']],
    links: [
      { from: 'a', to: 'c', mark: 'kept' }, { from: 'b', to: 'c', mark: 'kept' },
      { from: 'n_new', to: 'd', mark: 'added' }, { from: 'a', to: 'd', mark: 'removed' },
      { from: 'c', to: 'n_new', mark: 'added' },
    ],
    graph: [
      ['a', 'Leave the dock', []], ['b', 'Tie a bowline', []], ['c', 'Sail with an instructor', ['a', 'b']],
      ['d', 'Sail with a friend', ['n_new', 'a']], ['n_new', 'Sail with a coach', ['c']],
    ],
    board: [['a', []], ['b', []], ['c', ['a', 'b']], ['d', ['n_new']], ['n_new', ['c']]],
    boardMarks: [['b', 'changed'], ['d', 'changed'], ['n_new', 'added']],
    completed: ['a'],
    states: [['a', 'complete'], ['b', 'available'], ['c', 'locked'], ['d', 'locked'], ['n_new', 'locked']],
  });
});

test('ProposalPreview: the scene takes the links that stay as its model and the rest as marks; the drawing takes every step seated', () => {
  const { tree, review } = vectorNamed('the board\'s three rows');
  const engine = new BubbleLayoutEngine();
  const preview = new ProposalPreview({ review, tree, engine });
  const laid = seats(layoutTree(engine, preview.graph).positions);
  assert.deepEqual({
    edges: preview.scene.model.edges.map((edge) => [edge.from, edge.to]),
    nodes: preview.scene.model.nodes.map((node) => [node.id, node.state, { x: node.x, y: node.y }]),
    links: preview.scene.links,
    marks: [...preview.scene.marks],
    picture: preview.picture,
  }, {
    edges: [['a', 'c'], ['b', 'c']],
    nodes: [['a', 'complete', laid.a], ['b', 'available', laid.b], ['c', 'locked', laid.c], ['d', 'locked', laid.d], ['n_new', 'locked', laid.n_new]],
    links: [{ from: 'n_new', to: 'd', mark: 'added' }, { from: 'a', to: 'd', mark: 'removed' }, { from: 'c', to: 'n_new', mark: 'added' }],
    marks: [['b', 'changed'], ['n_new', 'added']],
    picture: {
      steps: [
        { id: 'a', label: 'Leave the dock', color: 'olive', ...laid.a, state: 'complete', mark: 'kept' },
        { id: 'b', label: 'Tie a bowline', color: 'olive', ...laid.b, state: 'available', mark: 'changed' },
        { id: 'c', label: 'Sail with an instructor', color: 'terracotta', ...laid.c, state: 'locked', mark: 'kept' },
        { id: 'd', label: 'Sail with a friend', color: 'terracotta', ...laid.d, state: 'locked', mark: 'kept' },
        { id: 'n_new', label: 'Sail with a coach', color: 'terracotta', ...laid.n_new, state: 'locked', mark: 'added' },
      ],
      links: [
        { from: 'a', to: 'c', mark: 'kept', lit: true }, { from: 'b', to: 'c', mark: 'kept', lit: false },
        { from: 'n_new', to: 'd', mark: 'added', lit: false }, { from: 'a', to: 'd', mark: 'removed', lit: true },
        { from: 'c', to: 'n_new', mark: 'added', lit: false },
      ],
      bounds: preview.scene.model.bounds,
    },
  });
});

test('ProposalPreview: a step moves only as the layout moves it for what the proposal adds; a removal moves nothing', () => {
  const engine = new BubbleLayoutEngine();
  const added = vectorNamed('the board\'s three rows');
  const withTheNewStep = new SkillTree({ id: added.tree.id, title: added.tree.title, nodes: [
    ...added.tree.nodes.map((node) => (node.id === 'd' ? { ...node, prerequisites: ['n_new', 'a'] } : node)),
    { id: 'n_new', label: 'Sail with a coach', color: 'terracotta', order: 'a0', prerequisites: ['c'] },
  ] });
  assert.deepEqual(
    seats(new Map(new ProposalPreview({ ...added, engine }).picture.steps.map((step) => [step.id, step]))),
    seats(layoutTree(engine, withTheNewStep).positions),
  );

  const removal = vectorNamed('a removal states its cost');
  const preview = new ProposalPreview({ ...removal, engine });
  assert.deepEqual([...preview.marks], [['a', 'removed']]);
  assert.deepEqual(seats(new Map(preview.picture.steps.map((step) => [step.id, step]))), seats(layoutTree(engine, removal.tree).positions));
  assert.deepEqual(preview.board.tree.nodes.map((node) => [node.id, node.prerequisites]), [['a', []], ['b', []], ['c', ['b']], ['d', []]]);
  assert.deepEqual([...preview.board.marks], [['a', 'removed'], ['c', 'changed'], ['d', 'changed']]);
});

test('ProposalPreview: where a removed link would close a loop with a new one, the layout reads the links the proposal leaves', () => {
  const tree = new SkillTree({ id: 't', title: 'Turned round', nodes: [
    { id: 'a', label: 'First', color: 'sky', prerequisites: [] },
    { id: 'b', label: 'Second', color: 'sky', prerequisites: ['a'] },
  ] });
  const review = { steps: [
    { id: 'a', label: 'First', color: 'sky', ord: 'a0', mark: 'kept', fields: [], done: false, follows: [{ id: 'b', mark: 'added' }] },
    { id: 'b', label: 'Second', color: 'sky', ord: 'a1', mark: 'kept', fields: [], done: false, follows: [{ id: 'a', mark: 'removed' }] },
  ] };
  const preview = new ProposalPreview({ review, tree, engine: new BubbleLayoutEngine() });
  assert.deepEqual({ graph: preview.graph.nodes.map((node) => [node.id, node.prerequisites]), links: preview.links, edges: preview.scene.model.edges, drawn: preview.scene.links }, {
    graph: [['a', ['b']], ['b', []]],
    links: [{ from: 'b', to: 'a', mark: 'added' }, { from: 'a', to: 'b', mark: 'removed' }],
    edges: [],
    drawn: [{ from: 'b', to: 'a', mark: 'added' }, { from: 'a', to: 'b', mark: 'removed' }],
  });
});

test('ProposalPreview: with no review it is the roadmap as it stands, unmarked', () => {
  const { tree, completed } = vectorNamed('the board\'s three rows');
  const engine = new BubbleLayoutEngine();
  const preview = new ProposalPreview({ tree, completed, engine });
  assert.deepEqual({
    marks: [...preview.marks], boardMarks: [...preview.board.marks], drawn: preview.scene.links,
    board: preview.board.tree.nodes.map((node) => [node.id, node.prerequisites]),
    completed: [...preview.board.completed],
    seats: seats(new Map(preview.picture.steps.map((step) => [step.id, step]))),
    states: [...preview.states],
  }, {
    marks: [], boardMarks: [], drawn: [],
    board: [['a', []], ['b', []], ['c', ['a', 'b']], ['d', ['a']]],
    completed: ['a'],
    seats: seats(layoutTree(engine, tree).positions),
    states: [['a', 'complete'], ['b', 'available'], ['c', 'locked'], ['d', 'available']],
  });
});
