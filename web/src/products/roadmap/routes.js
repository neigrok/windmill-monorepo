import { createElement, lazy } from 'react';
import { Route } from 'lucide-react';
import { invalidateStepDraftSession } from './step/StepDraftSession.js';
import { readNavigation, replaceLocation } from '../../shell/navigation.js';
import { PlaceStore } from './persistence/PlaceStore.js';
import { noteForked } from './persistence/ViewPrefs.js';
import { confirmDeviceOwner } from './persistence/LocalTreeRegistry.js';
import { DEMO_TREE_ID } from './demo/demoStage.js';
import { roadmapLandingHead } from './marketing/landingHead.js';
import { frontPicture } from './marketing/frontPicture.js';
import { t } from './i18n/entry/index.js';
import { YOUR_ROADMAPS } from './identity/HeldDeletion.js';
import { roomHashOf } from './coach/coachAddress.js';
import { rewriteDeviceValue } from './domain/carryLedger.js';
import { mergeDeviceRow, renameDeviceKey } from './domain/records.js';
import { roadmapRails } from './rails.js';

const StepDraftNotice = lazy(() => import('./step/StepDraftProvider.jsx').then((m) => ({ default: m.StepDraftNotice })));
const RoadmapSession = lazy(() => import('./RoadmapSession.jsx').then((m) => ({ default: m.RoadmapSession })));

// Roadmap's part in a sign-in, a sign-out and an account change, loaded when one comes.
const accountChange = () => import('./carry/accountChange.js');

// Whether the account's replica keeps a row of Coach's, of one of these kinds, that the seat change must act on; with
// none, nothing of Coach is loaded. A browser that never asked Coach keeps none.
function coachKeeps(engine, kinds) {
  return Object.keys(engine.readDeviceRows('roadmap')).some((key) => kinds.some((kind) => key.startsWith(kind)));
}
const roadmapCoach = () => import('./coach/roadmapCoach.js');

const importSkillTreeApp = () => import('./index.js').then((m) => ({ default: m.SkillTreeApp }));
const SkillTreeApp = lazy(importSkillTreeApp);
const BrowsePage = lazy(() => import('./browse/BrowsePage.jsx').then((m) => ({ default: m.BrowsePage })));
const YourRoadmaps = lazy(() => import('./identity/YourRoadmaps.jsx').then((m) => ({ default: m.YourRoadmaps })));
const HomeCard = lazy(() => import('./HomeCard.jsx').then((m) => ({ default: m.HomeCard })));

const RoadmapSettingsSection = lazy(() => import('./settings/RoadmapSettingsSection.jsx').then((m) => ({ default: m.RoadmapSettingsSection })));

function home() {
  const place = new PlaceStore().load();
  return place?.treeId ? `#/app/${place.treeId}` : '#/app';
}

function landingAfterSignIn(forkedTree) {
  if (!forkedTree) return home();
  noteForked();
  return `#/app/${forkedTree}`;
}

// Coach's page on a phone stands on its room's address with one more segment, and names the same roadmap: in the demo,
// which has no Coach, its address opens the room.
export function appTarget(hash) {
  const path = roomHashOf(hash).split('?')[0];
  if (path.startsWith('#/demo')) return { treeId: DEMO_TREE_ID, birth: false, start: false, demo: true };
  if (path.startsWith('#/t/')) return { treeId: path.slice('#/t/'.length) || null, birth: false, start: false, demo: false };
  if (path === '#/app/new') return { treeId: null, birth: true, start: false, demo: false };
  if (path === '#/app/start') return { treeId: null, birth: false, start: true, demo: false };
  if (path.startsWith('#/app/')) return { treeId: path.slice('#/app/'.length) || null, birth: false, start: false, demo: false };
  return { treeId: null, birth: false, start: false, demo: false };
}

export function pathTarget(pathname = typeof window === 'undefined' ? '' : window.location.pathname) {
  const match = /^\/t\/([^/]+)\/?$/.exec(pathname);
  if (!match) return null;
  let id;
  try { id = decodeURIComponent(match[1]); }  // a malformed %-escape (/t/%) must degrade, not throw through render
  catch { return null; }
  return id ? { treeId: id } : null;
}

// Returns a { Component, props, inRoom } descriptor, or null to let the next product answer. `inRoom` mounts a roadmap,
// a share link or the demo inside the room's chrome on its own URL: the Shell is their way home and their Sign in.
function render({ hash, pathname, search }) {
  // The hash wins over the /t/:id path when it names an app destination.
  const pathShare = pathTarget(pathname);
  if (pathShare && !hash.startsWith('#/')) {
    return { Component: SkillTreeApp, props: { treeId: pathShare.treeId, birth: false, start: false, demo: false }, inRoom: true };
  }

  if (hash.startsWith('#/browse')) return { Component: BrowsePage, props: {} };
  // The person's roadmaps, where a deletion of the open one lands.
  if (hash.split('?')[0] === YOUR_ROADMAPS) return { Component: YourRoadmaps, props: {}, inRoom: true };

  const isApp = hash.startsWith('#/app') || hash.startsWith('#/t/') || hash.startsWith('#/demo')
    || new URLSearchParams(search).has('view');
  if (!isApp) return null;

  const target = appTarget(hash);
  return { Component: SkillTreeApp, props: { treeId: target.treeId, birth: target.birth, start: target.start, demo: target.demo }, inRoom: true };
}

// Explicit sign-out, account replacement and account closure take what the browser kept of every roadmap but the
// anonymous ones, Keep or Discard: the engine's Keep or Discard decides what is unsent, a Discard takes the old stores its
// question named, and the rest of the old stores are the carry-over's to empty once carried (INV-4). A session lapse never
// calls this hook.
async function forgetDevice({ previous = null, next, navigation }, engine) {
  // Sweep BEFORE confirming the arriving owner, or unstamped rows of the old device index are attributed to them.
  await (await accountChange()).forgetReplicaRoom({ engine, previous });
  confirmDeviceOwner(next ?? null);
  if (typeof window === 'undefined' || !readNavigation().hash.startsWith('#/app/')) return;
  if (navigation) navigation.navigate('#/app', { replace: true });
  else replaceLocation('#/app');
}

export const roadmapRoutes = {
  id: 'roadmap',
  // The session keeps the one list of what cannot land beside the step draft, and roadmap words the shell's sign-in and
  // sign-out questions. `modules` names what the session may load on every page, so the boot preloads its copy
  // (scripts/appBoot.js).
  session: {
    Provider: RoadmapSession, Notice: StepDraftNotice, invalidateAccount: invalidateStepDraftSession,
    modules: ['src/products/roadmap/RoadmapSession.jsx', 'src/products/roadmap/step/StepDraftProvider.jsx'],
  },
  rails: roadmapRails(),
  sync: {
    rewriteDeviceValue,
    renameDeviceKey,
    mergeDeviceRow,
    adoptionAnswer: async (engine, due) => (await accountChange()).adoptionAnswer(engine, due),
    signInWords: async (engine, due) => (await accountChange()).signInWords(engine, due),
    signOutWords: async (engine, question) => (await accountChange()).signOutWords(engine, question),
    // Coach as the seat changes (Coach engine §5, Roadmap Coach §11): a turn the device marks ends as a sign-out begins,
    // the turn this page runs ends before any seat changes, and a finished sign-out takes the turns' marks and the pictures
    // Coach kept on the account's replica.
    signOutBegins: (engine) => (coachKeeps(engine, ['runningTurn:']) ? roadmapCoach().then((coach) => coach.coachSignOutBegins(engine)) : null),
    signOutForgets: (engine) => (coachKeeps(engine, ['runningTurn:', 'picture:']) ? roadmapCoach().then((coach) => coach.coachRowsToForget(engine)) : null),
    seatWillChange: (engine) => (coachKeeps(engine, ['runningTurn:']) ? roadmapCoach().then((coach) => coach.coachSeatWillChange(engine)) : null),
  },
  label: t('roadmap.product.name'),
  switchHash: '#/app',
  home,
  landingAfterSignIn,
  render,
  forgetDevice,
  preloadApp: importSkillTreeApp,
  // Roadmap's one section of Settings, its rail mark and its export. The export reads the device's trees, so the section
  // runs signed out too.
  settingsSections: { section: RoadmapSettingsSection, icon: Route, exports: true, signedOut: true },
  landing: {
    head: roadmapLandingHead,
    href: '/roadmap',
    page: () => import('./marketing/landingPage.js').then((m) => m.roadmapLandingPage),
    tagline: t('roadmap.product.tagline'),
    // What the brand root shows of roadmap: its row among the three tools and its section.
    root: {
      kind: t('roadmap.root.kind'),
      line: t('roadmap.root.line'),
      link: { href: '#/app/start', label: t('roadmap.root.link'), to: 'room' },
      title: t('roadmap.root.title', { break: createElement('br') }),
      paragraph: t('roadmap.root.paragraph'),
      features: [
        { title: t('roadmap.root.unlockTitle'), text: t('roadmap.root.unlockText') },
        { title: t('roadmap.root.noAccountTitle'), text: t('roadmap.root.noAccountText') },
        { title: t('roadmap.root.shareTitle'), text: t('roadmap.root.shareText') },
      ],
      picture: frontPicture,
    },
  },
  shell: {
    room: '/app/roadmap',
    // The module the boot preloads this room from (scripts/appBoot.js), checked by test/shell-boundaries.
    module: 'src/products/roadmap/index.js',
    scope: { theme: null, brand: 'roadmap' },
    // Share links and the demo land here signed out, and the Shell is their Sign in.
    signInSeat: true,
    status: 'open',
    landingHref: '/roadmap',
    HomeCard,
  },
};
