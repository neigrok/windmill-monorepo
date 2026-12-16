// The journal surface — one continuous canvas with on-device search a keystroke away.

import React, { useEffect, useState } from 'react';
import { Search, Bell, CalendarRange } from 'lucide-react';
import { aiServicesOf } from '../../platform/ai-services/aiServices.js';
import { API_BASE } from '../../shell/apiBase.js';
import { ProductSwitcher } from '../../shell/ProductSwitcher.jsx';
import { useAuth } from '../../shell/auth/AuthProvider.jsx';
import { useSignInDoorHost } from '../../shell/auth/SignInDoor.jsx';
import { useAppearance } from '../../shell/useAppearance.js';
import { Canvas } from './Canvas.jsx';
import { TalkBand, TalkTake, TalkTool, useTalk } from './talk/Talk.jsx';
import { SearchOverlay } from './search/SearchOverlay.jsx';
import { NudgePanel } from './NudgePanel.jsx';
import { ZoomView } from './zoom/ZoomView.jsx';
import { EchoMargin } from './echoes/EchoMargin.jsx';
import { EchoLive } from './echoes/PageEchoes.jsx';
import { InkFooter } from './echoes/Ink.jsx';
import { EchoTrail, BackToTonight } from './echoes/EchoTrail.jsx';
import { useEchoes } from './echoes/useEchoes.js';
import { useToday } from './usePages.js';
import { useNudge } from './useNudge.js';
import { openPosition, documentEntry } from './openPosition.js';
import { t } from './i18n/index.js';
import './journal.css';

export function JournalApp({ hash }) {
  const [searchOpen, setSearchOpen] = useState(false);
  const [flyTo, setFlyTo] = useState(null);
  const [nudgeOpen, setNudgeOpen] = useState(false);
  const [zoomOpen, setZoomOpen] = useState(false);
  const { resolved: theme } = useAppearance();
  const lendDoorSkin = useSignInDoorHost();
  const { account: confirmed } = useAuth();
  const account = confirmed?.id ?? null;
  // The clock is the one the canvas turns over on, so a tab left open across midnight cannot leave the
  // echoes reading yesterday.
  const today = useToday();
  // An arrival that lands while the canvas is under something is HELD rather than spent: it kindles
  // on the first frame the canvas is back.
  const covered = searchOpen || zoomOpen || nudgeOpen;
  const echoes = useEchoes({
    today, account, covered, onFly: (target) => setFlyTo({ ...target, at: Date.now() }),
  });
  const nudge = useNudge(account);
  // A dialog over the room ends a take as Stop does; while one runs the rail holds Stop alone, so no other tool opens one.
  const talk = useTalk({ today, covered });

  // The hop mark decides the OPENING position only: the entry is a fact about the document, so this
  // answers the same for every render and every remount, and a hop away from it deep-links as usual.
  const focusDate = openPosition(hash, documentEntry());
  const openPage = echoes.openDay ? echoes.pageOf(echoes.openDay) : null;
  // Which page the panel is DESCRIBING is the hook's answer, not this frame's: the panel, its stamp,
  // its rule and the day row that lights on the canvas all read this one day, so no two of them can
  // ever name a different one. The edge tabs read `marginDay` instead — they are controls answering a
  // press, and feedback lands at once rather than waiting out a fade.
  const shownPage = echoes.shownDay ? echoes.pageOf(echoes.shownDay) : null;

  // The journal opens on the ask whether Echoes may use an AI service while the person has not answered it (36Wc), the page inert
  // under it; leaving the journal takes the ask down unanswered.
  useEffect(() => {
    const leaving = new AbortController();
    aiServicesOf(API_BASE).ask('open-journal', { signal: leaving.signal });
    return () => leaving.abort();
  }, []);

  // ⌘K / Ctrl-K opens search.
  useEffect(() => {
    const onKey = (event) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setSearchOpen(true);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  return (
    <div
      className={'journal-root' + (echoes.marginOpen ? ' has-margin' : '')}
      ref={lendDoorSkin}
      data-theme={theme}
      data-brand="journal"
    >
      <Canvas
        focusDate={focusDate}
        flyTo={flyTo}
        echoes={echoes}
        talk={talk}
      />
      {echoes.marginOpen && <EchoMargin echoes={echoes} page={shownPage} />}
      {!echoes.marginOpen && openPage && <InkFooter echoes={echoes} page={openPage} />}
      <EchoLive arrival={echoes.announce} />
      <EchoTrail echoes={echoes} current={focusDate || echoes.today} />
      <BackToTonight echoes={echoes} />
      <div className="journal-lamp" aria-hidden="true" />
      <div className="journal-tools">
        {!talk.holdsRail && (
          <>
            <button
              type="button"
              className="journal-tool"
              onClick={() => setZoomOpen(true)}
              aria-label={t('journal.app.zoom')}
              title={t('journal.app.zoomTitle')}
            >
              <CalendarRange size={18} strokeWidth={1.9} aria-hidden="true" />
            </button>
            {nudge.armed && (
              <button
                type="button"
                className="journal-tool"
                onClick={() => setNudgeOpen(true)}
                aria-label={t('journal.app.nudges')}
                title={t('journal.app.nudges')}
              >
                <Bell size={18} strokeWidth={1.9} aria-hidden="true" />
              </button>
            )}
            <button
              type="button"
              className="journal-tool journal-search-open"
              onClick={() => setSearchOpen(true)}
              aria-label={t('journal.app.search')}
              title={t('journal.app.searchTitle')}
            >
              <Search size={18} strokeWidth={1.9} aria-hidden="true" />
            </button>
          </>
        )}
        <TalkTool talk={talk} />
      </div>
      <TalkTake talk={talk} />
      <TalkBand talk={talk} today={today} />
      {/* Told which account they read, which is also which device scope they may open. */}
      <SearchOverlay
        open={searchOpen}
        onClose={() => setSearchOpen(false)}
        onSelect={(hit) => { setFlyTo({ ...hit, at: Date.now() }); setSearchOpen(false); }}
        account={account}
      />
      {nudgeOpen && <NudgePanel nudge={nudge} onClose={() => setNudgeOpen(false)} />}
      {zoomOpen && (
        <ZoomView
          onClose={() => setZoomOpen(false)}
          onPick={(date) => { setFlyTo({ day: date, at: Date.now() }); setZoomOpen(false); }}
          account={account}
        />
      )}
      <div className="wm-post wm-post-switch">
        <ProductSwitcher current="journal" />
      </div>
    </div>
  );
}

export default JournalApp;
