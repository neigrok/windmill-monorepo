import { useState } from 'react';
import { track } from '../../../telemetry/beacon.js';
import { ViewPrefs } from '../persistence/ViewPrefs.js';

// The Graph's overlays, the legend and the minimap: off until the person turns one on, remembered per roadmap on this
// device (`ViewPrefs`), and offered where the room has the width to draw it, the legend from 744px and the minimap from
// 1024px. Each turn is told with its door: Display's `menu`, its `key` (L, M), the legend's own `card`, or the kind
// `picker`'s Manage kinds.
export function useGraphOverlays({ treeId, band }) {
  const [prefs] = useState(() => new ViewPrefs());
  const [stored, setStored] = useState(() => ({ treeId, ...prefs.overlays(treeId) }));
  const chosen = stored.treeId === treeId ? stored : { treeId, ...prefs.overlays(treeId) };
  if (chosen !== stored) setStored(chosen);
  const offered = { legend: band !== 'phone', minimap: band === 'desktop' };

  const turn = (overlay, shown, door) => {
    prefs.setOverlay(treeId, overlay, shown);
    setStored({ ...chosen, [overlay]: shown });
    track('roadmap_graph_display', { step: overlay, shown, door });
  };
  return {
    offered,
    legend: offered.legend && chosen.legend,
    minimap: offered.minimap && chosen.minimap,
    toggle: (overlay, door) => {
      if (!offered[overlay]) return false;
      turn(overlay, !chosen[overlay], door);
      return true;
    },
    show: (overlay, door) => {
      if (offered[overlay] && !chosen[overlay]) turn(overlay, true, door);
    },
  };
}
