// Creating a personal MCP key, the one flow both account pages run: a form that names the key and says plainly what it
// reaches, then the key shown once, since the server keeps only its hash. `door` is the page it stands on, settings or
// connect. Settings lays the two parts out in its keys group itself; Connect shows them in one place through KeyCreate,
// under what a key reaches.

import React, { useEffect, useId, useRef, useState } from 'react';
import { Button, Input } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { createMcpKey } from '../auth/McpKeyClient.js';
import { writeFailure } from '../settings/writeFailure.js';
import { CodeBlock } from './Copy.jsx';
import { MCP_URL } from './mcpServer.js';
import { t } from '../i18n/settings/index.js';
import './connect.css';

// The form: one name, Create key and, where the page can close it, Cancel, then what a key reaches unless the page says it
// above (`reach`). `autoFocus` puts the focus in the name where the form takes the place of what opened it. Signed out it
// opens the sign-in door instead and creates the key once the person is signed in; a session that lapsed meanwhile does the
// same where the page names a door, else says so. A failure's line scrolls into view.
export function KeyForm({ door, signedIn, autoFocus = false, reach = true, onRequireSignIn = null, onCreated, onCancel = null }) {
  const field = useId();
  const line = useRef(null);
  const waiting = useRef(false); // pressed without a session: the create waits for the sign-in the door was opened for
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState(null);
  useEffect(() => { if (failure) line.current?.scrollIntoView({ block: 'nearest' }); }, [failure]);

  const create = async () => {
    if (busy) return;
    if (!signedIn) {
      waiting.current = true;
      onRequireSignIn?.();
      return;
    }
    waiting.current = false;
    setBusy(true);
    setFailure(null);
    try {
      const key = await createMcpKey(name.trim() || undefined);
      track('api_key_mint', { outcome: 'minted', door });
      onCreated(key);
    } catch (error) {
      const outcome = writeFailure('account-key-mint', error?.status);
      track('api_key_mint', { outcome, door });
      if (outcome === 'lapsed' && onRequireSignIn) {
        waiting.current = true;
        onRequireSignIn();
      } else {
        setFailure(outcome === 'lapsed' ? t('shell.mcpKey.sessionExpired') : t('shell.mcpKey.createFailed'));
      }
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { if (signedIn && waiting.current) create(); }, [signedIn]);

  return (
    <form className="wm-key-form" onSubmit={(event) => { event.preventDefault(); create(); }}>
      <label htmlFor={field}>{t('shell.mcpKey.nameLabel')}</label>
      <div className="wm-key-form-line">
        <span className="wm-key-form-field">
          <Input id={field} autoFocus={autoFocus} value={name} placeholder={t('shell.mcpKey.namePlaceholder')}
            onChange={(event) => { setName(event.target.value); if (failure) setFailure(null); }} />
        </span>
        <Button type="submit" variant="primary" size="sm" ariaBusy={busy}>
          {busy ? t('shell.mcpKey.creating') : t('shell.mcpKey.create')}
        </Button>
        {onCancel && <Button variant="ghost" size="sm" held={busy} onClick={onCancel}>{t('shell.common.cancel')}</Button>}
      </div>
      {failure && <p ref={line} className="wm-key-failed" role="alert">{failure}</p>}
      {reach && <p className="wm-key-line">{t('shell.mcpKey.reach')}</p>}
    </form>
  );
}

// The key, once: the whole header line to copy, where to send it, and Done, which clears the token from the page. It takes
// the focus from the form it replaces, so the first thing read is that it is shown once.
export function ShownOnce({ minted, onDone }) {
  const ids = useId();
  const block = useRef(null);
  useEffect(() => { block.current.focus({ preventScroll: true }); block.current.scrollIntoView({ block: 'nearest' }); }, []);
  return (
    <div ref={block} className="wm-key-shown" role="region" tabIndex={-1} aria-labelledby={`${ids}-once`}>
      <p id={`${ids}-once`} className="wm-key-once">{t('shell.mcpKey.shownOnce')}</p>
      <CodeBlock label={minted.name ? t('shell.mcpKey.headerNamed', { name: minted.name }) : t('shell.mcpKey.header')}
        code={`Authorization: Bearer ${minted.token}`} />
      <p className="wm-key-line">{t('shell.mcpKey.usage', { url: MCP_URL })}</p>
      <div><Button variant="secondary" size="sm" onClick={onDone}>{t('shell.common.done')}</Button></div>
    </div>
  );
}

// What a key reaches and when to use one, then the form, which opens beside what opened it and so keeps the focus; after
// Done the form takes the shown key's place, and its name the focus.
export function KeyCreate({ door, signedIn, onRequireSignIn }) {
  const [minted, setMinted] = useState(null); // { id, name, token, createdMs } until Done
  const [again, setAgain] = useState(false);
  return (
    <div className="wm-key-create">
      <p className="wm-key-line">{t('shell.mcpKey.reach')} {t('shell.mcpKey.withoutSignIn')}</p>
      {minted
        ? <ShownOnce minted={minted} onDone={() => { setMinted(null); setAgain(true); }} />
        : <KeyForm door={door} signedIn={signedIn} autoFocus={again} reach={false} onRequireSignIn={onRequireSignIn} onCreated={setMinted} />}
    </div>
  );
}

export default KeyCreate;
