import React from 'react';
import { GuideNote } from '../guide/GuideNote.jsx';
import { withLineFeeds } from '../guide/GuideDraft.js';

const NONE_ABOVE = Object.freeze([]);

// A folder's guide in the note a roadmap's guide is written in, opened to write from its folder's ⋯, `entry`, which the
// note hands focus back to.
export function FolderGuide({ folder, acts, entry, keyboard, phone, onClose }) {
  const guide = {
    scope: 'folder',
    text: folder.guide,
    above: NONE_ABOVE,
    owner: true,
    deviceOnly: acts.reading().place === 'device',
    roadmapTitle: folder.name,
    arrival: 0,
    entry,
    opened: { writing: { offset: withLineFeeds(folder.guide).length }, keyboard },
    close: onClose,
    save: (draft) => acts.saveGuide(folder.id, draft),
  };
  return <GuideNote guide={guide} band={phone ? 'phone' : 'desktop'} />;
}
