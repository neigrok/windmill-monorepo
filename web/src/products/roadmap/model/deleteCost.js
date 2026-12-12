// What a deletion takes from the person's other roadmaps, as a delete's question says it: the switcher's for a roadmap,
// and the step page's for a step that owns a subtree. `openers` are what the device's copy reads of it
// (`ReplicaRoadmap.openersOf`): one `{ treeId, title, steps, subtrees }` per roadmap whose steps open the one going or a
// roadmap under it, `title` null for a hidden one, which is counted and never named, and `subtrees` saying one of those
// steps opens a roadmap under it.

// The cost line, or null where no step elsewhere opens it. The roadmaps named are the first two with a title, in the
// order `order` lists ids, as the switcher's menu does, and then in the order given; an opener with no title counts among
// the trees. `form` is the sentence that says it: `one` names the only tree, `two` both, `more` the first two and how
// many more, and `unnamed` counts the trees where too few can be named. `subtrees` says a counted step opens a roadmap
// under the one going.
export function deleteCost(openers, { untitled, order = [] }) {
  if (!openers?.length) return null;
  const steps = openers.reduce((sum, opener) => sum + opener.steps, 0);
  const trees = openers.length;
  const subtrees = openers.some((opener) => opener.subtrees);
  const place = (opener) => (order.includes(opener.treeId) ? order.indexOf(opener.treeId) : order.length);
  const [first, second] = openers.filter((opener) => opener.title !== null).sort((a, b) => place(a) - place(b))
    .map((opener) => opener.title.trim() || untitled);
  if (trees === 1 && first) return { form: 'one', steps, subtrees, tree: first };
  if (trees === 2 && second) return { form: 'two', steps, subtrees, first, second };
  if (trees > 2 && second) return { form: 'more', steps, subtrees, first, second, more: trees - 2 };
  return { form: 'unnamed', steps, subtrees, trees };
}
