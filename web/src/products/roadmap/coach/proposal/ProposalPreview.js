// Roadmap Coach §7, the picture a review draws (boards 07.2 and 08.2): the union of the roadmap as it stands and as a
// proposal would leave it, built as the room's own tree and seated by the room's own layout, so a step the proposal adds
// sits where the layout puts it and a step or a link it removes stays where it stood. Each step and each link carries its
// mark. The Graph reads every link; the Board reads the links the proposal leaves, with a removed step where it stood.
// With no review, where the changes no longer fold, it is the roadmap as it stands, unmarked.

import { layoutTree } from '../../layout/index.js';
import { domainReading } from '../../model/domainReads.js';
import { makeRenderable } from '../../model/renderableGraph.js';
import { SkillTree } from '../../model/SkillTree.js';
import { edgeKey } from '../../scene/edgeKey.js';
import { DEFAULT_NODE_COLOR } from '../../theme.js';

export class ProposalPreview {
  // `review` is a `ProposalReview` or its `json`, `tree` the room's roadmap, `engine` the room's layout engine. `completed`,
  // the room's marks, is read only where no review stands: a review says which steps are done.
  constructor({ review = null, tree, completed = new Set(), engine }) {
    const standing = new Map(tree.nodes.map((node) => [node.id, node]));
    const stands = domainReading(tree, { completed }).states;
    const steps = review?.steps ?? tree.nodes.map((node) => ({
      id: node.id, label: node.label, color: node.color, ord: node.order, mark: 'kept', done: stands.get(node.id) === 'complete',
      follows: node.prerequisites.map((id) => ({ id, mark: 'kept' })),
    }));
    // The room's order for the steps it holds, then the steps the proposal adds, in the review's.
    const place = new Map(tree.nodes.map((node, at) => [node.id, at]));
    const ordered = [...steps.filter((step) => place.has(step.id)).sort((a, b) => place.get(a.id) - place.get(b.id)),
      ...steps.filter((step) => !place.has(step.id))];
    const rooted = (follows) => ({
      id: tree.id, title: tree.title, guide: tree.guide, author: tree.author,
      nodes: ordered.map((step) => ({
        ...(standing.get(step.id) ?? { id: step.id, order: step.ord }), label: step.label, color: step.color,
        prerequisites: follows(step).map((each) => each.id),
      })),
    });
    // What the proposal leaves: each step after the steps it would follow, a removed step after the ones it followed.
    const left = makeRenderable(rooted((step) => step.follows.filter((each) => step.mark === 'removed' || each.mark !== 'removed'))).tree;
    // Every link, so nothing moves but for what the proposal adds; where a removed link would close a loop with a new
    // one, the layout reads the links the proposal leaves.
    const whole = makeRenderable(rooted((step) => step.follows));

    this.marks = new Map(steps.filter((step) => step.mark !== 'kept').map((step) => [step.id, step.mark]));
    this.links = ordered.flatMap((step) => step.follows.map((each) => ({ from: each.id, to: step.id, mark: each.mark })));
    const leftTree = new SkillTree(left);
    this.graph = whole.cycles.length ? leftTree : new SkillTree(whole.tree);

    const done = new Set(steps.filter((step) => step.done).map((step) => step.id));
    this.states = domainReading(leftTree, { completed: done }).states;
    // The Board has no links to draw, so a step whose links change wears the changed mark there.
    this.board = {
      tree: leftTree,
      completed: done,
      marks: new Map(steps.flatMap((step) => {
        if (step.mark !== 'kept') return [[step.id, step.mark]];
        return step.follows.some((each) => each.mark !== 'kept') ? [[step.id, 'changed']] : [];
      })),
    };

    const { positions } = layoutTree(engine, this.graph);
    const model = this.graph.toRenderModel(positions, this.states);
    const keeps = new Set(this.links.filter((link) => link.mark === 'kept').map((link) => edgeKey(link.from, link.to)));
    // What `SkillTreeScene.showPreview` takes: the union as the scene's model with the links that stay, each step's state,
    // and the marks the scene draws over them.
    this.scene = {
      model: { ...model, edges: model.edges.filter((edge) => keeps.has(edgeKey(edge.from, edge.to))) },
      states: this.states,
      marks: this.marks,
      links: this.links.filter((link) => link.mark !== 'kept'),
    };
    // What the diff drawing takes: every step at its seat with its state and mark, and every link with its mark, lit
    // where the step it leaves is done.
    this.picture = {
      steps: this.graph.nodes.map((node) => ({
        id: node.id, label: node.label, color: node.color ?? DEFAULT_NODE_COLOR, ...positions.get(node.id),
        state: this.states.get(node.id), mark: this.marks.get(node.id) ?? 'kept',
      })),
      links: this.links.map((link) => ({ ...link, lit: this.states.get(link.from) === 'complete' })),
      bounds: model.bounds,
    };
    Object.freeze(this);
  }
}
