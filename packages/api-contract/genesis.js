// The kinds a roadmap is born with when it is given none, the one source the web plants from; the backend's
// (Legend::bornWith) are pinned to these bytes by LegendTest. GENESIS_STAMP is the stamp these kinds carry in a store
// that holds them stamped, as a device's old local store does.

export const GENESIS_STAMP = '1:0:genesis';

export const DEFAULT_KINDS = [
  { id: 'build', hue: 'terracotta', label: 'Build', description: 'Things you make' },
  { id: 'learn', hue: 'olive', label: 'Learn', description: 'Things you figure out' },
  { id: 'milestone', hue: 'gold', label: 'Milestone', description: 'Moments that matter' },
];
