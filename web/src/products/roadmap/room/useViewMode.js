import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { flushSync } from 'react-dom';
import { readNavigation, subscribeNavigation } from '../../../shell/navigation.js';

// The one place that says how wide the roadmap room is. The room is its root, `.st-root`: its style sheets query that box
// as the container `st-room` (skilltree.css) and the script reads the same box here, so the room lays out for the width it
// has, whatever stands beside it in the window.
const TABLET_MIN = 744;
const DESKTOP_MIN = 1024;
const FULL_DESKTOP_MIN = 1280;

// How wide the room is now. A part of the room mounted on a page with no room around it stands in the window.
export const roomWidth = () => document.querySelector('.st-root')?.clientWidth ?? window.innerWidth;

function breakpointFor(width) {
  if (width < TABLET_MIN) return 'phone';
  if (width < DESKTOP_MIN) return 'tablet';
  return 'desktop';
}

const bandOf = (width) => ({ breakpoint: breakpointFor(width), fullDesktop: width >= FULL_DESKTOP_MIN });

function isShared() {
  if (typeof window === 'undefined') return false;
  const shared = new URLSearchParams(readNavigation().search).has('view');
  // The /t/:id path is read-only ONLY while it is the rendered route: the pathname is sticky across
  // hash-only nav, so an owner opening their own /t/ link would otherwise stay locked read-only.
  const pathShare = readNavigation().pathname.startsWith('/t/') && !readNavigation().hash.startsWith('#/');
  return shared || pathShare
    || readNavigation().hash.startsWith('#/t/') || readNavigation().hash.startsWith('#/demo');
}

// `rootRef` holds the room's root. The band is its width's: phone below 744px, tablet below 1024px, else desktop, which
// stands in full (`fullDesktop`) from 1280px. Until the root is in the document the room takes the window's width, which
// is its own while nothing stands beside it. `windowBand` is the window's own band, which says what the room is used
// with whatever stands beside it: the editor follows it (`editorOf`).
export function useViewMode(rootRef) {
  const [band, setBand] = useState(() => bandOf(typeof window === 'undefined' ? DESKTOP_MIN : window.innerWidth));
  const [shared, setShared] = useState(isShared);
  const drawn = useRef(band);
  drawn.current = band;
  // The style sheets follow the root's box as it is laid out, so a width that brings another band draws it in that frame.
  // A root that is not laid out has no width to give, and the room keeps the band it had.
  useLayoutEffect(() => {
    const observer = new ResizeObserver(([entry]) => {
      if (entry.contentRect.width === 0) return;
      const next = bandOf(entry.contentRect.width);
      if (next.breakpoint === drawn.current.breakpoint && next.fullDesktop === drawn.current.fullDesktop) return;
      flushSync(() => setBand(next));
    });
    observer.observe(rootRef.current);
    return () => observer.disconnect();
  }, []);
  useEffect(() => subscribeNavigation(() => setShared(isShared())), []);
  const windowBand = useWindowBand();
  return { ...band, windowBand, shared };
}

// The editor the room offers, from the window's band and who is looking: a desktop window holds the keyboard and the
// pointer, so its room keeps the desktop editor (the chords, Delete, the Graph's letters, the selection bar, legend
// editing) at whatever width a docked Coach leaves it, and a tablet window takes the owner's touch editing. One editor
// at a time, or none: `demotion` is a demoted owner's notice, `knownReader` a roadmap that loaded as someone else's.
export function editorOf(windowBand, { shared, demotion, knownReader, owner }) {
  if (windowBand === 'desktop') return shared || demotion || knownReader ? null : 'desktop';
  if (windowBand === 'tablet' && owner) return 'tablet';
  return null;
}

const windowBand = {
  subscribe: (listener) => {
    window.addEventListener('resize', listener);
    return () => window.removeEventListener('resize', listener);
  },
  read: () => breakpointFor(window.innerWidth),
};

// The band of a page of roadmap's that is not the room and fills the window, where nothing docks beside it: the quest
// shelf, the birth page and Browse read the window's width.
export const useWindowBand = () => useSyncExternalStore(windowBand.subscribe, windowBand.read, () => 'desktop');
