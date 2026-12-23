// The kinds a roadmap is born with when it is given none. Imported by the web's model/Legend.js and the sync
// reference's roadmap product (sync/reference/roadmap/product.js); copied, and pinned to these bytes, by the web
// domain's GENESIS_KINDS (rules.test.js) and the backend's Legend::bornWith (LegendTest), to which the backend's
// subtree births (kGenesisKinds) are pinned in turn.

export const DEFAULT_KINDS = [
  { id: 'build', hue: 'terracotta', label: 'Build', description: 'Things you make' },
  { id: 'learn', hue: 'olive', label: 'Learn', description: 'Things you figure out' },
  { id: 'milestone', hue: 'gold', label: 'Milestone', description: 'Moments that matter' },
];
