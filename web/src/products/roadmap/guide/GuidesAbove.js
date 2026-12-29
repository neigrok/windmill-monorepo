// The guides above a tree: its folder's, then those of its holder's trees that lead down to it, farthest first, as its
// agents are given them before the tree's own. They are read here and written where they stand, each on its own tree or
// folder.

import { hasGuide, withLineFeeds } from './GuideDraft.js';

// What the device's copy, or `GET /v1/trees/{id}/guides`, answered: { guides: [{ treeId, title, text }] }, a folder's
// naming its `folder` in place of a tree. `above` holds each guide above `treeId` as it names itself, with its title and
// text, in the reply's order: the tree's own entry is left out, as the room holds that guide, one answered twice stands
// once, where it stood farthest, and an entry with no words is none. A tree with no title takes `untitled`. `shaped` is
// false where the body holds no array of guides, or an entry names no tree or folder or lacks a text: what is well formed
// is still read.
export function guidesAbove(reply, { treeId, untitled }) {
  const entries = Array.isArray(reply?.guides) ? reply.guides : null;
  const named = (id) => typeof id === 'string' && id !== '';
  const read = (entries ?? []).filter((guide) => (named(guide?.folder) || named(guide?.treeId)) && typeof guide.text === 'string');
  const above = new Map();
  for (const guide of read) {
    const from = named(guide.folder) ? { folder: guide.folder } : { treeId: guide.treeId };
    const id = from.folder ?? from.treeId;
    if (id === treeId || above.has(id) || !hasGuide(guide.text)) continue;
    above.set(id, {
      ...from,
      title: (typeof guide.title === 'string' && guide.title.trim()) || untitled,
      text: withLineFeeds(guide.text),
    });
  }
  return { above: [...above.values()], shaped: entries !== null && read.length === entries.length };
}
