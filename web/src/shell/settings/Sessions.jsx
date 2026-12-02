// Sessions, as rows of Account that open in place: this browser first, which the account menu's Sign out ends, then the
// others, each signed out on its own or all together, every one asked first. A session the server would not end keeps its
// row and says so on it.

import React, { useEffect, useState } from 'react';
import { Button } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { FORMAT_LOCALE } from '../../platform/i18n/index.js';
import { listSessions, revokeSession, signOutEverywhere } from '../auth/AccountClient.js';
import { ConfirmDialog } from './ConfirmDialog.jsx';
import { Fact, GroupLabel, Note, RetryButton, Row, Value } from './Section.jsx';
import { deviceMark, formatUserAgent, relativeTime } from './format.js';
import { writeFailure } from './writeFailure.js';
import { t } from '../i18n/settings/index.js';

const LIST = new Intl.ListFormat(FORMAT_LOCALE, { type: 'conjunction' });

export function SessionRows() {
  const [sessions, setSessions] = useState(null); // null while loading
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0); // bump to read them again after a failure
  const [open, setOpen] = useState(false);
  const [unrevoked, setUnrevoked] = useState([]); // ids of the sessions whose last sign-out failed
  const [asking, setAsking] = useState(null); // the session one sign-out names, or 'others'
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState(null);

  useEffect(() => {
    let alive = true;
    listSessions()
      .then((rows) => { if (alive) setSessions(rows); })
      .catch(() => { if (alive) setFailed(true); });
    return () => { alive = false; };
  }, [attempt]);

  const here = sessions?.find((session) => session.current) ?? null;
  const others = (sessions ?? []).filter((session) => !session.current);
  const act = asking === 'others' ? 'sign_out_everywhere' : 'session_sign_out';

  const toggle = () => {
    if (!open) track('settings_opened', { what: 'sessions' });
    setOpen(!open);
  };
  const ask = (target) => {
    setFailure(null);
    setAsking(target);
    track('settings_confirm', { act: target === 'others' ? 'sign_out_everywhere' : 'session_sign_out', step: 'opened' });
  };
  const cancel = () => {
    track('settings_confirm', { act, step: 'cancelled' });
    setAsking(null);
  };
  const retry = () => { setFailed(false); setSessions(null); setAttempt((n) => n + 1); };

  const signOutOne = async (session) => {
    setBusy(true);
    setFailure(null);
    setUnrevoked((ids) => ids.filter((id) => id !== session.id));
    try {
      await revokeSession(session.id);
    } catch (error) {
      // A session already gone is as signed out as one this ended. This one's own lapse says so in the confirm; any other
      // failure keeps the row, which says so too.
      if (error?.code !== 'not_found') {
        const outcome = writeFailure('account-session-revoke', error?.status);
        track('session_revoke', { session: 'other', outcome });
        if (outcome === 'failed') setUnrevoked((ids) => [...ids, session.id]);
        setFailure(outcome === 'lapsed' ? t('shell.settings.lapsed') : t('shell.sessions.revokeFailed'));
        setBusy(false);
        return;
      }
    }
    track('session_revoke', { session: 'other', outcome: 'revoked' });
    setSessions((rows) => rows.filter((row) => row.id !== session.id));
    setBusy(false);
    setAsking(null);
  };

  // DELETE /v1/sessions ends every session but this one.
  const signOutOthers = async () => {
    setBusy(true);
    setFailure(null);
    try {
      await signOutEverywhere();
      track('sign_out_everywhere', { outcome: 'signed_out' });
      setSessions((rows) => rows.filter((row) => row.current));
      setUnrevoked([]);
      setAsking(null);
    } catch (error) {
      const outcome = writeFailure('account-sign-out-everywhere', error?.status);
      track('sign_out_everywhere', { outcome });
      setFailure(outcome === 'lapsed' ? t('shell.settings.lapsed') : t('shell.sessions.signOutEverywhereFailed'));
    } finally {
      setBusy(false);
    }
  };

  const summary = sessions === null
    ? (failed ? t('shell.sessions.unavailable') : t('shell.common.checking'))
    : <>
      <span className="wm-settings-wide">{t('shell.sessions.summary', { count: others.length })}</span>
      <span className="wm-settings-narrow">{t('shell.sessions.summaryShort', { count: others.length })}</span>
    </>;

  return <>
    <Row expanded={open} onClick={toggle} label={t('shell.sessions.title')}
      control={<Value chevron={open ? 'up' : 'down'}>{summary}</Value>} />

    {open && sessions === null && (
      <div className="wm-settings-block">
        <span className="wm-settings-line">
          {failed
            ? t('shell.sessions.loadFailed', { retry: <RetryButton onClick={retry}>{t('shell.common.tryAgain')}</RetryButton> })
            : t('shell.sessions.loading')}
        </span>
      </div>
    )}

    {open && here && (
      <Row mark={deviceMark(here.userAgent)} label={formatUserAgent(here.userAgent)} description={t('shell.sessions.activeNow')}
        control={<Fact>{t('shell.sessions.thisBrowser')}</Fact>} />
    )}

    {open && others.length > 0 && (
      <div className="wm-settings-subhead">
        <GroupLabel label={t('shell.sessions.others')} count={others.length} />
        <Button variant="ghost" size="sm" onClick={() => ask('others')}>{t('shell.sessions.signOutEverywhere')}</Button>
      </div>
    )}

    {open && others.map((session) => {
      const device = formatUserAgent(session.userAgent);
      return (
        <Row key={session.id} mark={deviceMark(session.userAgent)} label={device}
          description={relativeTime(session.lastSeenMs) || t('shell.sessions.activeNow')}
          note={unrevoked.includes(session.id) && <Note tone="failed">{t('shell.sessions.revokeFailed')}</Note>}
          control={<Button variant="ghost" size="sm" ariaLabel={t('shell.sessions.signOutNamed', { device })} onClick={() => ask(session)}>
            {t('shell.auth.signOut')}
          </Button>} />
      );
    })}

    {asking && asking !== 'others' && (
      <ConfirmDialog title={t('shell.sessions.confirmOneTitle', { device: formatUserAgent(asking.userAgent) })}
        act={t('shell.auth.signOut')} busyAct={t('shell.sessions.signingOut')} busy={busy} failure={failure}
        onConfirm={() => signOutOne(asking)} onCancel={cancel}>
        <p>{t('shell.sessions.confirmOneBody')}</p>
      </ConfirmDialog>
    )}

    {asking === 'others' && (
      <ConfirmDialog title={t('shell.sessions.confirmAllTitle', { count: others.length })}
        act={t('shell.sessions.signOutCount', { count: others.length })} busyAct={t('shell.sessions.signingOut')} busy={busy}
        failure={failure} onConfirm={signOutOthers} onCancel={cancel}>
        <p>{t('shell.sessions.confirmAllBody', { count: others.length, devices: LIST.format(others.map((session) => formatUserAgent(session.userAgent))) })}</p>
      </ConfirmDialog>
    )}
  </>;
}

export default SessionRows;
