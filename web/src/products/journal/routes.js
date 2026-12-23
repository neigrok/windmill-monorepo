// The journal's route table. A position is a URL: #/journal is today, #/journal/<iso> is that day —
// except on an entry an in-canvas hop stamped, which opens on today (openPosition.js).

import { createElement, lazy } from 'react';
import { BookOpen } from 'lucide-react';
import { journalLandingHead } from './marketing/landingHead.js';
import { pageEditor } from './editor.js';
import { pagesOf, writtenPages } from './pages.js';
import { frontPicture } from './marketing/frontPicture.js';
import { TalkStanding } from './talk/standing.js';
import { JOURNAL_RAILS } from './rails.js';
import { t } from './i18n/entry/index.js';

// The room, once a page asks for it. Talk comes with it, so a take runs only in a page that asked.
let room = null;
const importJournalApp = () => (room ??= import('./JournalApp.jsx')).then((m) => ({ default: m.JournalApp }));
const JournalApp = lazy(importJournalApp);
const HomeCard = lazy(() => import('./HomeCard.jsx').then((m) => ({ default: m.HomeCard })));
// Lazy like everything on the registry: a top-level .jsx import would stop plain Node reading it. The
// chrome renders it behind its own Suspense boundary, because a fallback may not itself suspend.
const CanvasGhost = lazy(() => import('./CanvasGhost.jsx').then((m) => ({ default: m.CanvasGhost })));

// Registered here so the neutral settings page composes it without naming the journal.
const JournalSettingsSection = lazy(() => import('./settings/JournalSettingsSection.jsx').then((m) => ({ default: m.JournalSettingsSection })));

function home() {
  return '#/journal';
}

function landingAfterSignIn() {
  return home();
}

function render({ hash }) {
  if (hash.startsWith('#/journal')) return { Component: JournalApp, props: { hash } };
  return null;
}

export const journalRoutes = {
  id: 'journal',
  label: t('journal.product.name'),
  switchHash: '#/journal',
  home,
  landingAfterSignIn,
  render,
  preloadApp: importJournalApp,
  rails: JOURNAL_RAILS,
  // How the journal rides the browser engine; the shell composes every product's hooks into it.
  sync: {
    // What this tab has typed, whatever room it is in, is saved as a sign-out begins, so its question counts it.
    signOutBegins: (engine) => pageEditor(engine).settle(),
    // It is saved under the seat it was typed under, and a take Talk runs in this page ends there, before the seat changes. A
    // page that never asked for the room runs no take and loads no Talk.
    seatWillChange: async (engine) => {
      await pageEditor(engine).settle();
      if (room === null) return;
      const { talkSeatWillChange } = await import('./talk/driver.js');
      await talkSeatWillChange(engine);
    },
    // A journal without a written page joins an account unasked (engine A.3).
    adoptionAnswer: (engine) => (writtenPages(pagesOf(engine)).length > 0 ? null : 'add'),
    // The work a sign-in question counts from before sign-in: the journal's pages, which a day answered without words is none of.
    adoptionCount: (engine) => writtenPages(pagesOf(engine)).length,
    signedOutWork: {
      type: 'page',
      counted: (count) => t('journal.signedOutWork.counted', { count }),
      many: t('journal.signedOutWork.many'),
    },
  },
  // The journal's one section of Settings, its rail mark and its export, which reads the replica: the browser's own pages
  // signed out.
  settingsSections: { section: JournalSettingsSection, icon: BookOpen, exports: true, signedOut: true },
  // Talk's standing goes with the account it was read for, at every account change (D-7).
  forgetDevice: () => new TalkStanding().forget(),
  landing: {
    head: journalLandingHead,
    href: '/journal',
    page: () => import('./marketing/landingPage.js').then((m) => m.journalLandingPage),
    tagline: t('journal.product.tagline'),
    // What the brand root shows of the journal: its row among the three tools and its section.
    root: {
      kind: t('journal.root.kind'),
      line: t('journal.root.line'),
      link: { href: home(), label: t('journal.root.link'), to: 'room' },
      title: t('journal.root.title', { break: createElement('br') }),
      paragraph: t('journal.root.paragraph'),
      features: [
        { title: t('journal.root.searchTitle'), text: t('journal.root.searchText') },
        { title: t('journal.root.pageTitle'), text: t('journal.root.pageText') },
        { title: t('journal.root.gradedTitle'), text: t('journal.root.gradedText') },
      ],
      picture: frontPicture,
    },
  },
  shell: {
    room: '/app/journal',
    // The module the boot preloads this room from (scripts/appBoot.js); checked by test/shell-boundaries.
    module: 'src/products/journal/JournalApp.jsx',
    // No pinned theme: journal follows the app's appearance.
    scope: { brand: 'journal' },
    status: 'open',
    landingHref: '/journal',
    HomeCard,
    Ghost: CanvasGhost,
  },
};
