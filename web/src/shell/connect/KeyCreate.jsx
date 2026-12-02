// Creating a personal MCP key, the one flow both account pages run: a form that names the key and says plainly what it
// reaches, then the key shown once, since the server keeps only its hash. `door` is the page it stands on, settings or
// connect. Settings lays the two parts out in its keys group itself; Connect shows them in one place through KeyCreate.

import React, { useId, useState } from 'react';
import { Button, Input } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { createMcpKey } from '../auth/McpKeyClient.js';
import { reportWriteFailure } from '../settings/reportWriteFailure.js';
import { CodeBlock } from './Copy.jsx';
import { t } from '../i18n/settings/index.js';
import './connect.css';

const MCP_URL = 'https://windmill.works/mcp';

// The form: one name, Create key and, where the page can close it, Cancel. Signed out it opens the sign-in door instead; a
// session that lapsed meanwhile does the same where the page names a door, else says so.
export function KeyForm({ door, signedIn, onRequireSignIn = null, onCreated, onCancel = null }) {
  const field = useId();
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState(null);

  const create = async (event) => {
    event.preventDefault();
    if (busy) return;
    if (!signedIn) { onRequireSignIn?.(); return; }
    setBusy(true);
    setFailure(null);
    try {
      const key = await createMcpKey(name.trim() || undefined);
      track('api_key_mint', { outcome: 'minted', door });
      onCreated(key);
    } catch (error) {
      if (error?.status === 401) {
        track('api_key_mint', { outcome: 'lapsed', door });
        if (onRequireSignIn) onRequireSignIn();
        else setFailure(t('shell.mcpKey.sessionExpired'));
        return;
      }
      track('api_key_mint', { outcome: 'failed', door });
      reportWriteFailure('account-key-mint', error);
      setFailure(t('shell.mcpKey.createFailed'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="wm-key-form" onSubmit={create}>
      <label htmlFor={field}>{t('shell.mcpKey.nameLabel')}</label>
      <div className="wm-key-form-line">
        <span className="wm-key-form-field">
          <Input id={field} autoFocus value={name} placeholder={t('shell.mcpKey.namePlaceholder')}
            onChange={(event) => { setName(event.target.value); if (failure) setFailure(null); }} />
        </span>
        <Button type="submit" variant="primary" size="sm" disabled={busy} ariaBusy={busy}>
          {busy ? t('shell.mcpKey.creating') : t('shell.mcpKey.create')}
        </Button>
        {onCancel && <Button variant="ghost" size="sm" disabled={busy} onClick={onCancel}>{t('shell.common.cancel')}</Button>}
      </div>
      {failure && <p className="wm-key-failed" role="alert">{failure}</p>}
      <p className="wm-key-line">{t('shell.mcpKey.reach')}</p>
    </form>
  );
}

// The key, once: the whole header line to copy, where to send it, and Done, which clears the token from the page.
export function ShownOnce({ minted, onDone }) {
  const ids = useId();
  return (
    <div className="wm-key-shown" role="region" aria-live="polite" aria-labelledby={`${ids}-once`}>
      <p id={`${ids}-once`} className="wm-key-once">{t('shell.mcpKey.shownOnce')}</p>
      <CodeBlock label={minted.name ? t('shell.mcpKey.headerNamed', { name: minted.name }) : t('shell.mcpKey.header')}
        code={`Authorization: Bearer ${minted.token}`} />
      <p className="wm-key-line">{t('shell.mcpKey.usage', { url: MCP_URL })}</p>
      <div><Button variant="secondary" size="sm" onClick={onDone}>{t('shell.common.done')}</Button></div>
    </div>
  );
}

export function KeyCreate({ door, signedIn, onRequireSignIn }) {
  const [minted, setMinted] = useState(null); // { id, name, token, createdMs } until Done
  if (minted) return <ShownOnce minted={minted} onDone={() => setMinted(null)} />;
  return <KeyForm door={door} signedIn={signedIn} onRequireSignIn={onRequireSignIn} onCreated={setMinted} />;
}

export default KeyCreate;
