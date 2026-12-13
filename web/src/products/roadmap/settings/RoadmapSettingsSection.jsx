// Roadmap's section of Settings: the weekly reminder where the server can send one, and the export of every roadmap the
// room reads, signed out the browser's own. The purpose line names only the rows the section draws.

import React, { useEffect, useId, useState } from 'react';
import { Button, Switch } from '../../../design-system';
import { Group, Note, Row, Section, useSettingsSeat } from '../../../shell/settings/Section.jsx';
import { writeFailure } from '../../../shell/settings/writeFailure.js';
import { useSyncSession } from '../../../platform/sync/react.js';
import { track } from '../../../telemetry/beacon.js';
import {
  browserTimezone, describeSchedule, fetchReminders, reminderPatch, saveReminders,
} from '../reminders/remindersClient.js';
import { buildExportArchive, exportOutcome, readReplicaRoadmaps, reportExportFailure } from './exportArchive.js';
import { t } from '../i18n/settings/index.js';

export function RoadmapSettingsSection({ id, title }) {
  const signedIn = useSettingsSeat() === 'signed-in';
  // What the server answers signed in, or nothing: a dark server, a signed-out read and a failed one all draw no row.
  const [answered, setAnswered] = useState(null);
  useEffect(() => {
    if (!signedIn) return undefined;
    let alive = true;
    fetchReminders().then((next) => { if (alive) setAnswered(next); });
    return () => { alive = false; };
  }, [signedIn]);
  const reminders = signedIn ? answered : null;
  const remind = Boolean(reminders?.armed);
  return (
    <Section id={id} title={title} purpose={signedIn
      ? t('roadmap.settings.purpose', { rows: remind ? 'reminders' : 'export' })
      : t('roadmap.settings.purposeSignedOut')}>
      <Group>
        {remind && <ReminderRow settings={reminders} onSaved={setAnswered} />}
        <ExportRow />
      </Group>
    </Section>
  );
}

export default RoadmapSettingsSection;

// "Saved" is an acknowledgement, not a state: it clears itself. An enable that cannot name an IANA zone is refused here,
// since the server never marks a person due without one; turning reminders back on is what lifts a suppression, so the
// row reads the server again after it. A save that did not land says whether signing in again or another try mends it.
const SAVED_FOR_MS = 2400;

function ReminderRow({ settings, onSaved }) {
  const label = useId();
  const [phase, setPhase] = useState('idle'); // idle | saving | saved | noTimezone | lapsed | failed
  useEffect(() => {
    if (phase !== 'saved') return undefined;
    const settle = setTimeout(() => setPhase('idle'), SAVED_FOR_MS);
    return () => clearTimeout(settle);
  }, [phase]);

  const toggle = async (next) => {
    if (phase === 'saving') return;
    const patch = reminderPatch(next, browserTimezone());
    if (!patch) {
      track('roadmap_reminder', { outcome: 'no_timezone' });
      setPhase('noTimezone');
      return;
    }
    setPhase('saving');
    const status = await saveReminders(patch);
    if (status < 200 || status >= 300) {
      const outcome = writeFailure('roadmap-reminder-save', status, 'roadmap');
      track('roadmap_reminder', { outcome });
      setPhase(outcome);
      return;
    }
    track('roadmap_reminder', { outcome: next ? 'on' : 'off' });
    const kept = { ...settings, enabled: next, timezone: patch.timezone ?? settings.timezone };
    onSaved(settings.suppressed ? (await fetchReminders()) ?? kept : kept);
    setPhase('saved');
  };

  const note = {
    saving: <Note tone="saving">{t('roadmap.reminders.saving')}</Note>,
    saved: <Note tone="saved">{t('roadmap.reminders.saved')}</Note>,
    noTimezone: <Note tone="failed">{t('roadmap.reminders.noTimezone')}</Note>,
    lapsed: <Note tone="failed">{t('roadmap.reminders.lapsed')}</Note>,
    failed: <Note tone="failed">{t('roadmap.reminders.saveFailed')}</Note>,
  }[phase] ?? null;

  if (settings.suppressed) {
    return <Row label={t('roadmap.reminders.weekly')} note={note}
      description={<>
        <span>{t('roadmap.reminders.suppressedTitle')}</span>
        <span>{t('roadmap.reminders.suppressedWhy')}</span>
        <span>{t('roadmap.reminders.suppressedSignIn')}</span>
        <span>{t('roadmap.reminders.suppressedNoRetry')}</span>
      </>}
      control={<Button variant="secondary" size="sm" disabled={phase === 'saving'} onClick={() => toggle(true)}>{t('roadmap.reminders.turnBackOn')}</Button>} />;
  }
  return <Row label={t('roadmap.reminders.weekly')} labelId={label} note={note}
    description={<>
      <span>{t('roadmap.reminders.line', { schedule: describeSchedule(settings) })}</span>
      <span>{t('roadmap.reminders.privacy')}</span>
      {settings.enabled && settings.timezone && <span>{t('roadmap.reminders.sendingOn', { timezone: settings.timezone })}</span>}
    </>}
    control={<Switch labelledBy={label} checked={settings.enabled} onChange={toggle} />} />;
}

function exportedLine(count, total) {
  if (total === 0) return t('roadmap.export.nothing');
  if (count < total) return t('roadmap.export.partial', { count, total });
  return t('roadmap.export.done', { count });
}

function ExportRow() {
  const session = useSyncSession('roadmap');
  const [phase, setPhase] = useState('idle'); // idle | working | done | failed
  const [line, setLine] = useState('');

  const runExport = async () => {
    setPhase('working');
    setLine('');
    try {
      const archive = await buildExportArchive(() => readReplicaRoadmaps({ session }));
      const outcome = exportOutcome(archive);
      track('roadmap_export', { outcome, door: 'settings' });
      const failed = outcome === 'failed' || outcome === 'unopened';
      setPhase(outcome === 'done' ? 'done' : 'failed');
      setLine(failed ? t('roadmap.export.failed') : exportedLine(archive.count, archive.total));
    } catch (error) {
      reportExportFailure('roadmap-export', error);
      track('roadmap_export', { outcome: 'failed', door: 'settings' });
      setPhase('failed');
      setLine(t('roadmap.export.failed'));
    }
  };

  return <Row label={t('roadmap.export.label')} description={t('roadmap.export.detail')}
    note={line && <Note tone={phase === 'done' ? 'saved' : 'failed'}>{line}</Note>}
    control={<Button variant="secondary" size="sm" disabled={phase === 'working'} onClick={runExport}>
      {phase === 'working' ? t('roadmap.export.preparing') : t('roadmap.export.action')}
    </Button>} />;
}
