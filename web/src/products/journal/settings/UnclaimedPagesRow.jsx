// Unsent pages this browser kept before the engine that it could not attribute, waiting in its storage (carry.js) until a
// sign-out forgets them. The row stands on both seats: restoring them into a journal takes an account, so signed out it
// says to sign in for that, and Discard deletes them from the browser on either. This surface may say the day and the
// length, never the words.

import React, { useState } from 'react';
import { Button } from '../../../design-system';
import { Note, Row } from '../../../shell/settings/Section.jsx';
import { useSyncSession } from '../../../platform/sync/react.js';
import { dropUnclaimedPages, restoreUnclaimedPages, unclaimedPages } from '../carry.js';
import { t } from '../i18n/settings/index.js';

function wordCount(body) {
  return body.trim() ? body.trim().split(/\s+/).length : 0;
}

export function UnclaimedPagesRow({ account }) {
  const session = useSyncSession('journal');
  const [waiting, setWaiting] = useState(() => unclaimedPages());
  const [phase, setPhase] = useState('idle'); // idle | working | done | error
  const [note, setNote] = useState('');

  if (!waiting.length && !note) return null;

  const restore = async () => {
    setPhase('working');
    try {
      const taken = await restoreUnclaimedPages(account, { engine: session.engine });
      setWaiting([]);
      setPhase('done');
      setNote(taken ? t('journal.settings.restored', { count: taken }) : t('journal.settings.noLongerWaiting'));
    } catch {
      setPhase('error');
      setNote(t('journal.settings.restoreFailed'));
    }
  };

  const discard = () => {
    setPhase('working');
    try {
      dropUnclaimedPages(waiting.map((page) => page.key));
      setWaiting([]);
      setPhase('done');
      setNote(t('journal.settings.discarded'));
    } catch {
      setPhase('error');
      setNote(t('journal.settings.discardFailed'));
    }
  };

  const outcome = note && <Note tone={phase === 'error' ? 'failed' : 'saved'}>{note}</Note>;
  if (!waiting.length) return <Row label={t('journal.settings.unsentTitle')} note={outcome} />;
  return (
    <Row label={t('journal.settings.unsentTitle')} note={outcome}
      description={<>
        <span>{t('journal.settings.unsentBody', { count: waiting.length })}</span>
        <ul className="wm-settings-list">
          {waiting.map((page) => <li key={page.key}>{t('journal.settings.unsentPage', { day: page.day, count: wordCount(page.body) })}</li>)}
        </ul>
        {!account && <span>{t('journal.settings.signInToRestore')}</span>}
      </>}
      control={<>
        <Button variant="secondary" size="sm" disabled={!account || phase === 'working'} onClick={restore}>
          {phase === 'working' ? t('journal.settings.restoring') : t('journal.settings.restore')}
        </Button>
        <Button variant="ghost" size="sm" disabled={phase === 'working'} onClick={discard}>{t('journal.settings.discard')}</Button>
      </>} />
  );
}

export default UnclaimedPagesRow;
