// Settings: one page, a section each for the account, every product and the account's AI tools, then Danger, with a rail
// (a jump menu on a phone) to move through it. Signed in it is the account's; signed out it opens on the browser's own
// copy, with the products' sections that run on it and a way to sign in; a lapsed session's page, signed out over a copy
// that is still the account's, holds the way to sign in alone. An address that names a section (/app/settings#roadmap)
// lands on it. The page's one verb, Send feedback, sits in the shell's head.

import React, { Suspense, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { MessageSquare, Plug, TriangleAlert, User } from 'lucide-react';
import { track } from '../../telemetry/beacon.js';
import { useEscapeBack } from '../account/AccountChrome.jsx';
import { FeedbackDialog } from '../feedback/FeedbackDialog.jsx';
import { readNavigation } from '../navigation.js';
import { PRODUCTS } from '../products.js';
import { registerRoomActions } from '../roomActions.jsx';
import { AccountSection } from './AccountSection.jsx';
import { AiSection } from './AiSection.jsx';
import { DangerSection } from './DangerSection.jsx';
import { JumpMenu, SectionRail } from './SectionNav.jsx';
import { useSettingsSeat } from './Section.jsx';
import { t } from '../i18n/settings/index.js';

export function SettingsPage() {
  const seat = useSettingsSeat();
  const products = seat === 'signed-in' ? PRODUCTS.filter((product) => product.settingsSections)
    : seat === 'browsers-own' ? PRODUCTS.filter((product) => product.settingsSections?.signedOut) : [];
  const sections = seat === 'loading' ? [] : [
    { id: 'account', label: t('shell.account.label'), icon: User },
    ...products.map((product) => ({ id: product.id, label: product.label, icon: product.settingsSections.icon })),
    ...(seat === 'signed-in' ? [
      { id: 'ai', label: t('shell.settings.ai'), icon: Plug },
      { id: 'danger', label: t('shell.settings.danger'), icon: TriangleAlert, danger: true },
    ] : []),
  ];
  const [current, jump] = useSectionInView(sections.map((section) => section.id));
  const [asking, setAsking] = useState(false);
  useEscapeBack();
  useAnchorLanding();
  useFeedbackVerb(seat === 'signed-in', asking, () => {
    setAsking(true);
    track('settings_opened', { what: 'feedback' });
  });

  return (
    <div className="wm-settings" style={{ flex: '1 0 auto' }}>
      {sections.length > 0 && <SectionRail sections={sections} current={current} onJump={jump} />}
      <div className="wm-settings-main">
        <h1 className="wm-settings-title">{t('shell.account.settings')}</h1>
        {seat !== 'loading' && <AccountSection seat={seat} />}
        {products.map(({ id, label, settingsSections: { section: ProductSection } }) => (
          <Suspense key={id} fallback={null}><ProductSection id={id} title={label} /></Suspense>
        ))}
        {seat === 'signed-in' && <>
          <AiSection />
          <DangerSection />
        </>}
      </div>
      {sections.length > 0 && <JumpMenu sections={sections} current={current} onJump={jump} />}
      {/* The dialog stands in the document: the room's layout containment would hold it to the room's scrolled top. */}
      {asking && createPortal(<FeedbackDialog open askEmail={false} onClose={() => setAsking(false)} />, document.body)}
    </div>
  );
}

export default SettingsPage;

// The section in view is the last whose top has passed a line near the top of the screen, or the last of all once the page
// is scrolled to its end, where a short last section never reaches the line. A jump scrolls to its section and hands it the
// focus, and the page reads which is in view as the scroll goes.
const IN_VIEW_LINE = 120;

function useSectionInView(ids) {
  const [current, setCurrent] = useState(ids[0] ?? null);
  const key = ids.join(' ');
  useEffect(() => {
    let frame = 0;
    const read = (scroller) => {
      const atEnd = scroller && scroller.scrollHeight > scroller.clientHeight + 2
        && scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 2;
      const passed = ids.filter((id) => (document.getElementById(id)?.getBoundingClientRect().top ?? Infinity) <= IN_VIEW_LINE);
      setCurrent(atEnd ? ids.at(-1) : passed.at(-1) ?? ids[0] ?? null);
    };
    const onScroll = (event) => {
      const scroller = event.target === document ? document.scrollingElement : event.target;
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => read(scroller));
    };
    read(null);
    document.addEventListener('scroll', onScroll, { capture: true, passive: true });
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener('scroll', onScroll, { capture: true });
    };
  }, [key]);

  const jump = (id, door) => {
    const section = document.getElementById(id);
    if (!section) return;
    track('settings_jump', { section: id, door });
    const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    section.scrollIntoView({ block: 'start', behavior: reduced ? 'auto' : 'smooth' });
    section.querySelector('h2')?.focus({ preventScroll: true });
    setCurrent(id);
  };
  return [current, jump];
}

// The page opened on a section (`/app/settings#roadmap`, the roadmap ⋯ door) brings it into view as soon as it has drawn,
// and keeps it there while the sections above it draw, for two seconds or until the person scrolls, touches or types.
const LANDING_HOLD_MS = 2000;

function useAnchorLanding() {
  useEffect(() => {
    const id = readNavigation().hash.slice(1);
    if (!id || id.startsWith('/')) return undefined;
    const land = () => document.getElementById(id)?.scrollIntoView({ block: 'start' });
    const drawn = new MutationObserver(land);
    const stop = () => {
      drawn.disconnect();
      clearTimeout(late);
      for (const type of ['wheel', 'touchstart', 'keydown']) window.removeEventListener(type, stop);
    };
    const late = setTimeout(stop, LANDING_HOLD_MS);
    land();
    drawn.observe(document.body, { childList: true, subtree: true });
    for (const type of ['wheel', 'touchstart', 'keydown']) window.addEventListener(type, stop, { passive: true });
    return stop;
  }, []);
}

// Send feedback, the page's verb, leased to the shell's head while the page stands and the account is known; the dialog is
// the one the site's footer opens, without asking a signed-in person for the email the account already holds.
function useFeedbackVerb(on, open, onSelect) {
  const lease = useRef(null);
  const select = useRef(onSelect);
  select.current = onSelect;
  useEffect(() => {
    if (!on) return undefined;
    lease.current = registerRoomActions();
    return () => {
      lease.current.release();
      lease.current = null;
    };
  }, [on]);
  useEffect(() => {
    lease.current?.publish([{ id: 'feedback', label: t('shell.feedback.title'), icon: MessageSquare, popup: 'dialog',
      expanded: open, onSelect: () => select.current() }]);
  }, [on, open]);
}
