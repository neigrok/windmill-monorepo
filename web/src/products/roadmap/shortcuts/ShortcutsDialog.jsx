// The keyboard-shortcuts reference, rendered from shortcutMap.

import React, { useEffect, useState } from 'react';
import { Dialog } from '../../../design-system';
import { track } from '../../../telemetry/beacon.js';
import { SHORTCUTS_TITLE } from '../copy.js';
import { visibleGroups, keyLabel, detectPlatform } from './shortcutMap.js';
import { t } from '../i18n/index.js';

function Keycap({ children }) {
  return <kbd className="st-keycap">{children}</kbd>;
}

function GesturePill({ children }) {
  return <span className="st-gesture">{children}</span>;
}

export function ShortcutsDialog({ open, onClose, readOnly = false, owner = !readOnly, view = 'graph', graphAvailable = true, coach = false }) {
  const [platform, setPlatform] = useState(detectPlatform);
  const board = view === 'board';
  const shownPlatform = board ? detectPlatform() : platform;
  useEffect(() => {
    if (open) track('roadmap_shortcuts_open', { view });
  }, [open, view]);

  return (
    <Dialog open={open} onClose={onClose} title={board ? SHORTCUTS_TITLE : t('roadmap.shortcuts.keyboardShortcuts')} width={600} preserveOutsideFocus
      className="st-shortcuts-dialog" closeButtonSize={44} padding="var(--st-sc-padding)" focusableBody
      header={!board && <div className="st-sc-toolbar">
        <div className="st-sc-toggle" role="group" aria-label={t('roadmap.shortcuts.platform')}>
          <button type="button" aria-pressed={platform === 'mac'} onClick={() => setPlatform('mac')}>{t('roadmap.shortcuts.mac')}</button>
          <button type="button" aria-pressed={platform === 'windows'} onClick={() => setPlatform('windows')}>{t('roadmap.shortcuts.windows')}</button>
        </div>
      </div>}>

      <div className="st-sc-grid">
        {visibleGroups(readOnly, view, owner, graphAvailable, coach).map((group) => (
          <section className="st-sc-group" key={group.id}>
            <h3 className="st-sc-heading">{group.title}</h3>
            <ul className="st-sc-list">
              {group.rows.map((row) => (
                <li className={`st-sc-row${row.chords.length > 1 ? ' st-sc-row--alternatives' : ''}`} key={row.label}>
                  <span className="st-sc-label">{row.label}</span>
                  <span className="st-sc-keys">
                    {row.chords.map((chord, chordIndex) => (
                      <span className="st-sc-alternative" key={chordIndex}>
                        {chordIndex > 0 && <span className="st-sc-or">{t('roadmap.shortcuts.or')}</span>}
                        <span className="st-sc-chord">
                          {chord.map((token, tokenIndex) =>
                            token.kind === 'key'
                              ? <Keycap key={tokenIndex}>{keyLabel(token.label, shownPlatform)}</Keycap>
                              : <GesturePill key={tokenIndex}>{token.label}</GesturePill>
                          )}
                        </span>
                      </span>
                    ))}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
