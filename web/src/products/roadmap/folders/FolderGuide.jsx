import React, { useMemo, useRef } from 'react';
import { GuideNote } from '../guide/GuideNote.jsx';
import { withLineFeeds } from '../guide/GuideDraft.js';
import { NEW_FOLDER, moreOf } from './useLanding.js';

const NONE_ABOVE = Object.freeze([]);

// A folder's guide in the note a roadmap's guide is written in, opened to write from its folder's ⋯. The note stands until
// the person closes it: where the folder is `gone` it says so and keeps the draft to copy. Focus goes back to the ⋯ of the
// folder as it is read then, or to New folder.
export function FolderGuide({ folder, gone, acts, keyboard, phone, onClose }) {
  const read = useRef(folder);
  read.current = folder;
  const entry = useMemo(() => ({
    get current() { return document.querySelector(moreOf(read.current.id)) ?? document.querySelector(NEW_FOLDER); },
  }), []);
  const guide = {
    scope: 'folder',
    text: folder.guide,
    above: NONE_ABOVE,
    owner: true,
    gone,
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
