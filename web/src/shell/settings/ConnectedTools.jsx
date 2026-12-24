// The tools the account has let in through sign-in (OAuth grants), each by the name it registered with and marked as
// Connect marks it (a plug for any tool Windmill does not know by that name): what each reaches and when it last used it,
// Revoke behind one confirm, and the way to connect another on /app/connect. Revoking a tool never signs a device out.

import React, { useEffect, useState } from 'react';
import { Plug } from 'lucide-react';
import { Button } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { listGrants, revokeGrant } from '../auth/OAuthClient.js';
import { rowsOpened } from '../auth/scopes.js';
import { knownClientOf } from '../connect/knownClients.js';
import { ConfirmDialog } from './ConfirmDialog.jsx';
import { AddRow, Group, GroupLabel, RetryButton, Row } from './Section.jsx';
import { relativeTime } from './format.js';
import { writeFailure } from './writeFailure.js';
import { t } from '../i18n/settings/index.js';
import { FORMAT_LOCALE } from '../../platform/i18n/index.js';

const REACHED = { roadmap: t('shell.scopes.roadmap'), gym: t('shell.scopes.gym') };
const LEVELS = { read: t('shell.scopes.read'), write: t('shell.scopes.write'), delete: t('shell.scopes.delete') };
const LEVEL_LIST = new Intl.ListFormat(FORMAT_LOCALE, { type: 'unit', style: 'short' });

export function ConnectedTools() {
  const [grants, setGrants] = useState(null); // null while loading
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0); // bump to read them again after a failure
  const [asking, setAsking] = useState(null); // the grant Revoke names
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState(null);

  useEffect(() => {
    let alive = true;
    listGrants()
      .then((rows) => { if (alive) setGrants(rows); })
      .catch(() => { if (alive) setFailed(true); });
    return () => { alive = false; };
  }, [attempt]);

  const retry = () => { setFailed(false); setGrants(null); setAttempt((n) => n + 1); };
  const ask = (grant) => {
    setFailure(null);
    setAsking(grant);
    track('settings_confirm', { act: 'tool_revoke', step: 'opened' });
  };
  const cancel = () => {
    track('settings_confirm', { act: 'tool_revoke', step: 'cancelled' });
    setAsking(null);
  };

  const revoke = async (grant) => {
    setBusy(true);
    setFailure(null);
    try {
      await revokeGrant(grant.clientId);
      track('connected_tool_disconnect', { outcome: 'disconnected' });
      setGrants((rows) => rows.filter((row) => row.clientId !== grant.clientId));
      setAsking(null);
    } catch (error) {
      const outcome = writeFailure('account-tool-disconnect', error?.status);
      track('connected_tool_disconnect', { outcome });
      setFailure(outcome === 'lapsed' ? t('shell.settings.lapsed') : t('shell.connectedTools.revokeFailed', { name: grant.name }));
    } finally {
      setBusy(false);
    }
  };

  return <>
    <GroupLabel label={t('shell.connectedTools.title')} count={grants?.length ?? null} />
    <Group>
      {grants === null && (
        <div className="wm-settings-block">
          <span className="wm-settings-line">
            {failed
              ? t('shell.connectedTools.loadFailed', { retry: <RetryButton onClick={retry}>{t('shell.common.tryAgain')}</RetryButton> })
              : t('shell.connectedTools.loading')}
          </span>
        </div>
      )}
      {grants?.length === 0 && <div className="wm-settings-block"><span className="wm-settings-line">{t('shell.connectedTools.empty')}</span></div>}
      {grants?.map((grant) => {
        const scope = reachLine(grant);
        return (
          <Row key={grant.clientId} mark={knownClientOf(grant)?.mark ?? Plug} label={grant.name}
            description={grant.lastUsedMs
              ? t('shell.connectedTools.meta', { scope, used: relativeTime(grant.lastUsedMs) })
              : t('shell.connectedTools.metaUnused', { scope })}
            control={<Button variant="ghost" size="sm" ariaLabel={t('shell.connectedTools.revokeNamed', { name: grant.name })}
              onClick={() => ask(grant)}>{t('shell.common.revoke')}</Button>} />
        );
      })}
      <AddRow href="/app/connect" label={t('shell.connectedTools.connect')} />
    </Group>

    {asking && (
      <ConfirmDialog title={t('shell.connectedTools.confirmTitle', { name: asking.name })} act={t('shell.common.revoke')}
        busyAct={t('shell.common.revoking')} busy={busy} failure={failure} onConfirm={() => revoke(asking)} onCancel={cancel}>
        <p>{t('shell.connectedTools.confirmBody', { name: asking.name })}</p>
      </ConfirmDialog>
    )}
  </>;
}

export default ConnectedTools;

// What a connection opens now, in one line. A tool connected at an address that has closed opens nothing, whatever it holds.
function reachLine({ scope, products }) {
  const opened = rowsOpened(scope).filter(({ product }) => products.includes(product));
  if (opened.length === 0) return t('shell.scopes.nothing');
  return opened
    .map(({ product, levels }) => t('shell.scopes.summary', { product: REACHED[product], levels: LEVEL_LIST.format(levels.map((level) => LEVELS[level])) }))
    .join(' · ');
}
