// The tools the account has let in through sign-in (OAuth grants): what each reaches and when it last used it, Revoke behind
// one confirm, and the way to connect another on /app/connect. Revoking a tool never signs a device out.

import React, { useEffect, useState } from 'react';
import { Code, MessageCircle, MessageSquare, Plug, Terminal } from 'lucide-react';
import { Button } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { listGrants, revokeGrant } from '../auth/OAuthClient.js';
import { summarizeScope } from '../auth/scopes.js';
import { ConfirmDialog } from './ConfirmDialog.jsx';
import { AddRow, Group, GroupLabel, RetryButton, Row } from './Section.jsx';
import { relativeTime } from './format.js';
import { writeFailure } from './writeFailure.js';
import { t } from '../i18n/settings/index.js';

// A tool's mark, a type glyph by the client the name says it is, never its vendor's logo.
const MARKS = [[/claude code|codex/i, Terminal], [/claude/i, MessageCircle], [/chatgpt|openai/i, MessageSquare], [/cursor|vs ?code|visual studio/i, Code]];
const markOf = (name) => MARKS.find(([pattern]) => pattern.test(name ?? ''))?.[1] ?? Plug;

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
        const scope = summarizeScope(grant.scope);
        return (
          <Row key={grant.clientId} mark={markOf(grant.name)} label={grant.name}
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
