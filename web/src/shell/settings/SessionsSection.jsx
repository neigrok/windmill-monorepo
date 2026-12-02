// Revoking the current session signs this tab out and returns it home.

import React, { useEffect, useState } from 'react';
import { useAuth } from '../auth/AuthProvider.jsx';
import { listSessions, revokeSession, signOutEverywhere } from '../auth/AccountClient.js';
import { Button } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { Section, styles, QuietX } from './Section.jsx';
import { formatUserAgent, relativeTime } from './format.js';
import { reportWriteFailure } from './reportWriteFailure.js';
import { t } from '../i18n/settings/index.js';

export function SessionsSection() {
  const { signOut } = useAuth();
  const [sessions, setSessions] = useState(null); // null while loading
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0); // bump to re-run the load after a failure
  const [unrevoked, setUnrevoked] = useState([]); // ids of the sessions whose last revoke failed

  useEffect(() => {
    let alive = true;
    listSessions()
      .then((rows) => { if (alive) setSessions(rows); })
      .catch(() => { if (alive) { setSessions([]); setFailed(true); } });
    return () => { alive = false; };
  }, [attempt]);

  const retry = () => { setSessions(null); setFailed(false); setAttempt((n) => n + 1); };

  const revoke = async (session) => {
    if (session.current) {
      const signedOut = await signOut();
      track('session_revoke', { session: 'this_device', outcome: signedOut ? 'signed_out' : 'kept' });
      if (signedOut) window.location.hash = '#/';
      return;
    }
    setUnrevoked((ids) => ids.filter((id) => id !== session.id));
    try {
      await revokeSession(session.id);
    } catch (error) {
      // A session already gone is as revoked as one this ended; any other failure keeps its row, which says so.
      if (error?.code !== 'not_found') {
        track('session_revoke', { session: 'other', outcome: 'failed' });
        reportWriteFailure('account-session-revoke', error);
        setUnrevoked((ids) => [...ids, session.id]);
        return;
      }
    }
    track('session_revoke', { session: 'other', outcome: 'revoked' });
    setSessions((rows) => rows.filter((row) => row.id !== session.id));
  };

  const signOutOthers = async () => {
    try {
      await signOutEverywhere();
      track('sign_out_everywhere', { outcome: 'signed_out' });
      setSessions((rows) => rows.filter((row) => row.current));
    } catch (error) {
      track('sign_out_everywhere', { outcome: 'failed' });
      reportWriteFailure('account-sign-out-everywhere', error);
    }
  };

  const others = (sessions ?? []).some((session) => !session.current);

  return (
    <Section title={t('shell.sessions.title')}>
      {sessions === null && <p style={styles.calmLine}>{t('shell.sessions.loading')}</p>}

      {sessions !== null && sessions.length === 0 && (
        <p style={styles.calmLine}>
          {failed
            ? t('shell.sessions.loadFailed', { retry: <button type="button" onClick={retry} style={retryButton}>{t('shell.common.tryAgain')}</button> })
            : t('shell.sessions.empty')}
        </p>
      )}

      {sessions?.map((session) => (
        <div key={session.id} style={styles.row}>
          <div style={styles.rowMain}>
            <div style={styles.primaryText}>{formatUserAgent(session.userAgent)}</div>
            <div style={styles.metaText}>{relativeTime(session.lastSeenMs) || t('shell.sessions.active')}</div>
            {unrevoked.includes(session.id) && <div style={failedLine}>{t('shell.sessions.revokeFailed')}</div>}
          </div>
          {session.current && <span style={styles.tag}>{t('shell.sessions.thisDevice')}</span>}
          <QuietX label={t('shell.sessions.revoke', { device: formatUserAgent(session.userAgent) })} onClick={() => revoke(session)} />
        </div>
      ))}

      {others && (
        <div style={{ marginTop: 12 }}>
          <Button variant="ghost" size="sm" onClick={signOutOthers}>{t('shell.sessions.signOutEverywhere')}</Button>
        </div>
      )}
    </Section>
  );
}

export default SessionsSection;

const failedLine = { ...styles.metaText, color: 'var(--color-danger)' };

const retryButton = {
  background: 'none', border: 'none', padding: 0, font: 'inherit',
  color: 'var(--text-secondary)', cursor: 'pointer',
  textDecoration: 'underline', textUnderlineOffset: '2px',
};
