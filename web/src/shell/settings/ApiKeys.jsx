// The personal MCP keys the account has created: each reaches the account's roadmaps and training log through MCP until it
// is revoked, which asks first and stops the key at once. A key is created in place, where the group's add row stood, and
// shown once above the keys, the new one listed first; a list that never came is read again with it. Closing the form or
// the shown key hands the focus back to the add row.

import React, { useEffect, useState } from 'react';
import { KeyRound } from 'lucide-react';
import { Button } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { listMcpKeys, revokeMcpKey } from '../auth/McpKeyClient.js';
import { KeyForm, ShownOnce } from '../connect/KeyCreate.jsx';
import { ConfirmDialog } from './ConfirmDialog.jsx';
import { AddRow, Group, GroupLabel, RetryButton, Row } from './Section.jsx';
import { mcpKeyMeta } from './format.js';
import { writeFailure } from './writeFailure.js';
import { t } from '../i18n/settings/index.js';

export function ApiKeys() {
  const [keys, setKeys] = useState(null); // null while loading
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0); // bump to read them again after a failure
  const [creating, setCreating] = useState(false);
  const [minted, setMinted] = useState(null); // the key shown once, until Done
  const [asking, setAsking] = useState(null); // the key Revoke names
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState(null);
  const [returned, setReturned] = useState(false); // the form or the shown key closed: the add row takes the focus

  useEffect(() => {
    let alive = true;
    listMcpKeys()
      .then((rows) => { if (alive) setKeys(rows); })
      .catch(() => { if (alive) setFailed(true); });
    return () => { alive = false; };
  }, [attempt]);

  const retry = () => { setFailed(false); setKeys(null); setAttempt((n) => n + 1); };
  const openForm = () => {
    setCreating(true);
    setReturned(false);
    track('settings_opened', { what: 'key_form' });
  };
  const created = (key) => {
    setCreating(false);
    setMinted(key);
    if (keys === null) retry();
    else setKeys((rows) => [{ id: key.id, name: key.name, createdMs: key.createdMs, lastUsedMs: null }, ...rows]);
  };
  const closeForm = () => { setCreating(false); setReturned(true); };
  const done = () => { setMinted(null); setReturned(true); };
  const ask = (key) => {
    setFailure(null);
    setAsking(key);
    track('settings_confirm', { act: 'key_revoke', step: 'opened' });
  };
  const cancel = () => {
    track('settings_confirm', { act: 'key_revoke', step: 'cancelled' });
    setAsking(null);
  };

  const revoke = async (key) => {
    setBusy(true);
    setFailure(null);
    try {
      await revokeMcpKey(key.id);
      track('api_key_revoke', { outcome: 'revoked' });
      setKeys((rows) => rows.filter((row) => row.id !== key.id));
      setAsking(null);
    } catch (error) {
      const outcome = writeFailure('account-key-revoke', error?.status);
      track('api_key_revoke', { outcome });
      setFailure(outcome === 'lapsed' ? t('shell.settings.lapsed') : t('shell.apiKeys.revokeFailed', { name: key.name }));
    } finally {
      setBusy(false);
    }
  };

  return <>
    <GroupLabel label={t('shell.apiKeys.title')} count={keys?.length ?? null} />
    <Group>
      {minted && <ShownOnce minted={minted} onDone={done} />}
      {keys === null && (
        <div className="wm-settings-block">
          <span className="wm-settings-line">
            {failed
              ? t('shell.apiKeys.loadFailed', { retry: <RetryButton onClick={retry}>{t('shell.common.tryAgain')}</RetryButton> })
              : t('shell.apiKeys.loading')}
          </span>
        </div>
      )}
      {keys?.length === 0 && !creating && <div className="wm-settings-block"><span className="wm-settings-line">{t('shell.apiKeys.empty')}</span></div>}
      {keys?.map((key) => (
        <Row key={key.id} mark={KeyRound} label={key.name} description={mcpKeyMeta(key)}
          control={<Button variant="ghost" size="sm" ariaLabel={t('shell.apiKeys.revokeNamed', { name: key.name })}
            onClick={() => ask(key)}>{t('shell.common.revoke')}</Button>} />
      ))}
      {creating
        ? <KeyForm door="settings" signedIn autoFocus onRequireSignIn={() => window.location.reload()} onCreated={created} onCancel={closeForm} />
        : !minted && <AddRow label={t('shell.apiKeys.create')} expanded={false} autoFocus={returned} onClick={openForm} />}
    </Group>

    {asking && (
      <ConfirmDialog title={t('shell.apiKeys.confirmTitle', { name: asking.name })} act={t('shell.apiKeys.revokeKey')}
        busyAct={t('shell.common.revoking')} busy={busy} failure={failure} onConfirm={() => revoke(asking)} onCancel={cancel}>
        <p>{t('shell.apiKeys.confirmBody')}</p>
      </ConfirmDialog>
    )}
  </>;
}

export default ApiKeys;
