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
import { MCP_SERVERS } from './mcpServers.js';
import { t } from '../i18n/settings/index.js';
import './connect.css';

const [ROADMAP, GYM] = MCP_SERVERS;

// The form: one name, Create key and, where the page can close it, Cancel, then what a key reaches unless the page says it
// above (`reach`). With `account` the button names the account the key is for. `autoFocus` puts the focus in the name where
// the form takes the place of what opened it. Signed out, Create key opens the sign-in door instead and keeps the name; a
// sign-in through that door hands the button the focus, so one press of the person's own creates the key. Nothing creates
// a key the person did not press for, and a door closed without signing in leaves the form be. A session that lapsed
// meanwhile opens the door the same way where the page names one, else says so; a page that cannot open one (its session
// still answers) makes it a failure. A failure's line scrolls into view.
export function KeyForm({ door, signedIn, account = null, autoFocus = false, reach = true, onRequireSignIn = null, onCreated, onCancel = null }) {
  const field = useId();
  const form = useRef(null);
  const line = useRef(null);
  const waiting = useRef(false); // the door is open for this form's press: its sign-in hands the form the focus
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState(null);
  useEffect(() => { if (failure) line.current?.scrollIntoView({ block: 'nearest' }); }, [failure]);
  useEffect(() => {
    if (!signedIn || !waiting.current) return;
    waiting.current = false;
    form.current?.querySelector('button[type="submit"]')?.focus();
  }, [signedIn]);

  const askSignIn = async () => {
    waiting.current = true;
    const opened = await onRequireSignIn({ onDismissed: () => { waiting.current = false; } });
    if (opened !== false) return;
    waiting.current = false;
    setFailure(t('shell.mcpKey.createFailed'));
  };

  const create = async () => {
    if (busy) return;
    if (!signedIn) {
      if (onRequireSignIn) askSignIn();
      return;
    }
    setBusy(true);
    setFailure(null);
    try {
      const key = await createMcpKey(name.trim() || undefined);
      track('api_key_mint', { outcome: 'minted', door });
      onCreated(key);
    } catch (error) {
      const outcome = writeFailure('account-key-mint', error?.status);
      track('api_key_mint', { outcome, door });
      if (outcome === 'lapsed' && onRequireSignIn) askSignIn();
      else setFailure(outcome === 'lapsed' ? t('shell.mcpKey.sessionExpired') : t('shell.mcpKey.createFailed'));
    } finally {
      setBusy(false);
    }
  };

  const verb = account ? t('shell.mcpKey.createFor', { account }) : t('shell.mcpKey.create');
  return (
    <form ref={form} className="wm-key-form" onSubmit={(event) => { event.preventDefault(); create(); }}>
      <label htmlFor={field}>{t('shell.mcpKey.nameLabel')}</label>
      <div className="wm-key-form-line">
        <span className="wm-key-form-field">
          <Input id={field} autoFocus={autoFocus} value={name} placeholder={t('shell.mcpKey.namePlaceholder')}
            onChange={(event) => { setName(event.target.value); if (failure) setFailure(null); }} />
        </span>
        <Button type="submit" variant="primary" size="sm" ariaBusy={busy}>
          {busy ? t('shell.mcpKey.creating') : verb}
        </Button>
        {onCancel && <Button variant="ghost" size="sm" held={busy} onClick={onCancel}>{t('shell.common.cancel')}</Button>}
      </div>
      {failure && <p ref={line} className="wm-key-failed" role="alert">{failure}</p>}
      {reach && <p className="wm-key-line">{t('shell.mcpKey.reach')}</p>}
    </form>
  );
}

// The key, once: the whole header line to copy, the servers it works at, and Done, which clears the token from the page. It
// takes the focus from the form it replaces, so the first thing read is that it is shown once.
export function ShownOnce({ minted, onDone }) {
  const ids = useId();
  const block = useRef(null);
  useEffect(() => { block.current.focus({ preventScroll: true }); block.current.scrollIntoView({ block: 'nearest' }); }, []);
  return (
    <div ref={block} className="wm-key-shown" role="region" tabIndex={-1} aria-labelledby={`${ids}-once`}>
      <p id={`${ids}-once`} className="wm-key-once">{t('shell.mcpKey.shownOnce')}</p>
      <CodeBlock label={minted.name ? t('shell.mcpKey.headerNamed', { name: minted.name }) : t('shell.mcpKey.header')}
        code={`Authorization: Bearer ${minted.token}`} />
      <p className="wm-key-line">{t('shell.mcpKey.usage', { roadmap: ROADMAP.url, gym: GYM.url })}</p>
      <div><Button variant="secondary" size="sm" onClick={onDone}>{t('shell.common.done')}</Button></div>
    </div>
  );
}

// What a key reaches, how to keep it and when to use one, then the form, which opens beside what opened it and so keeps the
// focus, its button naming the signed-in `account`; after Done the form takes the shown key's place, and its name the
// focus. `onShown` hears that a key stands shown, so the page keeps it in view until Done.
export function KeyCreate({ door, signedIn, account, onRequireSignIn, onShown }) {
  const [minted, setMinted] = useState(null); // { id, name, token, createdMs } until Done
  const [again, setAgain] = useState(false);
  const created = (key) => {
    setMinted(key);
    onShown();
  };
  return (
    <div className="wm-key-create">
      <p className="wm-key-line">{t('shell.mcpKey.reach')} {t('shell.mcpKey.private')} {t('shell.mcpKey.withoutSignIn')}</p>
      {minted
        ? <ShownOnce minted={minted} onDone={() => { setMinted(null); setAgain(true); }} />
        : <KeyForm door={door} signedIn={signedIn} account={signedIn ? account : null} autoFocus={again} reach={false}
          onRequireSignIn={onRequireSignIn} onCreated={created} />}
    </div>
  );
}

export default KeyCreate;
