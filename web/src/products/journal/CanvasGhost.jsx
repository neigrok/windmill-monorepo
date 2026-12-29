// The canvas, before it arrives. Every number below is read off journal.css and must keep matching it.

import React from 'react';
import { Ghost, GhostBar } from '../../design-system/index.js';

const COLUMN = { width: 'min(640px, 100% - 44px)', margin: '0 auto', padding: '32px 0 clamp(140px, 24vh, 280px)' };

// .journal-prose is 16/28, so a 10px bar on an 18px gap keeps the arriving prose's rhythm.
const LINE_WIDTHS = ['100%', '94%', '88%', '40%'];

export function CanvasGhost() {
  return (
    <Ghost anchor="bottom">
      <div style={COLUMN}>
        {/* Three days: two above tonight, tonight last. .journal-day is 34px apart. */}
        {[0, 1, 2].map((day) => (
          <div key={day} style={{ marginBottom: 34 }}>
            <div style={{ padding: '8px 0 6px' }}>
              <GhostBar width={150} height={12} tone="var(--neutral-200)" />
            </div>
            <div style={{ marginTop: 8, display: 'flex', flexDirection: 'column', gap: 18 }}>
              {LINE_WIDTHS.map((width) => <GhostBar key={width} width={width} height={10} />)}
            </div>
          </div>
        ))}
      </div>
    </Ghost>
  );
}
