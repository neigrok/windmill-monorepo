// The static MCP bearers this account has minted; revoking stops a key immediately.

import React, { useEffect, useState } from 'react';
import { Button } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { listMcpKeys, revokeMcpKey } from '../auth/McpKeyClient.js';
import { McpKeyPanel } from '../connect/McpKeyPanel.jsx';
import { RowConfirm, Section, styles, useSettingsToast } from './Section.jsx';
import { reportWriteFailure } from './reportWriteFailure.js';
import { mcpKeyMeta } from './format.js';
import { t } from '../i18n/settings/index.js';

export function ApiKeysSection() {
  const [keys, setKeys] = useState(null); // null while loading
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0); // bump to re-run the load
  const [confirming, setConfirming] = useState(null); // key id mid-confirm
  const [creating, setCreating] = useState(false);
  const say = useSettingsToast();

  useEffect(() => {
    let alive = true;
    listMcpKeys()
      .then((rows) => { if (alive) setKeys(rows); })
      .catch(() => { if (alive) { setKeys([]); setFailed(true); } });
    return () => { alive = false; };
  }, [attempt]);

  const retry = () => { setKeys(null); setFailed(false); setAttempt((n) => n + 1); };
  const reload = () => setAttempt((n) => n + 1);

  const revoke = async (key) => {
    setConfirming(null);
    try {
      await revokeMcpKey(key.id);
      track('api_key_revoke', { outcome: 'revoked' });
      setKeys((rows) => rows.filter((row) => row.id !== key.id));
      say(key.name ? t('shell.apiKeys.revokedNamed', { name: key.name }) : t('shell.apiKeys.revoked'));
    } catch (error) {
      track('api_key_revoke', { outcome: 'failed' });
      reportWriteFailure('account-key-revoke', error);
      say(key.name ? t('shell.apiKeys.revokeFailedNamed', { name: key.name }) : t('shell.apiKeys.revokeFailed'));
    }
  };

  return (
    <Section title={t('shell.apiKeys.title')}>
      {keys === null && <p style={styles.calmLine}>{t('shell.apiKeys.loading')}</p>}

      {keys !== null && keys.length === 0 && (
        <p style={styles.calmLine}>
          {failed
            ? t('shell.apiKeys.loadFailed', { retry: <button type="button" onClick={retry} style={retryButton}>{t('shell.common.tryAgain')}</button> })
            : t('shell.apiKeys.empty')}
        </p>
      )}

      {keys?.map((key) => (
        <div key={key.id} style={styles.confirmableRow}>
          <div style={styles.rowMain}>
            <div style={styles.primaryText}>{key.name || t('shell.apiKeys.unnamed')}</div>
            <div style={styles.metaText}>{mcpKeyMeta(key)}</div>
          </div>
          {confirming === key.id ? (
            <RowConfirm warning={t('shell.apiKeys.revokeWarning')} act={t('shell.apiKeys.revoke')}
              onConfirm={() => revoke(key)} onCancel={() => setConfirming(null)} />
          ) : (
            <Button variant="ghost" size="sm" onClick={() => setConfirming(key.id)}>{t('shell.apiKeys.revoke')}</Button>
          )}
        </div>
      ))}

      {creating ? (
        <div style={{ marginTop: 12 }}>
          <McpKeyPanel door="settings" signedIn onRequireSignIn={() => window.location.reload()} onMinted={reload} compact />
          <div style={{ marginTop: 10 }}>
            <Button variant="ghost" size="sm" onClick={() => setCreating(false)}>{t('shell.common.close')}</Button>
          </div>
        </div>
      ) : (
        <button type="button" style={styles.dashedRow} onClick={() => setCreating(true)}>{t('shell.apiKeys.create')}</button>
      )}
    </Section>
  );
}

export default ApiKeysSection;

const retryButton = {
  background: 'none', border: 'none', padding: 0, font: 'inherit',
  color: 'var(--text-secondary)', cursor: 'pointer',
  textDecoration: 'underline', textUnderlineOffset: '2px',
};
