// Connect AI tools: the setup page for the AI tools that reach the account through MCP. One row per client with its one
// action (copy the address or the command, or install where the client takes a link) and its steps, which open in place;
// the client last opened is kept in the address (/app/connect#claude), and an address that names one opens it. Then a key
// for a tool that cannot sign in, what to try when a tool does not connect, three things to ask, and the way to Settings,
// which lists the connected tools and keys and revokes them. Signed out every row and step stands and Copy works, since
// the address is public; the page says to sign in first, and a key asked for is created once the person has signed in.

import React, { useEffect, useId, useState } from 'react';
import { ChevronDown, ChevronUp, ExternalLink, KeyRound, LifeBuoy, LogIn } from 'lucide-react';
import { Button, useMediaQuery } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { BackLink, useEscapeBack } from '../account/AccountChrome.jsx';
import { useAuth } from '../auth/AuthProvider.jsx';
import { listGrants } from '../auth/OAuthClient.js';
import { useSignInDoor } from '../auth/SignInDoor.jsx';
import { readNavigation, replaceLocation } from '../navigation.js';
import { relativeTime } from '../settings/format.js';
import { CLIENTS, clientOfGrant } from './clients.js';
import { CodeBlock, CopyButton, CopyCard } from './Copy.jsx';
import { KeyCreate } from './KeyCreate.jsx';
import { t } from '../i18n/index.js';
import './connect.css';

const PROMPTS = [t('shell.connect.ask.roadmap'), t('shell.connect.ask.log'), t('shell.connect.ask.plan')];

export function ConnectPage() {
  const { user, status } = useAuth();
  const signedIn = status === 'signed-in' && Boolean(user);
  const openSignInDoor = useSignInDoor();
  const compact = useMediaQuery('(max-width: 743px)');
  const connections = useConnections(signedIn);
  const [open, toggle] = useOpenClients();
  useEscapeBack();

  return (
    <div className="wm-cn" style={{ flex: '1 0 auto' }}>
      <header className="wm-cn-head">
        <BackLink />
        <h1>{t('shell.connect.title')}</h1>
        <p>{t('shell.connect.lede')}</p>
      </header>

      {status !== 'loading' && !signedIn && (
        <div className="wm-cn-group" role="note">
          <div className="wm-cn-row is-note">
            <span className="wm-cn-mark" aria-hidden="true"><LogIn size={16} /></span>
            <span className="wm-cn-text">
              <span className="wm-cn-name">{t('shell.connect.signInFirst')}</span>
              <span className="wm-cn-facts">{t('shell.connect.signInWhy')}</span>
            </span>
            <span className="wm-cn-action"><Button variant="secondary" size="sm" onClick={() => openSignInDoor()}>{t('shell.auth.signIn')}</Button></span>
          </div>
        </div>
      )}

      <ul className="wm-cn-group wm-cn-clients">
        {CLIENTS.map((client) => (
          <ClientRow key={client.id} client={client} connection={connections?.get(client.id) ?? null} compact={compact}
            open={open.has(client.id)} onToggle={() => toggle(client.id)} />
        ))}
      </ul>

      <div className="wm-cn-group">
        <Disclosure mark={KeyRound} label={t('shell.connect.keys.title')} description={t('shell.connect.keys.description')}>
          <KeyCreate door="connect" signedIn={signedIn} onRequireSignIn={openSignInDoor} />
          <a className="wm-cn-link" href="/app/settings#ai">{t('shell.connect.keys.manage')}</a>
        </Disclosure>
        <Disclosure mark={LifeBuoy} label={t('shell.connect.trouble.title')}>
          <Steps list="ul" steps={[
            { phrase: t('shell.connect.trouble.signIn'), detail: t('shell.connect.trouble.signInDetail') },
            { phrase: t('shell.connect.trouble.transport'), detail: t('shell.connect.trouble.transportDetail') },
            { phrase: t('shell.connect.trouble.restart') },
            { phrase: t('shell.connect.trouble.network'), detail: t('shell.connect.trouble.networkDetail') },
          ]} />
        </Disclosure>
      </div>

      <section className="wm-cn-ask" aria-labelledby="connect-ask">
        <h2 id="connect-ask">{t('shell.connect.ask.title')}</h2>
        <div className="wm-cn-prompts">
          {PROMPTS.map((prompt) => <CopyCard key={prompt} text={prompt} onCopied={() => track('connect_copied', { what: 'prompt' })} />)}
        </div>
      </section>

      <p className="wm-cn-cross">
        {t('shell.connect.settingsLine', { settings: <a href="/app/settings#ai">{t('shell.connect.settingsLink')}</a> })}
      </p>
    </div>
  );
}

export default ConnectPage;

// A client's row: its mark, its name and what the account knows of it (connected and when it was last used) or what kind of
// tool it is, its one action, and the disclosure whose steps open under it. The whole head opens it but the action. A
// clipboard that refuses the action's Copy opens the steps, where the same text stands to copy.
function ClientRow({ client, connection, compact, open, onToggle }) {
  const ids = useId();
  const Mark = client.mark;
  return (
    <li id={client.id} className={open ? 'wm-cn-client is-open' : 'wm-cn-client'}>
      <div className="wm-cn-row">
        <span className="wm-cn-mark" aria-hidden="true"><Mark size={16} /></span>
        <span className="wm-cn-text">
          <span id={`${ids}-name`} className="wm-cn-name">{client.name}</span>
          {connection
            ? <span className="wm-cn-facts is-connected"><span className="wm-cn-dot" aria-hidden="true" />
              {connection.lastUsedMs ? t('shell.connect.connectedUsed', { used: relativeTime(connection.lastUsedMs) }) : t('shell.connect.connectedUnused')}</span>
            : <span className="wm-cn-facts">{client.kind}</span>}
        </span>
        <span className="wm-cn-action">
          {client.action.kind === 'install'
            ? <Button variant="secondary" size="sm" href={client.action.href} onClick={() => track('connect_install_opened', { client: client.id })}>
              {t('shell.connect.install')}
            </Button>
            : <CopyButton text={client.action.text} compact={compact}
              label={client.action.what === 'url' ? t('shell.connect.copyUrl') : t('shell.connect.copyCommand')}
              onCopied={() => track('connect_copied', { client: client.id, what: client.action.what })}
              onRefused={() => { if (!open) onToggle(); }} />}
        </span>
        <button type="button" className="wm-cn-toggle" aria-expanded={open} aria-controls={`${ids}-steps`}
          aria-labelledby={`${ids}-name`} onClick={onToggle}>
          {open ? <ChevronUp size={16} aria-hidden="true" /> : <ChevronDown size={16} aria-hidden="true" />}
        </button>
      </div>
      <div id={`${ids}-steps`} className="wm-cn-body" hidden={!open}>
        {open && <>
          {client.blocks.map((block, index) => <StepBlock key={index} client={client} block={block} />)}
          {client.guide && (
            <a className="wm-cn-link" href={client.guide} target="_blank" rel="noopener noreferrer">
              {t('shell.connect.guide', { name: client.name })}<ExternalLink size={14} aria-hidden="true" />
            </a>
          )}
        </>}
      </div>
    </li>
  );
}

function StepBlock({ client, block }) {
  switch (block.kind) {
    case 'steps': return <Steps list="ol" steps={block.steps} />;
    case 'install': return (
      <div className="wm-cn-install">
        <Button variant="primary" size="sm" href={client.action.href} onClick={() => track('connect_install_opened', { client: client.id })}>
          {block.label}
        </Button>
        <span>{block.note}</span>
      </div>
    );
    case 'heading': return <h3 className="wm-cn-subhead">{block.text}</h3>;
    case 'code': return (
      <CodeBlock label={block.label} code={block.text} command={block.command}
        copyLabel={block.what === 'url' ? t('shell.connect.copyUrl') : undefined}
        onCopied={() => track('connect_copied', { client: client.id, what: block.what })} />
    );
    case 'line': return <p className="wm-cn-line">{block.text}</p>;
    default: return null;
  }
}

// Numbered steps, each a phrase in the primary ink and its detail under it; a `ul` where the items are not an order.
function Steps({ list: List, steps }) {
  return (
    <List className="wm-cn-steps">
      {steps.map(({ phrase, detail }) => (
        <li key={phrase}>
          <span className="wm-cn-phrase">{phrase}</span>
          {detail && <span className="wm-cn-detail">{detail}</span>}
        </li>
      ))}
    </List>
  );
}

// A row of the framed group under the clients that opens what it holds in place, saying Show or Hide.
function Disclosure({ mark: Mark, label, description = null, children }) {
  const ids = useId();
  const [open, setOpen] = useState(false);
  return (
    <div className={open ? 'wm-cn-disclosure is-open' : 'wm-cn-disclosure'}>
      <button type="button" className="wm-cn-row is-pressable" aria-expanded={open} aria-controls={`${ids}-body`}
        onClick={() => setOpen((was) => !was)}>
        <span className="wm-cn-mark" aria-hidden="true"><Mark size={16} /></span>
        <span className="wm-cn-text">
          <span className="wm-cn-name">{label}</span>
          {description && <span className="wm-cn-facts">{description}</span>}
        </span>
        <span className="wm-cn-show">
          {open ? t('shell.connect.hide') : t('shell.connect.show')}
          {open ? <ChevronUp size={16} aria-hidden="true" /> : <ChevronDown size={16} aria-hidden="true" />}
        </span>
      </button>
      <div id={`${ids}-body`} className="wm-cn-body" hidden={!open}>{open && children}</div>
    </div>
  );
}

// The account's connected tools by the client each one is, the most recently used where several are: read for a signed-in
// account, and again whenever the window takes the focus, as a person comes back from connecting one. A read that fails
// leaves the rows saying what kind of tool each is; Settings is where a failure to list them is said.
function useConnections(signedIn) {
  const [connections, setConnections] = useState(null);
  useEffect(() => {
    if (!signedIn) {
      setConnections(null);
      return undefined;
    }
    let alive = true;
    const read = () => listGrants().then((grants) => {
      if (!alive) return;
      const byClient = new Map();
      for (const grant of grants) {
        const { id } = clientOfGrant(grant);
        if ((grant.lastUsedMs ?? 0) >= (byClient.get(id)?.lastUsedMs ?? 0)) byClient.set(id, grant);
      }
      setConnections(byClient);
    }).catch(() => {});
    read();
    window.addEventListener('focus', read);
    return () => {
      alive = false;
      window.removeEventListener('focus', read);
    };
  }, [signedIn]);
  return connections;
}

// Which clients stand open. An address that names a client (/app/connect#codex) opens it and brings it into view; opening
// one writes its name into the address, in place, and tells connect_client_opened; closing the one the address names takes
// it out again.
function useOpenClients() {
  const [landed] = useState(() => {
    const id = readNavigation().hash.slice(1);
    return CLIENTS.some((client) => client.id === id) ? id : null;
  });
  const [open, setOpen] = useState(() => new Set(landed ? [landed] : []));
  useEffect(() => { if (landed) document.getElementById(landed)?.scrollIntoView({ block: 'start' }); }, [landed]);

  const toggle = (id) => {
    const opening = !open.has(id);
    setOpen((was) => {
      const next = new Set(was);
      if (opening) next.add(id);
      else next.delete(id);
      return next;
    });
    const { pathname, search, hash } = readNavigation();
    if (opening) {
      track('connect_client_opened', { client: id });
      replaceLocation(`${pathname}${search}#${id}`);
    } else if (hash === `#${id}`) {
      replaceLocation(`${pathname}${search}`);
    }
  };
  return [open, toggle];
}
