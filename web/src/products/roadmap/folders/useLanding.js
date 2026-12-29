import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';

const BEAT_MS = 750;
// The controls a landing rests the focus on.
export const NEW_FOLDER = '.st-roadmaps-new';
export const headOf = (folder) => `[data-folder="${CSS.escape(folder)}"] .st-folder-fold`;
export const moreOf = (folder) => `[data-folder="${CSS.escape(folder)}"] .st-folder-more`;
export const moveOf = (roadmap) => `[data-roadmap="${CSS.escape(roadmap)}"] .st-roadmaps-move`;

const NOTHING = Object.freeze({ mark: null, folder: null, roadmaps: Object.freeze([]), focus: Object.freeze([]) });

// What an act on the folders has just changed in the list: the folder it made, brought into view and flashed, the roadmaps
// it moved, marked `arrived` or `flashed` where they stand now, and where focus goes, as the row that held it is drawn
// again in another folder: the first of `focus`, selectors, that takes it once the page has lost it, as a dialog closing
// after its act does. It stands for one beat, on a timer, since a person who asked for less motion sees no animation end.
export function useLanding(groups) {
  const [landing, setLanding] = useState(NOTHING);
  const wanted = useRef(NOTHING.focus);
  const land = useCallback((change) => {
    wanted.current = change.focus ?? NOTHING.focus;
    setLanding({ ...NOTHING, ...change });
  }, []);

  useEffect(() => {
    if (landing === NOTHING) return undefined;
    const timer = setTimeout(() => {
      wanted.current = NOTHING.focus;
      setLanding(NOTHING);
    }, BEAT_MS);
    return () => clearTimeout(timer);
  }, [landing]);

  useLayoutEffect(() => {
    if (landing.folder !== null) document.querySelector(`[data-folder="${CSS.escape(landing.folder)}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [landing.folder, groups]);

  useLayoutEffect(() => {
    if (document.activeElement !== document.body) return;
    for (const selector of wanted.current) {
      const control = document.querySelector(selector);
      control?.focus();
      if (control && document.activeElement === control) {
        wanted.current = NOTHING.focus;
        return;
      }
    }
  });

  return { landing, land };
}
