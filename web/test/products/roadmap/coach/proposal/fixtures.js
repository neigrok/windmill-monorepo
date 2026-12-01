// The boards' fixture for Roadmap Coach's proposal parts: Learn to sail with three steps done, and the proposals the domain
// reviews of it.

import { ProposalReview } from '../../../../../src/products/roadmap/domain/abilities/review.js';
import { learnToSailNodes } from '../../browserFixture.js';

export const TREE = 't_5a11000000000001';
export const DONE = ['course', 'parts', 'rig'];
const KINDS = [['build', 'terracotta', 'Build'], ['learn', 'olive', 'Learn'], ['milestone', 'gold', 'Milestone'], ['explore', 'sky', 'Explore']];

// The roadmap as the domain's abilities read it standing.
const standing = { stamps: [], trees: [{
  id: TREE, present: true, read: 'loaded', own: true, updatedAt: null, parent: null,
  meta: { title: 'Learn to sail', guide: '', guideInherited: false, root: TREE, depth: 0, visibility: 'private', reach: 'private' },
  nodes: learnToSailNodes.map((step, at) => ({ id: step.id, present: true, born: null, rc: null, ru: null, label: step.label, icon: '', color: step.color,
    ord: `a${at}`, status: 'none', description: '', links: [], branch: null })),
  edges: learnToSailNodes.flatMap((step) => step.prerequisites.map((from) => ({ from, to: step.id, present: true }))),
  kinds: KINDS.map(([id, hue, label], at) => ({ id, present: true, born: null, hue, label, description: '', ord: `a${at}` })),
  marks: DONE.map((node) => ({ node, status: 'complete', outOfOrder: false, recordedAt: 1800000000000, deviceAt: 1800000000000 })),
  pointers: [],
}] };

// The boards' proposal of three changes; a newer one of four; one that adds, removes and rewrites, for the Board's three
// marks; and one that names a step the roadmap no longer holds, so it no longer folds.
const THREE = [
  { op: 'add_step', nodeId: 'instructor', label: 'Sail with an instructor', kind: 'build', prerequisites: ['triangle'] },
  { op: 'connect', nodeId: 'solo', prerequisiteId: 'instructor' },
  { op: 'disconnect', nodeId: 'solo', prerequisiteId: 'triangle' },
  { op: 'describe', nodeId: 'rig', description: 'Halyards, sheets, rudder, then the bung: a checklist.' },
];
const CHANGES = {
  three: THREE,
  four: [...THREE, { op: 'add_step', nodeId: 'night', label: 'Sail at night', kind: 'learn', prerequisites: ['instructor'] }],
  tidy: [
    { op: 'add_step', nodeId: 'instructor', label: 'Sail with an instructor', kind: 'build', prerequisites: ['triangle'] },
    { op: 'remove_step', nodeId: 'bowline' },
    { op: 'rename', nodeId: 'rig', label: 'Rig the boat alone' },
  ],
  stale: [{ op: 'rename', nodeId: 'gone', label: 'Reef the sail' }, { op: 'set_progress', nodeId: 'wind', status: 'complete' }],
};
export const proposals = Object.fromEntries(Object.entries(CHANGES).map(([name, changes]) => {
  const over = ProposalReview.over(standing, TREE, changes);
  const review = 'review' in over ? over.review.json : null;
  return [name, { review, rows: review?.rows ?? ProposalReview.recorded(standing, TREE, changes).rows }];
}));
