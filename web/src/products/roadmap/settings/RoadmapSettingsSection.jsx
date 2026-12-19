// Roadmap's section of Settings: the export of every roadmap the room reads, signed out the browser's own.

import React, { useState } from 'react';
import { Button } from '../../../design-system';
import { Group, Note, Row, Section, useSettingsSeat } from '../../../shell/settings/Section.jsx';
import { useSyncSession } from '../../../platform/sync/react.js';
import { track } from '../../../telemetry/beacon.js';
import { buildExportArchive, exportOutcome, readReplicaRoadmaps, reportExportFailure } from './exportArchive.js';
import { t } from '../i18n/settings/index.js';

export function RoadmapSettingsSection({ id, title }) {
  const signedIn = useSettingsSeat() === 'signed-in';
  return (
    <Section id={id} title={title} purpose={signedIn ? t('roadmap.settings.purpose') : t('roadmap.settings.purposeSignedOut')}>
      <Group>
        <ExportRow />
      </Group>
    </Section>
  );
}

export default RoadmapSettingsSection;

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
