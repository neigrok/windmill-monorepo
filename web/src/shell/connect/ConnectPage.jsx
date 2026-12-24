// Connect AI tools: the setup page for the AI tools that reach the account through MCP. First which product: Roadmap and
// Gym each answer at a server of their own, and everything under the choice is that server's. One row per client with its
// one action (copy the address or the command, or install where the client takes a link) and its steps, which open in
// place. The product chosen and the client last opened are kept in the address (/app/connect?product=gym#claude), and an
// address that names either opens on it. Then a key for a tool that cannot sign in, what to try when a tool does not
// connect, three things to ask, and the way to Settings, which lists the connected tools and keys and revokes them. Signed
// out every row and step stands and Copy works, since the address is public; the page says to sign in first, and Create key
// opens the sign-in door and waits for a press.

import React, { useEffect, useId, useRef, useState, useSyncExternalStore } from 'react';
import { ChevronDown, ChevronUp, ExternalLink, KeyRound, LifeBuoy, LogIn } from 'lucide-react';
import { Button, SegmentedControl, useMediaQuery } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { BackLink, useEscapeBack } from '../account/AccountChrome.jsx';
import { useAuth } from '../auth/AuthProvider.jsx';
import { listGrants } from '../auth/OAuthClient.js';
import { useSignInDoor } from '../auth/SignInDoor.jsx';
import { readNavigation, replaceLocation, subscribeNavigation } from '../navigation.js';
import { productName } from '../products.js';
import { relativeTime } from '../settings/format.js';
import { clientsFor } from './clients.js';
import { knownClientOf } from './knownClients.js';
import { CodeBlock, CopyButton, CopyCard } from './Copy.jsx';
import { KeyCreate } from './KeyCreate.jsx';
import { MCP_SERVERS } from './mcpServers.js';
import { t } from '../i18n/index.js';
import './connect.css';

const CLIENT_IDS = clientsFor(MCP_SERVERS[0]).map((client) => client.id); // the same for every server

// Three things to ask a tool connected to each product, none of which needs the other.
const PROMPTS = {
  roadmap: [t('shell.connect.ask.roadmapNext'), t('shell.connect.ask.roadmapNew'), t('shell.connect.ask.roadmapSplit')],
  gym: [t('shell.connect.ask.gymLog'), t('shell.connect.ask.gymPlan'), t('shell.connect.ask.gymLast')],
};

export function ConnectPage() {
  const { user, status, refresh } = useAuth();
  const signedIn = status === 'signed-in' && Boolean(user);
  const openSignInDoor = useSignInDoor();
  const compact = useMediaQuery('(max-width: 743px)');
  const [server, choose] = useChosenServer();
  const connections = connectionsTo(server.product, useGrants(signedIn));
  const [open, toggle] = useOpenClients(server.product);
  const [keysOpen, setKeysOpen] = useState(false);
  const [troubleOpen, setTroubleOpen] = useState(false);
  useEscapeBack();

  // The door for the key form. Over a session the server no longer holds, the account is read again first, so the page
  // stands signed out under the door and sees the sign-in made through it; a session that still answers opens no door.
  const requireSignIn = async (options) => {
    if (signedIn && (await refresh?.().catch(() => undefined)) !== null) return false;
    openSignInDoor(options);
    return true;
  };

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

      <ProductChoice server={server} onChoose={choose} />

      {/* Another server's rows are new ones: no Copied, and no text offered by hand, outlives the text it was said of. */}
      <ul key={server.product} className="wm-cn-group wm-cn-clients">
        {clientsFor(server).map((client) => (
          <ClientRow key={client.id} client={client} product={server.product} connection={connections.get(client.id) ?? null}
            compact={compact} open={open.has(client.id)} onToggle={() => toggle(client.id)} />
        ))}
      </ul>

      <div className="wm-cn-group">
        <Disclosure mark={KeyRound} label={t('shell.connect.keys.title')} description={t('shell.connect.keys.description')}
          open={keysOpen} onToggle={() => setKeysOpen((was) => !was)}>
          <KeyCreate door="connect" signedIn={signedIn} account={user?.email ?? null} onRequireSignIn={requireSignIn}
            onShown={() => setKeysOpen(true)} />
          <a className="wm-cn-link" href="/app/settings#ai">{t('shell.connect.keys.manage')}</a>
        </Disclosure>
        <Disclosure mark={LifeBuoy} label={t('shell.connect.trouble.title')} open={troubleOpen} onToggle={() => setTroubleOpen((was) => !was)}>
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
          {PROMPTS[server.product].map((prompt) => (
            <CopyCard key={prompt} text={prompt} name={t('shell.connect.copyPrompt', { prompt })}
              onCopied={() => track('connect_copied', { product: server.product, what: 'prompt' })} />
          ))}
        </div>
      </section>

      <p className="wm-cn-cross">
        {t('shell.connect.settingsLine', { settings: <a href="/app/settings#ai">{t('shell.connect.settingsLink')}</a> })}
      </p>
    </div>
  );
}

export default ConnectPage;

// Which product the page sets up, and that each is connected by itself.
function ProductChoice({ server, onChoose }) {
  const title = useId();
  return (
    <div className="wm-cn-group">
      <div className="wm-cn-row is-note is-choice">
        <span className="wm-cn-text">
          <span id={title} className="wm-cn-name">{t('shell.connect.product.title')}</span>
          <span className="wm-cn-facts">{t('shell.connect.product.servers')}</span>
        </span>
        <SegmentedControl labelledBy={title} value={server.product} onChange={onChoose}
          options={MCP_SERVERS.map(({ product }) => ({ value: product, label: productName(product) }))} />
      </div>
    </div>
  );
}

// A client's row: its mark, its name and what the account knows of it (connected to the product and when it was last used)
// or what kind of tool it is, its one action, and the disclosure whose steps open under it. The whole head opens it but the
// action. A clipboard that refuses the action's Copy opens the steps, where the block that holds the same text offers it by
// hand.
function ClientRow({ client, product, connection, compact, open, onToggle }) {
  const ids = useId();
  const [refusals, setRefusals] = useState(0);
  const Mark = client.mark;
  return (
    <li id={client.id} className={open ? 'wm-cn-client is-open' : 'wm-cn-client'}>
      <div className="wm-cn-row">
        <span className="wm-cn-mark" aria-hidden="true"><Mark size={16} /></span>
        <div className="wm-cn-text">
          <h2 id={`${ids}-name`} className="wm-cn-name">{client.name}</h2>
          {connection
            ? <span className="wm-cn-facts is-connected"><span className="wm-cn-dot" aria-hidden="true" />
              {connection.lastUsedMs ? t('shell.connect.connectedUsed', { used: relativeTime(connection.lastUsedMs) }) : t('shell.connect.connectedUnused')}</span>
            : <span className="wm-cn-facts">{client.kind}</span>}
        </div>
        <span className="wm-cn-action">
          {client.action.kind === 'install'
            ? <Button variant="secondary" size="sm" href={client.action.href} onClick={() => track('connect_install_opened', { product, client: client.id })}>
              {t('shell.connect.install')}
            </Button>
            : <CopyButton text={client.action.text} compact={compact} name={copyName(client, client.action.what)}
              label={client.action.what === 'url' ? t('shell.connect.copyUrl') : t('shell.connect.copyCommand')}
              onCopied={() => track('connect_copied', { product, client: client.id, what: client.action.what })}
              onRefused={() => {
                if (!open) onToggle();
                setRefusals((count) => count + 1);
              }} />}
        </span>
        <button type="button" className="wm-cn-toggle" aria-expanded={open} aria-controls={`${ids}-steps`}
          aria-labelledby={`${ids}-name`} onClick={onToggle}>
          {open ? <ChevronUp size={16} aria-hidden="true" /> : <ChevronDown size={16} aria-hidden="true" />}
        </button>
      </div>
      <div id={`${ids}-steps`} className="wm-cn-body" hidden={!open}>
        {open && <>
          {client.blocks.map((block, index) => (
            <StepBlock key={index} client={client} product={product} block={block}
              refusals={block === client.blocks.find((each) => each.kind === 'code' && each.text === client.action.text) ? refusals : 0} />
          ))}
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

// What a Copy is called: its word, then whose it is ("Copy URL for Claude").
function copyName(client, what) {
  if (what === 'url') return t('shell.connect.copyUrlFor', { client: client.name });
  if (what === 'command') return t('shell.connect.copyCommandFor', { client: client.name });
  return t('shell.connect.copyConfigFor', { client: client.name });
}

// One block of a client's steps. `refusals` reaches the block that holds the row action's text: each refused row Copy
// offers it there by hand.
function StepBlock({ client, product, block, refusals }) {
  switch (block.kind) {
    case 'steps': return <Steps list="ol" steps={block.steps} />;
    case 'install': return (
      <div className="wm-cn-install">
        <Button variant="primary" size="sm" href={client.action.href} onClick={() => track('connect_install_opened', { product, client: client.id })}>
          {block.label}
        </Button>
        <span>{block.note}</span>
      </div>
    );
    case 'heading': return <h3 className="wm-cn-subhead">{block.text}</h3>;
    case 'code': return (
      <CodeBlock label={block.label} code={block.text} command={block.command} refusedElsewhere={refusals}
        copyLabel={block.what === 'url' ? t('shell.connect.copyUrl') : undefined} copyName={copyName(client, block.what)}
        onCopied={() => track('connect_copied', { product, client: client.id, what: block.what })} />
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

// A row of the framed group under the clients that opens what it holds in place, saying Show or Hide. What it holds stays
// whole while it is hidden, so a key shown under it is never lost to a Hide.
function Disclosure({ mark: Mark, label, description = null, open, onToggle, children }) {
  const ids = useId();
  return (
    <div className={open ? 'wm-cn-disclosure is-open' : 'wm-cn-disclosure'}>
      <button type="button" className="wm-cn-row is-pressable" aria-expanded={open} aria-controls={`${ids}-body`} onClick={onToggle}>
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
      <div id={`${ids}-body`} className="wm-cn-body" hidden={!open}>{children}</div>
    </div>
  );
}

// The account's connected tools, read for a signed-in account, and again whenever the window takes the focus, as a person
// comes back from connecting one. A read that fails leaves the rows saying what kind of tool each is; Settings is where a
// failure to list them is said.
function useGrants(signedIn) {
  const [grants, setGrants] = useState([]);
  useEffect(() => {
    if (!signedIn) {
      setGrants([]);
      return undefined;
    }
    let alive = true;
    const read = () => listGrants().then((rows) => { if (alive) setGrants(rows); }).catch(() => {});
    read();
    window.addEventListener('focus', read);
    return () => {
      alive = false;
      window.removeEventListener('focus', read);
    };
  }, [signedIn]);
  return grants;
}

// The tools connected to `product` by the known client each one is, the most recently used where several are, a tool by any
// other name left out.
function connectionsTo(product, grants) {
  const byClient = new Map();
  for (const grant of grants) {
    const id = knownClientOf(grant)?.id;
    if (!id || !grant.products.includes(product)) continue;
    if ((grant.lastUsedMs ?? 0) >= (byClient.get(id)?.lastUsedMs ?? 0)) byClient.set(id, grant);
  }
  return byClient;
}

// The server the page sets up: the one of the product the address names (/app/connect?product=gym), and Roadmap's where it
// names none. Choosing the other writes it into the address, in place, beside the client that stands open there, and tells
// connect_product_chosen.
function useChosenServer() {
  const { search } = useSyncExternalStore(subscribeNavigation, readNavigation);
  const named = new URLSearchParams(search).get('product');
  const server = MCP_SERVERS.find(({ product }) => product === named) ?? MCP_SERVERS[0];

  const choose = (product) => {
    if (product === server.product) return;
    const { pathname, hash } = readNavigation();
    const params = new URLSearchParams(search);
    params.set('product', product);
    replaceLocation(`${pathname}?${params}${hash}`);
    track('connect_product_chosen', { product });
  };
  return [server, choose];
}

// Which clients stand open. An address that names a client (/app/connect#codex), on arrival or changed while the page stands,
// opens it and brings it into view, telling nothing; opening one by hand writes its name into the address, in place, and
// tells connect_client_opened; closing the one the address names takes it out again.
function useOpenClients(product) {
  const [open, setOpen] = useState(() => new Set([named(readNavigation().hash)].filter(Boolean)));
  const shown = useRef(open);
  shown.current = open;

  useEffect(() => {
    const land = (id) => document.getElementById(id)?.scrollIntoView({ block: 'start' });
    const arrived = named(readNavigation().hash);
    if (arrived) land(arrived);
    return subscribeNavigation(({ hash }) => {
      const id = named(hash);
      if (!id || shown.current.has(id)) return;
      setOpen((was) => new Set(was).add(id));
      requestAnimationFrame(() => land(id));
    });
  }, []);

  const toggle = (id) => {
    const opening = !open.has(id);
    const next = new Set(open);
    if (opening) next.add(id);
    else next.delete(id);
    shown.current = next;
    setOpen(next);
    const { pathname, search, hash } = readNavigation();
    if (opening) {
      track('connect_client_opened', { product, client: id });
      replaceLocation(`${pathname}${search}#${id}`);
    } else if (hash === `#${id}`) {
      replaceLocation(`${pathname}${search}`);
    }
  };
  return [open, toggle];
}

// The client an address's hash names, or null.
function named(hash) {
  const id = hash.slice(1);
  return CLIENT_IDS.includes(id) ? id : null;
}
