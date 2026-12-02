// The LLM grants this account has handed out; revoking one never signs a device out.

import React, { useEffect, useState } from 'react';
import { Avatar, Button } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { listGrants, revokeGrant } from '../auth/OAuthClient.js';
import { summarizeScope } from '../auth/scopes.js';
import { RowConfirm, Section, styles, useSettingsToast } from './Section.jsx';
import { reportWriteFailure } from './reportWriteFailure.js';
import { relativeTime, shortDate } from './format.js';
import { t } from '../i18n/settings/index.js';

export function ConnectedToolsSection() {
  const [grants, setGrants] = useState(null); // null while loading
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0); // bump to re-run the load after a failure
  const [confirming, setConfirming] = useState(null); // clientId mid-confirm
  const say = useSettingsToast();

  useEffect(() => {
    let alive = true;
    listGrants()
      .then((rows) => { if (alive) setGrants(rows); })
      .catch(() => { if (alive) { setGrants([]); setFailed(true); } });
    return () => { alive = false; };
  }, [attempt]);

  const retry = () => { setGrants(null); setFailed(false); setAttempt((n) => n + 1); };

  const disconnect = async (grant) => {
    setConfirming(null);
    try {
      await revokeGrant(grant.clientId);
      track('connected_tool_disconnect', { outcome: 'disconnected' });
      setGrants((rows) => rows.filter((row) => row.clientId !== grant.clientId));
      say(t('shell.connectedTools.disconnected', { name: grant.name }));
    } catch (error) {
      track('connected_tool_disconnect', { outcome: 'failed' });
      reportWriteFailure('account-tool-disconnect', error);
      say(t('shell.connectedTools.disconnectFailed', { name: grant.name }));
    }
  };

  return (
    <Section title={t('shell.connectedTools.title')}>
      {grants === null && <p style={styles.calmLine}>{t('shell.connectedTools.loading')}</p>}

      {grants !== null && grants.length === 0 && (
        <p style={styles.calmLine}>
          {failed
            ? t('shell.connectedTools.loadFailed', { retry: <button type="button" onClick={retry} style={retryButton}>{t('shell.common.tryAgain')}</button> })
            : t('shell.connectedTools.empty')}
        </p>
      )}

      {grants?.map((grant) => (
        <div key={grant.clientId} style={styles.confirmableRow}>
          <Avatar name={grant.name} size={30} />
          <div style={styles.rowMain}>
            <div style={styles.primaryText}>{grant.name}</div>
            <div style={styles.metaText}>{summarizeScope(grant.scope)}</div>
            <div style={styles.metaText}>
              {grant.lastUsedMs
                ? t('shell.connectedTools.grantedActive', { granted: shortDate(grant.grantedMs), active: relativeTime(grant.lastUsedMs) })
                : t('shell.connectedTools.granted', { granted: shortDate(grant.grantedMs) })}
            </div>
          </div>
          {confirming === grant.clientId ? (
            <RowConfirm warning={t('shell.connectedTools.disconnectWarning', { name: grant.name })} act={t('shell.connectedTools.disconnect')}
              onConfirm={() => disconnect(grant)} onCancel={() => setConfirming(null)} />
          ) : (
            <Button variant="ghost" size="sm" onClick={() => setConfirming(grant.clientId)}>{t('shell.connectedTools.disconnect')}</Button>
          )}
        </div>
      ))}

      <a href="#/connect" style={styles.dashedRow}>{t('shell.connectedTools.connectAnother')}</a>
    </Section>
  );
}

export default ConnectedToolsSection;

const retryButton = {
  background: 'none', border: 'none', padding: 0, font: 'inherit',
  color: 'var(--text-secondary)', cursor: 'pointer',
  textDecoration: 'underline', textUnderlineOffset: '2px',
};
