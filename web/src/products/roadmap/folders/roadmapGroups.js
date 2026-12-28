// The person's roadmaps by folder, as the title menu and the phone's sheet list them.

// The grouped list as one list, each roadmap saying the folder it is in: the folders' by name, then those in none.
export function filedRoadmaps({ folders, loose }) {
  return [
    ...folders.flatMap(({ id, name, roadmaps }) => roadmaps.map((roadmap) => ({ ...roadmap, folder: { id, name } }))),
    ...loose.map((roadmap) => ({ ...roadmap, folder: null })),
  ];
}

// A list's rows, `{ tree }` each, in groups, one a folder and one for no folder (`folder` null), in the order the rows
// first reach each: the open roadmap leads its list, so its group leads the groups. Null where no row is in a folder, as a
// list with no folders has no groups.
export function roadmapGroups(rows) {
  if (!rows.some(({ tree }) => tree.folder)) return null;
  const groups = new Map();
  for (const row of rows) {
    const folder = row.tree.folder ?? null;
    if (!groups.has(folder?.id)) groups.set(folder?.id, { folder, rows: [] });
    groups.get(folder?.id).rows.push(row);
  }
  return [...groups.values()];
}
