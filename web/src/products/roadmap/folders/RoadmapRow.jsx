import React from 'react';
import { ChevronRight, FolderInput } from 'lucide-react';
import { Tooltip } from '../../../design-system';
import { track } from '../../../telemetry/beacon.js';
import { t } from '../i18n/index.js';
import { AdaptiveMenu } from './AdaptiveMenu.jsx';
import { moveSections } from './FolderMenu.jsx';
import './folders.css';

// One of the person's roadmaps, a row that leads into it with Move to folder at its end: under a pointer or the
// keyboard's focus from 744px, and always on a phone, in the chevron's place. `drag`
// (`useFolderDrag`), where there is a folder to go to, lets the whole row be carried there. `mark` is how
// the row shows it has just come here: `arrived` or `flashed`.
export function RoadmapRow({ roadmap, folder, folders, phone, drag, mark, onMove, onNewFolder }) {
  const title = roadmap.title.trim() || t('roadmap.common.untitled');
  return (
    <li className={`st-roadmaps-row${mark ? ` is-${mark}` : ''}${drag?.carried === roadmap.id ? ' is-carried' : ''}`} data-roadmap={roadmap.id}
      {...drag?.row(roadmap, title)}>
      <a className="st-roadmaps-row-title" draggable={drag ? false : undefined} href={`#/app/${roadmap.id}`} onClick={() => track('roadmap_your_roadmaps', { step: 'open' })}>{title}</a>
      <AdaptiveMenu phone={phone} label={t('roadmap.folder.move')} title={t('roadmap.folder.move')} about={title}
        sections={moveSections({ folders, current: folder, heading: phone ? null : t('roadmap.folder.moveTo'), onMove, onNew: onNewFolder })}
        opener={({ open, ...wiring }) => (
          <Tooltip label={t('roadmap.folder.move')} disabled={open || phone}>
            <button type="button" className={`st-roadmaps-move${open ? ' is-open' : ''}`} aria-label={t('roadmap.folder.moveRoadmap', { roadmap: title })} {...wiring}>
              <FolderInput size={phone ? 20 : 16} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
            </button>
          </Tooltip>
        )} />
      <ChevronRight className="st-roadmaps-row-open" size={20} aria-hidden />
    </li>
  );
}
