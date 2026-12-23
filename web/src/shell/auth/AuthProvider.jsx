import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { flushSync } from 'react-dom';
import { API_BASE } from '../apiBase.js';
import { clearLapsedCookie, fetchMe, logout } from './AuthClient.js';
import { closeAccount as requestAccountClosure, listSessions } from './AccountClient.js';
import { DeviceSeat, DocumentDataScope, ProductQuestions } from './accountChange.js';
import { ReplicaTransitions } from './replicaTransitions.js';
import { requestNavigation } from '../navigation.js';
import { PRODUCTS } from '../products.js';
import { installationOf } from '../../platform/ai/installation.js';
import { pageAiServices } from '../../platform/ai-services/aiServices.js';
import { SyncReplicasContext } from '../../platform/sync/react.js';
import { captureError } from '../../telemetry/sentry.js';
import { track } from '../../telemetry/beacon.js';
import { SyncDecisions } from './SyncDecisions.jsx';
import { useRoomStatus } from '../roomStatus.js';
import { t } from '../i18n/entry/index.js';

export const AuthContext = createContext(null);
const HINT_KEY = 'windmill:auth-hint';
export function useAuth() {
  const value = useContext(AuthContext);
  if (!value) throw new Error('useAuth must be used within an AuthProvider');
  return value;
}
// The browser's last settled account, which the static pages read and write too: `{ status: 'signed-in', user }`, or
// `{ status: 'ghost' }` naming in `cleared` the account whose lapsed session's cookie the browser already cleared. Only a
// signed-in hint drops that mark, since the cookie comes back only through a sign-in.
function hinted() {
  try { return JSON.parse(localStorage.getItem(HINT_KEY) || 'null') ?? {}; } catch { return {}; }
}
function hint() {
  return hinted().user ?? null;
}
function remember(user, cleared = hinted().cleared) {
  try { localStorage.setItem(HINT_KEY, JSON.stringify(user ? { status: 'signed-in', user } : { status: 'ghost', ...(cleared ? { cleared } : {}) })); }
  catch { captureError('auth', 'auth-hint-storage', '', '/auth'); }
}
// Every read of the account tells each open engine whether the server answered, so a page whose engines send nothing of
// their own, as a signed-out one's, learns when the server is out of reach (the engine's `connection`). It answers
// `fetchMe`'s read.
function readAccount(replicas) {
  return fetchMe({
    pushedReplicaKeys: replicas.sessions.map((session) => session.pushedReplicaKey),
    heard: (answered) => {
      for (const { engine } of replicas.sessions) if (engine && !engine.closed) engine.answered(answered);
    },
  });
}
// The provider opens every replica of the device (`replicas`) once for this document, and wires what an account change
// across them (`ReplicaTransitions`) decides into the shell's state; the seat's replica (`replicas.seat`) answers who holds
// the browser, and the rooms below reach their product's replica through `SyncReplicasContext`.
export default function AuthProvider({ replicas, aiServices = pageAiServices(API_BASE), children }) {
  const [user, setUser] = useState(hint);
  const [status, setStatus] = useState('loading');
  const [account, setAccount] = useState(null);
  const [confirmed, setConfirmed] = useState(false);
  const [lapsed, setLapsed] = useState(false);
  const [question, setQuestion] = useState(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [updating, setUpdating] = useState(false);
  const [updateError, setUpdateError] = useState(false);
  const [deviceLineHolders, setDeviceLineHolders] = useState(0);
  const roomStatus = useRoomStatus();
  const sessions = useSyncExternalStore(replicas.subscribe, replicas.getSnapshot, replicas.getSnapshot);
  const engines = useMemo(() => sessions.map(({ engine }) => engine).filter(Boolean), [sessions]);
  const observeEngines = useCallback((listener) => {
    const stops = engines.map((engine) => engine.observeEngine(listener));
    return () => { for (const stop of stops) stop(); };
  }, [engines]);
  const upgradeRequired = useSyncExternalStore(observeEngines, () => engines.some((engine) => engine.getSnapshot().upgradeRequired), () => false);
  // A newer bundle's upgrade closed this tab's store: what is typed now stays on the screen alone.
  const superseded = useSyncExternalStore(observeEngines, () => engines.some((engine) => engine.getSnapshot().superseded), () => false);
  const online = sessions.every((session) => session.online);
  const openFailed = sessions.some((session) => session.error);
  const [seat] = useState(() => new DeviceSeat(PRODUCTS, replicas, {
    reportCredential: (error) => captureError('auth', 'auth-credential-held', error?.stack ?? '', '/auth'),
    reportWillChange: (product, outcome, error) => captureError('auth', 'auth-seat-will-change', error?.stack ?? '', '/auth', { product, outcome }),
  }));
  const [productQuestions] = useState(() => new ProductQuestions(PRODUCTS,
    (question, product, error) => captureError('auth', 'auth-product-words', error?.stack ?? '', '/auth', { question, product })));
  const [dataScope] = useState(() => new DocumentDataScope({
    invalidate: () => {
      for (const product of PRODUCTS) {
        try { product.session?.invalidateAccount?.(); }
        catch { captureError('auth', 'auth-document-data-invalidate', '', '/auth'); }
      }
    },
    report: () => captureError('auth', 'auth-document-data-invalidate', '', '/auth'),
  }));
  // Earlier queued binds cannot release a newer confirmed account's room.
  const roomOwnership = useRef({ revision: 0, confirmed: null, target: null,
    blocked: replicas.sessions.some(({ engine }) => engine?.device.meta.deviceCleanup) });
  const [roomChanging, setRoomChanging] = useState(roomOwnership.current.blocked);
  // The document's side of a replica's sign-out. Its fence lets the sign-out's commit land only while the document's data
  // is the one it began under, beginning its change to `next` there. Its cleanup is what a finished sign-out owes, its
  // products' `forgetDevice` among it, which hears `closed` when the departing account was closed: its closure stays
  // recorded until this cleanup is done, through a reload too.
  const [room] = useState(() => ({
    signOutFence: (next) => {
      const captured = dataScope.read.getSnapshot();
      let ticket = roomOwnership.current.scopeTicket;
      return () => {
        const current = dataScope.read.getSnapshot();
        if (current !== captured && !(current.phase === 'changing' && dataScope.ticket === ticket && current.epoch === ticket?.epoch))
          throw new Error('stale document data transition');
        if (current.phase !== 'changing') {
          ticket = dataScope.begin(next ? { kind: 'account', id: next } : { kind: 'anonymous' });
          roomOwnership.current.scopeTicket = ticket;
        }
      };
    },
    cleanupDevice: async (session, next = null, navigation = null) => {
      const { engine } = session;
      const change = engine.device.meta.deviceCleanup;
      if (!change) return;
      if (dataScope.read.getSnapshot().phase !== 'changing')
        roomOwnership.current.scopeTicket = dataScope.begin(next ? { kind: 'account', id: next } : { kind: 'anonymous' });
      roomOwnership.current.blocked = true;
      flushSync(() => setRoomChanging(true));
      const closed = engine.device.meta.closingAccount?.account === change.previous;
      await seat.finishDeviceCleanup({ previous: change.previous, next, ...(closed ? { closed } : {}), ...(navigation ? { navigation } : {}) }, session);
      await engine.clearDeviceCleanup(change);
    },
  }));
  const [transitions] = useState(() => new ReplicaTransitions({ replicas, seat, questions: productQuestions, room }));
  const confirmRoom = useCallback((me) => {
    if (!me) return roomOwnership.current.revision;
    const previous = roomOwnership.current.confirmed;
    const owner = dataScope.read.getSnapshot().owner;
    if (owner && !dataScope.sameOwner(owner, { kind: 'account', id: me.id }))
      roomOwnership.current.scopeTicket = dataScope.begin({ kind: 'account', id: me.id });
    if (previous !== me.id) roomOwnership.current.revision += 1;
    roomOwnership.current.confirmed = me.id;
    const engine = replicas.seat.engine;
    const active = engine?.device.activeReplica.meta;
    const holders = [engine?.device.meta.deviceCleanup?.previous,
      active?.state === 'bound' ? active.account : null, seat.previousAccount, previous];
    if (!roomOwnership.current.blocked && engine && !holders.some((holder) => holder && holder !== me.id)) return roomOwnership.current.revision;
    roomOwnership.current.target = me.id;
    roomOwnership.current.blocked = true;
    // Remove the previous room in this turn, before queued writes or cleanup can yield.
    flushSync(() => setRoomChanging(true));
    return roomOwnership.current.revision;
  }, [replicas, seat, dataScope]);
  const channel = useRef(null);
  const signOutResult = useRef(null);
  const signOutRequest = useRef(null);
  const queue = useRef(Promise.resolve());
  // A transition the server refused (a 4xx: a lapsed session among them) or that lost its request is not an Issue; one it
  // failed (a 5xx) or one that broke on this device reports, once, with the answer's status where there was one.
  const enqueue = useCallback((run) => {
    const next = queue.current.then(run);
    queue.current = next.catch((error) => {
      const status = error?.status;
      const expected = Number.isInteger(status) && status < 500;
      if (!expected) captureError('auth', 'auth-session', error?.stack ?? new Error('auth-session').stack, '/auth', status ? { status: String(status) } : {});
      setError(true);
    });
    return next;
  }, []);
  const settle = useCallback((me, options, revision = roomOwnership.current.revision) => {
    const value = seat.receive(me, options);
    if (!value) return;
    setUser(value.user); setStatus(value.status); setAccount(value.account);
    // The server has answered for this account since the page loaded; a start with no connection stands on the cached hint until it does.
    setConfirmed(Boolean(value.account) && roomOwnership.current.confirmed === value.account.id);
    setLapsed(seat.lapsed);
    if (revision === roomOwnership.current.revision && !replicas.sessions.some(({ engine }) => engine?.device.meta.deviceCleanup)
      && (!roomOwnership.current.target || roomOwnership.current.target === value.account?.id)) {
      roomOwnership.current.blocked = false;
      roomOwnership.current.target = null;
      setRoomChanging(false);
    }
    if (revision === roomOwnership.current.revision)
      dataScope.reconcile(replicas.sessions.map(({ engine }) => engine), roomOwnership.current.scopeTicket ?? dataScope.ticket);
    replicas.publish({ signedIn: Boolean(value.account), account: value.account?.id ?? null });
    // The page's AI installation hears who holds the seat once it is settled, so a sign-in binds it only when the engine's
    // has completed, and one cancelled at its question binds nothing. It waits for nothing here and reports its own failures.
    installationOf(API_BASE).signedInAs(value.account?.id ?? null);
    // Whether Coach, Talk and Echoes may use an AI service follows the same seat: an account that arrives is read and merged.
    aiServices.signedInAs(value.account?.id ?? null);
    if (value.confirmed) remember(value.user);
  }, [replicas, seat, dataScope, aiServices]);
  const signedOut = useCallback(() => {
    transitions.forgetSignIn(); setQuestion(null); setError(false); settle(null, { signedOut: true });
    channel.current?.postMessage({ type: 'signed-out' });
    signOutResult.current?.resolve(true); signOutResult.current = null;
  }, [transitions, settle]);
  // What a sign-in's turn across the replicas left: a question still due, in its product's words, or the account settled.
  const settleSignIn = useCallback((outcome) => {
    if (!outcome.complete) { setQuestion(outcome.question); setError(outcome.failed); return; }
    setQuestion(null); setError(false); settle(outcome.user, undefined, outcome.revision);
  }, [settle]);
  const finishClosure = useCallback(async () => {
    const { account, sessionId } = replicas.seat.engine.device.meta.closingAccount;
    if (replicas.seat.boundAccount() === account) {
      const revision = roomOwnership.current.revision;
      const me = (await readAccount(replicas))?.user;
      if (revision !== roomOwnership.current.revision) throw new Error('account-changed-during-closure');
      confirmRoom(me);
      if (me === undefined) throw new Error('account-closure-unavailable');
      if (me?.id === account) {
        const current = (await listSessions()).find((session) => session.current);
        if (!current?.id) throw new Error('account-closure-session-unavailable');
        if (current.id === sessionId) {
          try { await requestAccountClosure(account); }
          catch (error) {
            if (error.status && error.status !== 401) await transitions.refuseClosure(sessionId);
            if (error.status !== 401) throw error;
          }
        }
      }
    }
    await transitions.finishClosure(account, sessionId);
    signedOut();
  }, [replicas, transitions, signedOut, confirmRoom]);
  // Every replica's store is opened and settled before the read; the seat's replica says who holds the browser, and what
  // the read finds reaches each replica.
  const refresh = useCallback(({ signedOut = false } = {}) => enqueue(async () => {
    const engines = await Promise.all(replicas.sessions.map((session) => session.opening));
    for (const each of engines) if (each?.restoring) await each.restoring;
    if (engines.some((each) => !each || each.closed)) return undefined;
    const engine = replicas.seat.engine;
    for (const session of replicas.sessions) await room.cleanupDevice(session);
    seat.restoreHolder(engine);
    const owner = dataScope.read.getSnapshot();
    const replica = engine.device.activeReplica.meta;
    if (owner.phase === 'ready' && !engine.signingOut && !engine.device.meta.deviceCleanup) {
      const holder = replica.state === 'bound' ? { kind: 'account', id: replica.account } : { kind: 'anonymous' };
      if (!dataScope.sameOwner(owner.owner, holder)) roomOwnership.current.scopeTicket = dataScope.begin(holder);
    }
    dataScope.reconcile(engines, roomOwnership.current.scopeTicket ?? dataScope.ticket);
    if (engine.device.meta.closingAccount) {
      const lock = engine.device.meta.signOut?.lock;
      if (lock && !engine.releaseSignOut && (await navigator.locks.query()).held.some((held) => held.name === lock)) return undefined;
      await finishClosure();
      return null;
    }
    if (engines.some((each) => each.signingOut) || signOutResult.current) return undefined;
    for (const each of engines) await each.cleanupCredentials();
    if (engines.some((each) => each.device.meta.clearCredential)) { settle(null, { signedOut: true }); return null; }
    const revision = roomOwnership.current.revision;
    let read = await readAccount(replicas);
    // The read that lapses the seat finds a cookie no live session holds: it goes, once a lapse, so no door refuses this
    // browser for it (AUTH.md). The read made under the cookie lock, a sign-in another tab made meanwhile included, is the
    // one this takes; a clear that made none keeps this 401, so the seat lapses and the next page tries again.
    if (seat.lapses(read?.user, engine, { signedOut })) {
      const account = seat.previousAccount;
      const cleared = await clearLapsedCookie(() => readAccount(replicas),
        { cleared: () => hinted().cleared === account, record: () => remember(null, account) });
      if (cleared) {
        if (cleared.error) captureError('auth', 'auth-session-clear', cleared.error.stack ?? '', '/auth');
        track('auth_session_cleared', { outcome: cleared.outcome });
        read = cleared.read ?? read;
      }
    }
    const me = read?.user;
    if (revision !== roomOwnership.current.revision) return undefined;
    const confirmedRevision = confirmRoom(me);
    for (const each of engines) if (each.restoring) await each.restoring;
    if (engines.some((each) => each.closed || each.signingOut) || engine.device.meta.closingAccount || signOutResult.current) return undefined;
    await seat.tellCredential(me);
    if (me === undefined) {
      const cached = hint();
      const meta = engine.device.activeReplica.meta;
      if (meta.state === 'bound' && cached?.id === meta.account) settle(cached, undefined, confirmedRevision);
      else if (!seat.confirmed) settle(undefined, undefined, confirmedRevision);
      return undefined;
    }
    if (me) {
      settleSignIn(await transitions.continueSignIn(me, confirmedRevision));
      // Each store hears the replica the session last pushed for to its rails, and finds itself cleared by it.
      for (const session of replicas.sessions) await session.engine.sessionReplica(me.id, read.pushedReplicas[session.pushedReplicaKey]);
      return me;
    }
    const ended = signedOut || Boolean(seat.previousAccount && engine.device.activeReplica.meta.state === 'anon');
    if (ended && replicas.bound().length) await transitions.keepAndSignOut(replicas.bound());
    transitions.forgetSignIn(); setQuestion(null); settle(null, { signedOut: ended }, confirmedRevision);
    return null;
  }), [replicas, room, transitions, enqueue, settle, settleSignIn, seat, finishClosure, confirmRoom, dataScope]);
  const signIn = useCallback((me) => {
    aiServices.signInStarts();
    const revision = confirmRoom(me);
    return enqueue(async () => {
      await Promise.all(replicas.sessions.map((session) => session.opening));
      for (const session of replicas.sessions) await room.cleanupDevice(session);
      seat.restoreHolder(replicas.seat.engine);
      if (replicas.seat.engine.device.meta.closingAccount) await finishClosure();
      settleSignIn(await transitions.signIn(me, revision));
      channel.current?.postMessage({ type: 'signed-in' });
    });
  }, [replicas, room, transitions, enqueue, settleSignIn, finishClosure, seat, confirmRoom, aiServices]);
  // A Cancel of the sign-in question: where the sign-in was given up, the browser holds no account; where another tab
  // answered it first, nothing changed, and the read of the account settles what that tab bound.
  const cancelSignIn = useCallback(async () => {
    const gaveUp = await transitions.cancelSignIn();
    setQuestion(null); setError(false);
    if (!gaveUp) {
      refresh().catch(() => {});
      return;
    }

    settle(null, { signedOut: true });
    channel.current?.postMessage({ type: 'signed-out' });
  }, [transitions, settle, refresh]);
  const signOut = useCallback(() => {
    if (signOutRequest.current) return signOutRequest.current;
    const admitted = requestNavigation({ key: 'auth:sign-out', context: { kind: 'sign-out' }, run: (navigation) => {
      let resolve;
      const promise = new Promise((done) => { resolve = done; });
      signOutResult.current = { resolve, navigation };
      enqueue(async () => {
        setBusy(true); setError(false);
        try {
          setQuestion(await transitions.beginSignOut());
          track('sync_signout', { outcome: 'pending' });
        } finally { setBusy(false); }
      }).catch(() => { signOutResult.current = null; resolve(false); });
      return promise;
    } });
    const result = admitted.then((outcome) => outcome.status === 'completed' && outcome.value);
    signOutRequest.current = result;
    result.finally(() => { if (signOutRequest.current === result) signOutRequest.current = null; });
    return result;
  }, [transitions, enqueue]);
  // A closure signs every replica of the account out, recorded in each so a reload or another tab finishes it.
  const closeAccount = useCallback((account) => enqueue(async () => {
    setBusy(true); setError(false);
    const engine = replicas.seat.engine;
    try {
      if (!account || (engine.device.meta.closingAccount?.account ?? engine.device.activeReplica.meta.account) !== account)
        throw new Error('account-changed-during-closure');
      if (!engine.device.meta.closingAccount) {
        const current = (await listSessions()).find((session) => session.current);
        if (!current?.id) throw new Error('account-closure-session-unavailable');
        await transitions.beginClosure(account, current.id);
        track('sync_signout', { outcome: 'pending' });
      }
      await finishClosure();
    } finally { setBusy(false); }
  }), [replicas, transitions, enqueue, finishClosure]);
  const decide = async (choice) => {
    setBusy(true); setError(false);
    try {
      await enqueue(async () => {
        if (question.kind === 'signed-out') {
          track('sync_signin', { outcome: 'pending' });
          settleSignIn(await transitions.answerSignIn(question, choice));
          return;
        }

        const result = await transitions.finishSignOut(choice, question, { navigation: signOutResult.current?.navigation });
        if (!result.complete) { setQuestion(result); return; }
        signedOut();
      });
    } catch { setError(true); }
    finally { setBusy(false); }
  };
  const reloadLatest = async () => {
    setUpdating(true); setUpdateError(false);
    track('sync_upgrade', { outcome: 'pending' });
    try {
      const worker = navigator.serviceWorker?.controller;
      if (worker) {
        await new Promise((resolve, reject) => {
          const channel = new MessageChannel();
          const timer = setTimeout(() => finish(false), 30000);
          const finish = (ok) => {
            clearTimeout(timer); channel.port1.close(); channel.port2.close();
            if (ok) resolve();
            else reject(new Error('shell-update-unavailable'));
          };
          channel.port1.onmessage = ({ data }) => finish(data?.ok === true);
          channel.port1.onmessageerror = () => finish(false);
          try { worker.postMessage({ type: 'refresh-shell' }, [channel.port2]); }
          catch { finish(false); }
        });
      } else {
        const response = await fetch('/', { cache: 'reload', signal: AbortSignal.timeout(30000) });
        if (!response.ok || response.redirected) throw new Error('shell-update-unavailable');
      }
      track('sync_upgrade', { outcome: 'ok' });
      window.location.reload();
    } catch {
      captureError('offline', 'offline-shell-update', '', '/app');
      track('sync_upgrade', { outcome: 'failed' });
      setUpdateError(true); setUpdating(false);
    }
  };
  useEffect(() => {
    const stops = engines.map((engine) => engine.onEvent(({ event }) => {
      if (event === 'restored') refresh().catch(() => {});
    }));
    return () => { for (const stop of stops) stop(); };
  }, [engines, refresh]);
  // A replica its composition's stop held binds once its own hello names the composition again: the read of the account
  // the clear prompts binds it then.
  useEffect(() => {
    const held = new Map(engines.map((engine) => [engine, engine.getSnapshot()?.compositionStop ?? null]));
    const stops = engines.map((engine) => engine.observeEngine(() => {
      const stop = engine.getSnapshot()?.compositionStop ?? null;
      const cleared = held.get(engine) !== null && stop === null;
      held.set(engine, stop);
      if (cleared) refresh().catch(() => {});
    }));
    return () => { for (const stop of stops) stop(); };
  }, [engines, refresh]);
  useEffect(() => {
    let alive = true;
    // Each replica opens with the hooks of the products it serves. Its `clear` answers whether the browser holds no
    // credential after it: another account's cookie, or a session it must keep, stays. Whose credential it holds every
    // engine hears from every refresh (`tellCredential`).
    const opened = replicas.sessions.map((session) => {
      const hooks = PRODUCTS.filter((product) => session.serves(product.id)).map((product) => product.sync ?? {});
      return session.open({ credentials: { clear: async (account) => {
        const revision = roomOwnership.current.revision;
        const current = (await readAccount(replicas))?.user;
        if (revision !== roomOwnership.current.revision) throw new Error('account-changed-during-cleanup');
        if (current === undefined) throw new Error('cookie-cleanup-unavailable');
        if (current?.id !== account) { confirmRoom(current); return current === null; }
        const closure = session.engine.device.meta.closingAccount;
        if (closure?.account === account) {
          const held = (await listSessions()).find((each) => each.current);
          if (!held?.id) throw new Error('cookie-cleanup-session-unavailable');
          if (held.id !== closure.sessionId) return false;
        }
        await logout();
        return true;
      } },
      prepare: async (engine) => {
        try { await room.cleanupDevice(session); }
        catch (error) {
          captureError('auth', 'auth-session', error?.stack ?? new Error('auth-session').stack, '/auth');
          throw error;
        }
        for (const each of hooks) await each.prepare?.(engine);
        // A sign-in the engine resumes as it starts (its `pendingSignIn`) changes the seat too.
        if (engine.device.meta.pendingSignIn) await seat.willChange(session);
      },
      onPushResult: (...args) => { for (const each of hooks) each.onPushResult?.(...args); },
      pendingDeviceWork: (product, rows) => hooks.flatMap((each) => each.pendingDeviceWork?.(product, rows) ?? []),
      adoptDeviceRows: (product, incoming, kept) => {
        for (const each of hooks) {
          const merged = each.adoptDeviceRows?.(product, incoming, kept);
          if (merged !== undefined) return merged;
        }
        return undefined;
      },
      // Each product renames a write map's joined id in what it keeps of the value, in turn (engine.md §7.7).
      rewriteDeviceValue: (product, key, value, type, from, to) => hooks.reduce((kept, each) =>
        (each.rewriteDeviceValue ? each.rewriteDeviceValue(product, key, kept, type, from, to) : kept), value),
      // and the key a row keyed by it is kept under, in turn, until one drops it.
      renameDeviceKey: (product, key, type, from, to) => hooks.reduce((kept, each) =>
        (kept !== null && each.renameDeviceKey ? each.renameDeviceKey(product, kept, type, from, to) : kept), key),
      // and, where a row moves onto a key a row holds, what the two become, each product in turn.
      mergeDeviceRow: (product, key, kept, moved) => hooks.reduce((merged, each) =>
        (each.mergeDeviceRow ? each.mergeDeviceRow(product, key, merged, moved) : merged), kept),
      liveHint: (replica) => hooks.some((each) => each.liveHint?.(session.engine, replica)),
      });
    });
    Promise.all(opened).then(() => { if (alive) refresh().catch(() => {}); }).catch(() => {});
    const broadcast = new BroadcastChannel('wm-auth');
    channel.current = broadcast;
    broadcast.onmessage = ({ data }) => refresh({ signedOut: data?.type === 'signed-out' }).catch(() => {});
    const wake = () => refresh().catch(() => {});
    window.addEventListener('focus', wake); window.addEventListener('online', wake);
    const poll = setInterval(wake, 20000);
    return () => { alive = false; broadcast.close(); channel.current = null; clearInterval(poll);
      window.removeEventListener('focus', wake); window.removeEventListener('online', wake); };
  }, [replicas, room, refresh, confirmRoom, seat]);
  // A surface that says the refused-device line itself holds it from the shell while it stands, so it is said once.
  const holdDeviceLine = useCallback(() => {
    setDeviceLineHolders((holders) => holders + 1);
    return () => setDeviceLineHolders((holders) => holders - 1);
  }, []);
  return <AuthContext.Provider value={{ dataScope: dataScope.read, user, status, account, confirmed, lapsed, roomChanging, signIn, signOut, closeAccount, refresh, holdDeviceLine }}>
    <SyncReplicasContext.Provider value={replicas}>
      <div style={{ display: 'contents' }} inert={question && !upgradeRequired ? '' : undefined}>{children}</div>
      {!online && roomStatus?.status?.connectivity !== 'offline' && (
        <div role="status" style={{
          position: 'fixed', left: 16, bottom: 62, zIndex: 80, padding: '8px 12px',
          background: 'var(--surface-card)', color: 'var(--text-secondary)', borderRadius: 'var(--radius-surface)', fontSize: 13,
        }}>
          {t('shell.auth.offline')}
        </div>
      )}
      {openFailed && !deviceLineHolders && <div role="alert">{t('shell.auth.deviceOpenFailed')}</div>}
      {upgradeRequired && <div role="alert" style={{ position: 'fixed', left: 16, bottom: 16, zIndex: 90, padding: '12px 16px', background: 'var(--surface-card)', color: 'var(--text-primary)', borderRadius: 'var(--radius-surface)' }}>
        <p>{superseded ? t('shell.auth.updateSuperseded') : t('shell.auth.updateRequired')}</p>
        <button type="button" onClick={reloadLatest} disabled={updating}>{updating ? t('shell.auth.fetchingUpdate') : t('shell.auth.reloadLatest')}</button>
        {updateError && <p>{t('shell.auth.updateFailed')}</p>}
      </div>}
      {error && !question && !upgradeRequired && <div role="alert">{t('shell.auth.accountChangeFailed')}</div>}
      <SyncDecisions key={`${question?.product ?? 'signout'}:${question?.counted?.join('|') ?? ''}`} question={upgradeRequired ? null : question}
        notices={question ? productQuestions.signOutNotices() : []} busy={busy} error={error} onDecision={decide}
        onCancel={async () => {
          setBusy(true); setError(false);
          try {
            if (question.kind === 'signed-out') await enqueue(cancelSignIn);
            else {
              await enqueue(() => transitions.cancelSignOut()); setQuestion(null);
              signOutResult.current?.resolve(false); signOutResult.current = null;
            }
          }
          catch { setError(true); }
          finally { setBusy(false); }
        }} />
    </SyncReplicasContext.Provider>
  </AuthContext.Provider>;
}
