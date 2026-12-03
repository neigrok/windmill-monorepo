import roster from '../../../../../packages/api-contract/roadmap/quests/roster.json' with { type: 'json' };

// The shared roster in its order, each quest as the room reads a roadmap: steps that name the steps they follow and
// their web links by bare address, the shape the thumbnail lays out and every planting road takes.
export const ROSTER = roster.map(({ id, group, estimate, source, plants }) => ({
  id,
  title: plants.title,
  group,
  estimate,
  source,
  kinds: plants.kinds.map(({ hue, label, description }) => ({ hue, label, description })),
  nodes: plants.steps.steps.map(({ key, label, icon, color, description, links }) => ({
    id: key,
    label,
    color,
    prerequisites: plants.steps.links.filter(([, to]) => to === key).map(([from]) => from),
    description,
    ...(links ? { links: links.map((link) => link.url) } : {}),
    ...(icon ? { icon } : {}),
  })),
}));
