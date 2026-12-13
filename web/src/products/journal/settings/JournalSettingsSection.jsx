// The journal's section of Settings: the export of the pages the replica this tab draws holds, and the pages this browser
// could not attribute. The section counts what the export would hold as soon as the replica can say: at once signed out,
// where the pages are the browser's own, and on a bound replica once its first pull of the journal ends. With none, it
// offers none; a count that fails is reported once and leaves the export offered, whose press takes the export's own path
// and its line. Its events and Sentry reports go to `track` and `report`.

import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Button } from '../../../design-system';
import { useAuth } from '../../../shell/auth/AuthProvider.jsx';
import { useSyncRecords, useSyncReplica } from '../../../platform/sync/react.js';
import { captureError } from '../../../telemetry/sentry.js';
import { track as trackEvent } from '../../../telemetry/beacon.js';
import { SCOPE } from '../pages.js';
import { buildJournalArchive, exportablePages, reportExportFailure } from './journalExport.js';
import { UnclaimedPagesRow } from './UnclaimedPagesRow.jsx';
import { Group, Note, Row, Section } from '../../../shell/settings/Section.jsx';
import { t } from '../i18n/settings/index.js';

export function JournalSettingsSection({ id, title, track = trackEvent, report = captureError }) {
  const { account } = useAuth();
  const replica = useSyncReplica('journal');
  const records = useSyncRecords('journal', SCOPE);
  const [attempt, setAttempt] = useState({ phase: 'idle' }); // idle | working | done, with its count and file | failed
  const exporting = useRef(false);
  const countReported = useRef(false);
  const engine = replica?.engine ?? null;
  const count = useMemo(() => {
    if (!engine || !records.loaded || !records.firstPullComplete) return { written: null, failure: null };
    try { return { written: exportablePages(engine, records).length, failure: null }; }
    catch (failure) { return { written: null, failure }; }
  }, [engine, records]);
  useEffect(() => {
    if (!count.failure || countReported.current) return;
    countReported.current = true;
    reportExportFailure('count', count.failure, report);
  }, [count, report]);
  // The file holds the browser's own pages where the replica is the anon one; a bound replica's, a lapsed seat's included,
  // are the account's, and the export is told for that replica.
  const browsersOwn = replica ? replica.state === 'anon' : !account;
  const working = attempt.phase === 'working';

  // One export a press: the second click of a double click is no new press, and a click while one runs, before the page
  // draws it, finds it running.
  const runExport = async (event) => {
    if (event?.detail > 1 || exporting.current) return;
    exporting.current = true;
    setAttempt({ phase: 'working' });
    try {
      setAttempt({ phase: 'done', ...(await buildJournalArchive(engine, browsersOwn ? 'signed_out' : 'signed_in', { track, report })) });
    } catch {
      setAttempt({ phase: 'failed' });
    } finally {
      exporting.current = false;
    }
  };

  const nothing = count.written === 0 && !working;
  const note = attempt.phase === 'done' && attempt.count > 0
    ? <Note tone="saved">{t('journal.settings.exported', { count: attempt.count, file: attempt.file })}</Note>
    : attempt.phase === 'failed' ? <Note tone="failed">{t('journal.settings.exportFailed')}</Note> : null;

  return (
    <Section id={id} title={title} purpose={browsersOwn ? t('journal.settings.purposeHere') : t('journal.settings.purpose')}>
      <Group>
        <Row label={t('journal.settings.exportLabel')} note={note}
          description={nothing ? t('journal.settings.nothingToExport') : t('journal.settings.exportNote')}
          control={!nothing && (
            <Button variant="secondary" size="sm" disabled={working} ariaBusy={working} onClick={runExport}>
              {working ? t('journal.settings.preparing') : t('journal.settings.export')}
            </Button>
          )} />
        <UnclaimedPagesRow account={account?.id ?? null} />
      </Group>
    </Section>
  );
}

export default JournalSettingsSection;
