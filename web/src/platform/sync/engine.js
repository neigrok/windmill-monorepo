import { IndexedDBStore, StoreOpenFailure, WriterSlice, frozen } from './store.js';
import { ProductNotices, ScopeObservation } from './observation.js';
import { TabLeadership } from './leadership.js';
import { RegistryGate } from './registryGate.js';
import { HttpTransport, LiveChannel } from './transport.js';
import { syncTelemetry } from './telemetry.js';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { RowHashes } from '../../../../packages/api-contract/sync/reference/core/digest.js';
import { mintId } from '../../../../packages/api-contract/sync/reference/core/derive.js';
import { recordKey } from '../../../../packages/api-contract/sync/reference/core/rows.js';
import { bodyBytes, Cursor } from '../../../../packages/api-contract/sync/reference/core/wire.js';
import { Stamp } from '../../../../packages/api-contract/sync/reference/core/stamp.js';
import { Offset } from '../../../../packages/api-contract/sync/reference/core/clock.js';
import { CommitError, DeviceHookError, commit } from '../../../../packages/api-contract/sync/reference/client/commit.js';
import { ActCommit } from '../../../../packages/api-contract/sync/reference/client/acts.js';
import { release, releaseAll, releaseDue, undo } from '../../../../packages/api-contract/sync/reference/client/hold.js';
import { readInverseResult, requestInverse } from '../../../../packages/api-contract/sync/reference/client/inverse.js';
import { releaseReversibleAct } from '../../../../packages/api-contract/sync/reference/client/journal.js';
import { effectsOf } from '../../../../packages/api-contract/sync/reference/client/projections.js';
import { engineStart, epochChange, signIn, signInQuestions, signOut, signOutFinishes } from '../../../../packages/api-contract/sync/reference/client/lifecycle.js';
import { applyChunk, applyPage, finishPage, onFrame, onPullResponse, PullFaults, pullRequest, releaseJoined, settle, storedRows, waitingJoins } from '../../../../packages/api-contract/sync/reference/client/puller.js';
import { decodesAsNotice, dismiss, unreadNotices } from '../../../../packages/api-contract/sync/reference/client/refusal.js';
import { applyPushResult, hasWorkToSend, helloStop, nextPush, onHello, onPushResponse, SenderWait, validatePushEnvelope, validatePushReceipts } from '../../../../packages/api-contract/sync/reference/client/sender.js';
import { Doubts, firstPullComplete, forgetClosedTrees, reconcile, subscribe, subscriptionsOf, unsubscribe } from '../../../../packages/api-contract/sync/reference/client/subscriptions.js';
import { viewRecord } from '../../../../packages/api-contract/sync/reference/client/views.js';

function secureDraw(bound) {
  if (!Number.isSafeInteger(bound) || bound <= 0 || bound > 2 ** 32) throw new Error('invalid random bound');
  const maximum = 2 ** 32 - (2 ** 32 % bound);
  const word = new Uint32Array(1);
  do { crypto.getRandomValues(word); } while (word[0] >= maximum);
  return word[0] % bound;
}

const replicaId = () => `rp_${crypto.randomUUID().replace(/-/g, '')}`;
const actorId = () => `r_${Array.from({ length: 12 }, () => '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz'[secureDraw(62)]).join('')}`;

// What entries write, each once: their scopes, and their records as `{scope, t, id}`.
function writtenBy(entries) {
  const effects = entries.flatMap((entry) => effectsOf(entry));
  const records = new Map(effects.flatMap(({ scope, d }) => d.map(({ t, id }) => [`${scope}|${recordKey(t, id)}`, { scope, t, id }])));
  return { scopes: [...new Set(effects.map(({ scope }) => scope))], records: [...records.values()] };
}

// A tab whose store a newer bundle's upgrade closed reloads only between gestures: the page hidden, or no input this long.
const RELOAD_IDLE_MS = 3000;
// How many of the replica ids it let go a store keeps, the latest. A session names only an id its own pushes carried, and
// while it is the browser's cookie the store lets that id go only by a re-identify, whose next push replays under the new
// id; a sign-out ends the session. So a read can name only the last few let go, and the rest would only grow the head
// record every write reads.
const FORMER_REPLICAS_KEPT = 32;
// The fields whose words a reload would lose while they hold the focus.
const TEXT_FIELDS = new Set(['text', 'search', 'email', 'url', 'tel', 'password', 'number']);
// The operation a store that did not open or reopen reports under: its own reason when it names one, else `storage`.
const openFailure = (error) => (error instanceof StoreOpenFailure ? error.operation : 'storage');

// What a commit, a pull or a frame lands in: the replica's storage, which a re-identify keeps, and the account it is bound
// to. A sign-in or a sign-out changes it, the sign-in that binds the anon replica in place included (engine.md §7.12).
const bindingOf = (replica) => JSON.stringify([replica.storageHandle, replica.meta.account ?? null]);

// A product's push-result hook (`onPushResult`, `rewriteDeviceValue`, `renameDeviceKey`, `mergeDeviceRow`) that threw
// inside the transaction applying a result, or answered what the engine cannot apply (`DeviceHookError`, a key the
// product declares no row for): the transaction rolls back and the push is retried after a backoff, reported as `hook`,
// not as the transport's failure.
class ProductHookFailure extends Error {
  constructor(cause) {
    super('a product push-result hook threw', { cause });
    this.name = 'ProductHookFailure';
  }
}

const hooked = (hook) => (...args) => {
  try { return hook(...args); } catch (cause) { throw new ProductHookFailure(cause); }
};

// A gesture the engine cannot write; its `kind` says why.
export { CommitError };

// A commit or an act issued (or planned) under one binding, landing after a sign-in or a sign-out changed it, as one the
// back/forward cache held while another tab moved the seat does (engine.md §7.1 Ordered local acts). It writes nothing;
// its caller decides what the write becomes.
export class ReplicaChanged extends Error {
  constructor() {
    super('the active binding changed since the write was issued');
    this.name = 'ReplicaChanged';
  }
}

// One result the account answered, as each product's `onPushResult` reads it inside the transaction that applies it
// (engine.md §2.5): the command it answers, null where the result names none, and the sending replica's device rows and
// notices reached only through these calls, so what a product records lands in that transaction and in that replica.
export class PushAnswer {
  #replica;
  #registry;

  constructor(replica, result, epoch, registry) {
    this.#replica = replica;
    this.#registry = registry;
    const entry = replica.entries().find((candidate) => candidate.state === 'sent' && candidate.n === result.n);
    this.command = frozen(structuredClone(entry?.intent.cmd ?? null));
    this.result = frozen(structuredClone(result));
    this.epoch = epoch;
  }

  // `edit` changes a copy of the replica's rows of `product`, which then stand in their place.
  editDeviceRows(product, edit) {
    const rows = structuredClone(this.#replica.deviceRows(product));
    edit(rows);
    this.#replica.device[product] = rows;
  }

  // Each notice whose content `matches` is dismissed; one that does not decode is left as stored.
  dismissNotices(matches) {
    for (const notice of this.#replica.notices.filter((stored) => decodesAsNotice(stored, this.#registry))) if (!notice.dismissed && matches(frozen(structuredClone(notice.content)))) notice.dismissed = true;
  }
}

// The outcome of a commit, null where its body wrote no gesture, with when the gesture goes where it is held (`releaseAt`), as
// an act's outcome says.
function withRelease(replica, outcome) {
  if (outcome === null || outcome.refused !== undefined) return outcome;

  const entry = replica.entry(outcome.localIds[0]);
  return { ...outcome, releaseAt: entry?.state === 'held' ? entry.releaseAt : null };
}

// The sign-out's session, the server's wait, the upgrade stop, the owed cleanup, the browser's session and the push-result
// hook are this engine's own, in rows of its own shape, until it runs the client library (docs/foundation/sync-client.md
// §12); the corpus pins them as pure steps of the reference (engine.md §2.5 A shared store).
export class BrowserSyncEngine {
  constructor({ store, registry, transport, telemetry, leadership, navigator = globalThis.navigator,
    document = globalThis.document, window = globalThis.window, timers = globalThis, now = Date.now,
    monotonic = () => Math.floor(performance.now()), newReplicaId = replicaId, newActor = actorId,
    draw = secureDraw, limits = CONSTANTS, appVersion = import.meta.env?.VITE_RELEASE ?? '1', liveHint = () => false,
    pendingDeviceWork = () => [], adoptDeviceRows = () => undefined, rewriteDeviceValue = (product, key, value) => value,
    renameDeviceKey = (product, key) => key, mergeDeviceRow = (product, key, kept) => kept, onPushResult = () => {},
    endSession, base, storeName, boot = crypto.randomUUID() }) {
    // The products its `registry` carries to the web, in the registry's order (engine.md §7.9).
    this.products = Object.keys(registry.products).filter((product) => registry.products[product].surfaces.includes('web'));
    Object.assign(this, { registry, navigator, document, window, timers, now, monotonic,
      newReplicaId, newActor, draw, appVersion, liveHint, pendingDeviceWork, adoptDeviceRows, rewriteDeviceValue, renameDeviceKey,
      mergeDeviceRow, onPushResult, endSession });
    this.attach(store);
    this.limits = { ...CONSTANTS, ...limits };
    this.telemetry = syncTelemetry({ ...telemetry, rails: storeName.rails });
    this.actor = newActor();
    this.reading = () => ({ wall: Math.floor(now()), mono: monotonic(), boot });
    this.transport = transport ?? new HttpTransport({ schema: registry.version, base, reading: this.reading, timers, limits: this.limits,
      scopedCommands: [...registry.commands.values()].filter((command) => command.scopedEffects).map((command) => command.name) });
    this.leadershipOptions = leadership;
    this.visible = document?.visibilityState !== 'hidden';
    this.online = navigator?.onLine !== false;
    this.unreachable = false;
    this.networkGeneration = 0;
    this.listeners = new Set();
    this.eventListeners = new Set();
    this.views = new Map();
    this.noticeViews = new Map();
    // How many stored notices did not decode when that count was last reported: a count is reported once it changes to a
    // new non-zero value, and stands as reported only once the report went out.
    this.reportedUnread = 0;
    this.openScopes = new Set();
    // Each tree a product of this tab holds open with `subscribe`: the opening its holders share, and how many they are.
    this.openings = new Map();
    this.peerScopes = new Map();
    this.doubts = new Doubts();
    this.pullFaults = new PullFaults(this.limits);
    this.wait = new SenderWait(this.limits);
    this.pullWait = new SenderWait(this.limits);
    this.pullDirty = new Set();
    this.repullSolo = new Set();
    // Whether the last pull was a batch, so a scope that holds joined predictions takes the next turn (engine.md §7.7).
    this.batchPulledLast = false;
    this.pullInFlight = new Set();
    this.deferredFrames = new Map();
    this.pullChunk = new WriterSlice(64, this.limits.WRITER_SLICE_MS);
    // The hash of each row object this engine hashed: a pull chunk's rows, before the writer, and the stored rows they replace (engine.md §2.5).
    this.rowHashes = new RowHashes();
    this.inFlight = new Set();
    this.live = new LiveChannel({ transport: this.transport, timers, now: monotonic, draw,
      limits: this.limits, binding: () => this.activeBinding(), onFrame: (frame, opened) => this.receiveFrame(frame, opened),
      onFollowing: (current, previous) => {
        for (const scope of previous) if (!current.has(scope)) this.doubts.unfollowed(scope, this.monotonic());
        for (const scope of current) this.doubts.followed(scope, this.monotonic());
      },
      onReconnect: () => this.kickPull(), onFailure: (operation) => this.telemetry.failure(operation) });
    this.closed = false;
    this.lifecycleGeneration = 0;
    this.started = false;
    this.upgradeRequired = false;
    this.gate = new RegistryGate(this.limits);
    this.revision = -1;
  }

  static async open(options = {}) {
    const { storeName } = options;
    let store;
    try {
      store = options.store ?? await IndexedDBStore.open({ indexedDB: options.indexedDB, keyRange: options.keyRange,
        name: storeName, newReplicaId: options.newReplicaId ?? replicaId });
      const engine = new BrowserSyncEngine({ ...options, store });
      await engine.refresh();
      return engine;
    } catch (error) {
      syncTelemetry({ ...options.telemetry, rails: storeName.rails }).failure(openFailure(error));
      store?.close();
      throw error;
    }
  }

  context(device) {
    return { registry: this.registry, actor: this.actor, deviceNow: this.now(), appVersion: this.appVersion,
      device, ended: [], telemetry: [], events: [], limits: this.limits, draw: this.draw,
      newReplicaId: this.newReplicaId, newActor: this.newActor,
      nextGestureId: () => this.newGestureId(), pendingDeviceWork: this.pendingDeviceWork, adoptDeviceRows: this.adoptDeviceRows,
      rewriteDeviceValue: hooked(this.rewriteDeviceValue), renameDeviceKey: hooked(this.renameDeviceKey),
      mergeDeviceRow: hooked(this.mergeDeviceRow) };
  }

  // One transaction over the device. A failure of the store reports `storage` once and reaches the caller as a
  // `CommitError` of kind `store`; the body's own throw is its caller's to report, and passes through unreported. A write
  // pinned to a `binding` lands only while that binding stands: otherwise the transaction throws `ReplicaChanged` before
  // `change` runs and writes nothing. That refusal, or a body's own `ReplicaChanged` (a product's fence), tells the write's
  // operation `not-writable`. While the page is in the back/forward cache a write waits for the restore that follows, and
  // a restore that fails fails it as the store's failure, which the restore reported; once one has failed, a write fails
  // at once, as a write the store did not commit. `measured` hears how long this write's transaction waited for the writer
  // and held it, once it commits.
  async write(operation, change, scopes = [], { binding, measured } = {}) {
    if (this.suspended) await this.restored();
    let context;
    let answer;
    let thrown;
    try {
      answer = await this.store.transact((device, ensureScope) => {
        if (binding !== undefined && bindingOf(device.activeReplica) !== binding) { thrown = new ReplicaChanged(); throw thrown; }
        context = this.context(device);
        context.ensureScope = ensureScope;
        // An inverse request that was waiting and settles in this transaction reports its counts, never an id.
        const requests = () => device.replicas.flatMap((replica) => replica.inverses);
        const waiting = new Set(requests().filter(({ state }) => state !== 'settled').map(({ requestId }) => requestId));
        // The active replica's pause starting or ending is told once, by the transaction that makes it (engine.md §9.1).
        const paused = device.activeReplica.meta.authPaused === true;
        const holding = device.replicas.map(({ id }) => id);
        let result;
        try { result = change(device, context); } catch (error) { thrown = error; throw error; }
        // The store remembers the replica ids it lets go, one a re-identify replaced and a removed replica's, the latest
        // FORMER_REPLICAS_KEPT of them, so with the ids its replicas hold it knows every id a session can still name: a session
        // that last pushed for none of them tells a cleared store (`hearSession`).
        const kept = new Set(device.replicas.map(({ id }) => id));
        const former = holding.filter((id) => !kept.has(id));
        if (former.length) device.meta.formerReplicas = [...(device.meta.formerReplicas ?? []), ...former].slice(-FORMER_REPLICAS_KEPT);
        for (const request of requests()) {
          if (!waiting.has(request.requestId) || request.state !== 'settled') continue;
          context.telemetry.push({ event: 'sync-inverse', outcome: 'settled', applied: request.result.appliedCount, skipped: request.result.skippedCount });
        }
        if (paused !== (device.activeReplica.meta.authPaused === true))
          context.telemetry.push({ event: 'sync-auth-paused', outcome: paused ? 'released' : 'paused' });
        return result;
      }, { scopes: (device) => [...this.governingScopes(device), ...scopes] });
    } catch (error) {
      if (error === thrown) {
        if (error instanceof ReplicaChanged && operation) this.telemetry.event(operation, { outcome: 'not-writable' });
        throw error;
      }
      if (this.superseded) this.refusedSinceSuperseded = true;
      if (!this.closed) this.telemetry.failure('storage');
      throw new CommitError('the device store did not commit', 'store', { cause: error });
    }
    this.actor = context.actor;
    measured?.(answer.measurement);
    if (operation === 'sync-commit') this.savedAt = this.monotonic();
    try {
      for (const event of context.events) {
        this.coordination?.post({ type: 'activeReplicaChanged', previous: event.previous,
          replica: event.replica, revision: answer.revision });
      }
      if (answer.changed) this.coordination?.post({ type: 'changed', revision: answer.revision });
    } catch { this.telemetry.failure('leadership'); }
    try {
      if (answer.changed) {
        this.telemetry.event('sync-writer', { durationMs: Math.ceil(answer.measurement.writerMs), queueMs: Math.ceil(answer.measurement.queueMs) });
        await this.refresh({ committed: answer.revision });
        this.scheduleCleanup();
      }
      // An orphan refused whose origin notice is gone is a failure, not a step: no notice an orphan names is ever deleted.
      for (const event of context.telemetry) {
        if (event.event === 'sync-orphan-origin-gone') this.telemetry.failure('orphan-origin-gone');
        else this.telemetry.event(event.event, { ...event, scopeKind: event.kind });
      }
      for (const ended of context.ended) if (ended.outcome === 'refused') this.telemetry.event('sync-refused');
      if (answer.previous !== answer.active) {
        this.doubts.clear();
        this.pullFaults.clear();
        this.peerScopes.clear();
        this.stopNetwork();
        this.coordination?.rekey(answer.active);
      }
      this.armHolds();
    } catch { if (!this.closed) this.telemetry.failure('storage'); }
    if (operation) this.telemetry.event(operation, { outcome: (answer.result?.refused || answer.result?.outcome?.refused) ? 'failed' : answer.result?.complete === false ? 'pending' : 'ok' });
    return answer.result;
  }

  publish({ device, revision }) {
    if (revision < this.revision) return;
    const previous = this.device?.activeReplica;
    this.device = device;
    if (!device.meta.signOut && !this.signOutOpening) { this.releaseSignOut?.(); this.releaseSignOut = null; }
    this.upgradeRequired = device.meta.upgradeStops?.[`${this.appVersion}:${this.registry.version}`] === true;
    this.signingOut = device.meta.signOut?.phase === 'decision';
    if (revision === this.revision && this.snapshot) return;
    this.revision = revision;
    const replica = device.activeReplica;
    this.snapshot = frozen({ revision, replica: replica.id, state: replica.meta.state, account: replica.meta.account ?? null,
      binding: bindingOf(replica), authPaused: replica.meta.authPaused, upgradeRequired: this.upgradeRequired,
      storeCleared: replica.meta.state === 'bound' && device.meta.storeCleared?.account === replica.meta.account,
      connection: this.connection(), registryStop: this.gate.stop });
    for (const observation of [...this.views.values(), ...this.noticeViews.values()]) observation.refresh(replica);
    const unread = unreadNotices(replica, this.registry);
    if (unread === 0) this.reportedUnread = 0;
    else if (unread !== this.reportedUnread && this.telemetry.failure('storage', { readsFailed: unread })) this.reportedUnread = unread;
    if (previous && previous.id !== replica.id) this.emit({ event: 'activeReplicaChanged', previous: previous.id, replica: replica.id });
    // A sign-in or a sign-out, another tab's in-place rebind included, ends every doubt and the socket opened for the binding
    // before it, which opens again for the new one (engine.md §7.9, §7.12).
    if (previous && bindingOf(previous) !== bindingOf(replica)) {
      this.doubts.clear();
      this.pullFaults.clear();
      this.live.stop({ reset: true });
    }
    // The live socket carries whatever cookie the browser holds, so none stays open while a session's end is owed
    // (engine.md §9.1).
    if (this.owedSession(device) !== null) this.live.stop();
    this.notify(this.listeners);
    if (this.upgradeRequired || this.signingOut) this.stopNetwork();
    if (replica.meta.authPaused) this.live.stop();
  }

  governingScopes(device) {
    const governing = this.registry.governingType;
    return governing ? [{ handle: device.activeReplica.storageHandle, scope: `self/${this.registry.productOfScopeKind(governing.scope)}`, type: governing.type }] : [];
  }

  scheduleCleanup() {
    if (this.cleanupTimer || this.closed) return;
    this.cleanupTimer = this.timers.setTimeout(async () => {
      this.cleanupTimer = null;
      try { if (await this.store.cleanup() === 128) this.scheduleCleanup(); }
      catch { if (!this.closed) this.telemetry.failure('storage'); }
    }, 0);
  }

  // Every publication reads every scope the active replica holds rows of, so a view or a read of any scope answers
  // the device's rows whether or not anything observes it; the store shares the rows of a generation it has read. One
  // after this tab's own write at revision `committed` answers from what that write left in the store's memory.
  async refresh({ committed } = {}) {
    try {
      const answer = await this.store.read((device) => {
        const replica = device.activeReplica;
        return [...new Set([...Object.keys(replica.confirmed), ...Object.keys(replica.spentIds)])]
          .map((scope) => ({ handle: replica.storageHandle, scope }));
      }, { committed });
      this.publish(answer);
      if (this.coordination && this.coordination.replica !== this.activeReplica()) this.coordination.rekey(this.activeReplica());
      this.scheduleSender();
      return this.device.activeReplica.id;
    } catch (error) {
      if (!this.closed) this.telemetry.failure('storage');
      throw error;
    }
  }

  notify(listeners, value) {
    for (const listener of listeners) {
      try { listener(value); } catch { this.telemetry.failure('observer'); }
    }
  }

  emit(event) {
    this.notify(this.eventListeners, frozen(structuredClone(event)));
  }

  // A failure of the engine's own step, which no caller hears: the store's own was reported where it happened.
  unheard(error) {
    if (!(error instanceof CommitError && error.kind === 'store')) this.telemetry.failure('storage');
  }

  activeReplica() { return this.device.activeReplica.id; }
  // An opaque string that changes whenever the active replica or the account it is bound to does (engine.md §7.12), or
  // null before the engine's first publication. A caller planning an act across awaits passes it as `commitAct`'s.
  activeBinding() { return this.device ? bindingOf(this.device.activeReplica) : null; }
  // The commit's own clock: the device's, corrected by the server's offset (engine.md §10.4).
  physNow() { return this.now() + this.device.activeReplica.meta.serverOffsetMs; }
  getSnapshot = () => this.snapshot;
  observeEngine = (listener) => { this.listeners.add(listener); return () => this.listeners.delete(listener); };
  onEvent(listener) { this.eventListeners.add(listener); return () => this.eventListeners.delete(listener); }

  // A hold on the scope's observation, which every publication refreshes while any hold is unreleased.
  observe(scope) {
    const known = this.views.get(scope);
    if (known) return known.hold();
    const observation = new ScopeObservation(scope, this.registry, {
      firstPullComplete: (replica) => firstPullComplete(replica, scope, this.scopes(replica)),
      notify: (listeners) => this.notify(listeners),
      idle: () => { if (this.views.get(scope) === observation) this.views.delete(scope); } });
    observation.refresh(this.device.activeReplica);
    this.views.set(scope, observation);
    return observation.hold();
  }

  // A hold on one product's notices in every scope (engine.md §7.6), published again whenever they change.
  observeNotices(product) {
    const known = this.noticeViews.get(product);
    if (known) return known.hold();
    const observation = new ProductNotices(product, this.registry, {
      notify: (listeners) => this.notify(listeners),
      idle: () => { if (this.noticeViews.get(product) === observation) this.noticeViews.delete(product); } });
    observation.refresh(this.device.activeReplica);
    this.noticeViews.set(product, observation);
    return observation.hold();
  }

  connection() {
    if (!this.online) return 'offline';
    return this.unreachable ? 'unreachable' : 'online';
  }

  // Whether the server answers, learned from each request a tab makes, the engine's own and the session owner's reads of
  // the account, and told to the other tabs: a signed-out engine sends nothing of its own, so the reads are all it hears.
  answered(answered, { told = false } = {}) {
    if (this.unreachable === !answered) return;
    this.unreachable = !answered;
    if (!told) this.coordination?.post({ type: 'connection', unreachable: this.unreachable });
    this.tellStatus();
  }

  // The snapshot again, where what the engine holds in memory alone changed: its connection or its registry stop.
  tellStatus() {
    if (!this.snapshot) return;
    if (this.snapshot.connection === this.connection() && this.snapshot.registryStop === this.gate.stop) return;
    this.snapshot = frozen({ ...this.snapshot, connection: this.connection(), registryStop: this.gate.stop });
    this.notify(this.listeners);
  }

  async start() {
    if (this.started || this.closed) return;
    this.started = true;
    this.gate.start(this.monotonic());
    // Every start, a restore's included, reaches each scope's head anew: what was pulled before it proves nothing now.
    this.startedAt = this.now();
    this.pulledWhole = { binding: null, scopes: new Set() };
    try { this.coordination = new TabLeadership({ locks: this.navigator?.locks, names: this.store.name.locks(this.store.version),
      visible: this.visible, ...this.leadershipOptions,
      readReplica: () => this.refresh(), onLeader: (leader) => {
        this.leader = leader;
        this.telemetry.event('sync-leader', { outcome: leader ? 'acquired' : 'released' });
        if (leader) { this.kick(); this.kickHello(); this.armReconcile(); }
        else { this.timers.clearTimeout(this.reconcileTimer); this.stopNetwork(); }
      }, onMessage: (message) => this.peerMessage(message),
      onFailure: (operation) => this.telemetry.failure(operation) }); }
    catch (error) { this.telemetry.failure('leadership'); this.started = false; throw error; }
    let first;
    try { first = await this.coordination.start(this.activeReplica()); }
    catch (error) { this.telemetry.failure('leadership'); this.started = false; throw error; }
    if (this.closed) return;
    if (first) await this.write(null, (device, ctx) => engineStart(device, ctx));
    this.installLifecycle();
    this.requestPersistence();
    this.telemetry.event('sync-start', { outcome: 'ok' });
    // Requests still waiting at engine start stay visible: how many wait, and the oldest one's age.
    const unsettled = this.device.activeReplica.inverses.filter(({ state }) => state !== 'settled');
    if (first && unsettled.length) {
      this.telemetry.event('sync-inverse', { outcome: 'pending', waiting: unsettled.length,
        ageMs: Math.max(0, this.now() - Math.min(...unsettled.map(({ requestedAt }) => requestedAt))) });
    }
    this.armHolds();
    await this.endOwedSession();
    this.kick();
    this.kickHello();
  }

  requestPersistence() {
    if (this.persistenceRequested) return;
    this.persistenceRequested = true;
    if (!this.navigator?.storage?.persist) { this.telemetry.event('sync-persist', { outcome: 'unavailable' }); return; }
    try {
      Promise.resolve(this.navigator.storage.persist()).then((granted) =>
        this.telemetry.event('sync-persist', { outcome: granted ? 'ok' : 'denied' }))
        .catch(() => this.telemetry.failure('storage'));
    } catch { this.telemetry.failure('storage'); }
  }

  peerMessage(message) {
    if (message.type === 'upgrade') { this.refresh().catch(() => {}); return; }
    // The leader tells of a pull after the writes that stored it, so the store is read again before the scope counts as there.
    if (message.type === 'pulled') {
      this.refresh().then(() => this.reachedHead(message.binding, message.scopes, message.asked)).catch(() => {});
      return;
    }
    if (message.type === 'connection') { this.answered(!message.unreachable, { told: true }); return; }
    if (message.type === 'registry') { this.heardRegistry(message.stop); return; }
    const previous = ['scopes', 'bye'].includes(message.type) ? this.scopes() : [];
    if (message.type === 'scopes') this.peerScopes.set(message.tab, new Set(message.scopes));
    if (message.type === 'bye') this.peerScopes.delete(message.tab);
    if (message.type === 'hello' || message.type === 'visible') this.announceScopes();
    if (message.type === 'activeReplicaChanged') {
      this.doubts.clear();
      this.pullFaults.clear();
      this.peerScopes.clear();
      this.stopNetwork();
    }
    if (['changed', 'activeReplicaChanged', 'scopes', 'bye'].includes(message.type)) {
      this.refresh().then(async () => {
        if (this.closed) return;
        if (previous.length) await this.write(null, (device, ctx) => {
          const replica = device.activeReplica;
          const current = this.scopes(replica);
          for (const scope of previous) if (!current.includes(scope)) unsubscribe(replica, ctx, scope);
        });
        this.armHolds(); this.kick();
      }).catch(() => { if (!this.closed) this.telemetry.failure('storage'); });
    }
  }

  announceScopes() {
    this.coordination?.post({ type: 'scopes', scopes: [...this.openScopes] });
  }

  // Scopes a pull asked for after this engine started has brought to their head, under the binding they were pulled for: by this
  // tab's own pulls, and by the leader's as it tells them (engine.md §7.8, §7.9). Observers hear of a scope newly there.
  reachedHead(binding, scopes, asked) {
    if (!this.started || asked < this.startedAt) return;
    if (this.pulledWhole.binding !== binding) this.pulledWhole = { binding, scopes: new Set() };
    const reached = scopes.filter((scope) => !this.pulledWhole.scopes.has(scope));
    for (const scope of reached) this.pulledWhole.scopes.add(scope);
    if (reached.length) this.notify(this.listeners);
  }

  // Whether `scope` has been pulled whole, to its head, since this engine started, under the binding active now.
  pulledSinceStart(scope) {
    return this.started === true && this.pulledWhole.binding === this.activeBinding() && this.pulledWhole.scopes.has(scope);
  }

  // The trees products hold open with `subscribe`, in this tab and its peers.
  opened() {
    return [...this.openScopes, ...[...this.peerScopes.values()].flatMap((set) => [...set])];
  }

  scopes(replica = this.device.activeReplica) {
    return subscriptionsOf(replica, this.registry, this.products, this.opened());
  }

  // Reconciles the replica's subscription set (engine.md §7.9), first forgetting the `not-found` of every tree no product
  // holds open and no entry writes: the end a reader's tree leaves. A `gone` ends the account's own tree, and stays.
  reconcileSet(replica, ctx) {
    forgetClosedTrees(replica, this.opened());
    const scopes = this.scopes(replica);
    reconcile(replica, ctx, scopes);
    return scopes;
  }

  // Each subscribe holds the tree open, and each unsubscribe lets one holder go: the tree stays open until its last
  // holder leaves. The holders share one opening, which ends with the last of them, and a scope opens only under the
  // opening its subscribe began in: when every holder leaves before the subscribe resolves, the scope stays closed,
  // neither pulled nor followed.
  async subscribe(scope) {
    if (this.registry.scopeKindOf(scope) !== 'tree') throw new CommitError('only readable trees may be opened');
    const opening = this.openings.get(scope) ?? { holders: 0 };
    opening.holders += 1;
    this.openings.set(scope, opening);
    const result = await this.write(null, (device) => subscribe(device.activeReplica, scope));
    if (result !== 'gone' && this.openings.get(scope) === opening) this.openScopes.add(scope);
    this.announceScopes();
    for (const observation of this.views.values()) observation.refresh(this.device.activeReplica);
    const overlay = `self/overlay/${scope.slice('tree/'.length)}`;
    this.kickPull(this.scopes().filter((candidate) => candidate === scope || candidate === overlay));
    return result;
  }

  async unsubscribe(scope) {
    const opening = this.openings.get(scope);
    if (opening) opening.holders -= 1;
    if (opening?.holders > 0) return;
    this.openings.delete(scope);
    this.openScopes.delete(scope);
    this.announceScopes();
    this.kickPull();
    await this.write(null, (device, ctx) => { this.reconcileSet(device.activeReplica, ctx); });
  }

  // A caller that must know its gesture id before the commit (the domain kit's runner) mints it here and
  // passes it as `opts.gestureId`.
  newGestureId() { return crypto.randomUUID(); }

  freshness(scope, replica = this.device.activeReplica) {
    const reading = this.reading();
    const sample = replica.meta.clockReading;
    const syncLive = Boolean(replica.id === this.device.activeReplica.id && this.canSync()
      && !this.signOutOpening && !this.device.meta.signOut
      && this.live.socket?.readyState === 1 && this.live.following.has(scope)
      && firstPullComplete(replica, scope, this.scopes(replica))
      && replica.meta.offsetSamples.length > 0 && sample !== undefined
      && !Offset.jumped(sample, reading, this.limits));
    return { syncLive, serverNow: syncLive ? reading.wall + replica.meta.serverOffsetMs : null };
  }

  // Confirmed rows and reconciliation metadata must come from the same replica as a commit's views. A confirmed row is
  // copied when a reader asks for it, so a read of a large scope costs what it reads; it keeps the row's `seq`, `rc`
  // and `ru`, the server's order and receipt times of it, and the `rev` of each text it holds.
  readMetadata(scope, replica = this.device.activeReplica, actor = this.actor) {
    const record = replica.cursorOf(scope);
    const cursor = Cursor.decode(record.cursor);
    const clean = cursor?.e === replica.meta.serverEpoch && cursor?.m === 'live' && cursor.k === undefined
      && !record.behind && record.digestStop === undefined && !record.mismatchReset && !replica.staging[scope];
    return {
      confirmed: { get: (key) => {
        const row = replica.confirmed[scope]?.[key];
        if (row === undefined) return undefined;
        const server = Object.fromEntries(['seq', 'rc', 'ru'].filter((part) => row[part] !== undefined).map((part) => [part, row[part]]));
        const rev = Object.fromEntries(Object.entries(row.x ?? {}).map(([name, text]) => [name, text.rev]));
        return structuredClone({ ...viewRecord(row), ...server, ...(row.x ? { rev } : {}) });
      } },
      freshness: this.freshness(scope, replica),
      spent: replica.spentRows(scope),
      devices: structuredClone(replica.deviceRows(this.registry.productOfRef(scope))),
      firstPullComplete: firstPullComplete(replica, scope, this.scopes(replica)),
      replica: replica.meta.replica,
      binding: bindingOf(replica),
      actor,
      isAnonymous: replica.meta.state === 'anon',
      commands: replica.entries(scope).filter((entry) => entry.intent.cmd !== undefined).map((entry) => ({
        gestureId: entry.gestureId,
        command: structuredClone(entry.intent.cmd),
        canSupersede: replica.meta.state === 'anon' && ['held', 'ready'].includes(entry.state) && entry.n === undefined,
        isAdmitted: entry.state === 'acked',
      })),
      // The gestures signed out that write a record, oldest first, none of which was ever sent (§7.1 step 4).
      unsentWrites: { get: (key) => {
        if (replica.meta.state !== 'anon') return [];
        const writing = replica.entries(scope).filter((entry) => (entry.intent.d ?? []).some((delta) => recordKey(delta.t, delta.id) === key));
        return [...new Set(writing.map((entry) => entry.gestureId))];
      } },
      checkpoint: { epoch: replica.meta.serverEpoch, cleanSeq: clean ? cursor.s : null },
    };
  }

  // The read-and-commit body (§7.12) also reads, in its transaction, the product's device rows and the
  // scope's reconciliation metadata. The body's own throw is the caller's (§7.1), unreported. A commit lands only under
  // the binding that stood when it was called, so one the back/forward cache held while another tab moved the seat
  // throws `ReplicaChanged` and lands in no other seat.
  async commit(scope, changes, opts) {
    const binding = this.activeBinding();
    let prepared, didPrepare = false;
    const result = await this.write('sync-commit', (device, ctx) => {
      const replica = device.activeReplica;
      const read = typeof changes === 'function'
        ? (views) => {
          if (!didPrepare) { prepared = changes({ ...views, ...this.readMetadata(scope, replica, ctx.actor) }); didPrepare = true; }
          return prepared;
        }
        : changes;
      const committed = commit(replica, ctx, scope, read, opts);
      return typeof changes === 'function' ? { ...committed, outcome: withRelease(replica, committed.outcome) } : withRelease(replica, committed);
    }, [scope], { binding });
    this.requestPersistence();
    this.kick();
    return result;
  }

  async undo(gestureId) {
    const result = await this.write('sync-undo', (device, ctx) => undo(device.activeReplica, this.registry, ctx.ended, gestureId));
    this.kick();
    return result;
  }

  // K-3 (engine.md §7.3 Undo of an act): the inverse of a journaled act, reserved in one transaction over the
  // scopes its sources and held entries wrote. Its event carries the result's kind as an outcome, nothing more.
  async requestInverse(actId, slots) {
    const replica = this.device.activeReplica;
    const act = replica.journal.find((candidate) => candidate.actId === actId);
    const cancellation = replica.cancellations.find((candidate) => candidate.inverseActId === actId);
    const scopes = [...new Set([
      ...(act?.sourceEntries ?? []).map((source) => source.originScope),
      ...(cancellation?.units ?? []).map((unit) => (unit.target ?? unit.record).scope),
      ...replica.entries().filter((entry) => entry.gestureId === actId).flatMap((entry) => effectsOf(entry).map(({ scope }) => scope)),
    ])];
    let result;
    try {
      result = await this.write(null, (device, ctx) => requestInverse(device.activeReplica, ctx, actId, slots), scopes);
    } catch (error) {
      this.telemetry.event('sync-inverse', { outcome: 'failed' });
      throw error;
    }
    this.telemetry.event('sync-inverse', { outcome: { cancelled: 'ok', settled: 'ok', pending: 'pending', unavailable: 'unavailable' }[result.kind] });
    this.kick();
    return result;
  }

  readInverseResult(requestId) {
    return readInverseResult(this.device.activeReplica, requestId);
  }

  releaseReversibleAct(actId) {
    return this.write(null, (device) => releaseReversibleAct(device.activeReplica, actId));
  }

  // `binding` is the `activeBinding()` the caller planned the act under, across awaits outside this transaction, and the
  // one standing when it is called where the caller names none: the act commits only while it stands, and otherwise
  // throws `ReplicaChanged` before its prepare callback runs.
  async commitAct(prepare, segment, { binding = this.activeBinding() } = {}) {
    if (typeof prepare !== 'function') {
      const segments = prepare;
      const options = segment ?? {};
      prepare = () => ({ request: segments === null ? null : { scopes: segments.map((item) => item.scope), hold: segments.some((item) => item.opts?.hold), ...options }, value: segments });
      segment = (values, index) => values[index];
    }
    const act = new ActCommit();
    const scopes = [];
    const result = await this.write('sync-commit', (device, ctx) => {
      ctx.opaqueID = () => this.newGestureId();
      ctx.metadata = (replica, scope) => this.readMetadata(scope, replica, act.actor ?? ctx.actor);
      const result = act.advance(device.activeReplica, ctx, (context) => {
        const prepared = prepare(context);
        if (prepared?.then) throw new CommitError('an act prepare callback is synchronous');
        return prepared;
      }, (value, index, context) => {
        const gesture = segment(value, index, context);
        if (gesture?.then) throw new CommitError('an act segment callback is synchronous');
        return gesture;
      });
      scopes.push(...act.prepared.request?.scopes ?? []);
      return result;
    }, scopes, { binding });
    this.requestPersistence(); this.kick();
    return result;
  }

  async release(localId) {
    await this.write('sync-release', (device, ctx) => {
      const entry = device.activeReplica.entry(localId);
      return entry ? release(device.activeReplica, this.registry, ctx.ended, entry) : false;
    });
    this.kick();
  }

  // Every notice of `ids` the replica holds is dismissed in one write (engine.md D-17); true iff any was. With `when`, only
  // while it holds of the metadata of `scope` as the write reads it.
  dismissNotices(ids, { scope, when } = {}) {
    return this.write(null, ({ activeReplica: replica }) => {
      if (when && !when(this.readMetadata(scope, replica))) return false;
      const dismissed = ids.filter((id) => dismiss(replica, this.registry, id));
      return dismissed.length > 0;
    }, scope === undefined ? [] : [scope]);
  }

  // The active replica's device rows of `product`, as the engine published them: frozen, and the same object while they
  // stand (engine.md §2.5).
  readDeviceRows(product) {
    return frozen(this.device.activeReplica.device[product] ?? {});
  }

  // Every device row of `product`'s kind `row`, matched by the registry's `keyPattern`, dropped from every replica of the
  // device, a dormant one's included, in one write (engine.md §2.5).
  async dropDeviceRows(product, row) {
    const declared = this.registry.products[product]?.device?.[row];
    if (!declared) throw new CommitError(`${product} declares no device row ${row}`);
    const pattern = new RegExp(declared.keyPattern, 'u');
    await this.write(null, (device) => {
      for (const replica of device.replicas) {
        const rows = replica.device[product] ?? {};
        for (const key of Object.keys(rows)) if (pattern.test(key)) delete rows[key];
      }
    });
  }

  // What the anon replica holds and writes, for a product that keeps what stays with whoever is at the browser next: the
  // scopes it holds rows of or its entries write, and the records `{scope, t, id}` they write. Empty without an anon replica.
  anonymousRecords() {
    const anon = this.device.anonReplica();
    const { scopes, records } = writtenBy(anon?.entries() ?? []);
    return { scopes: [...new Set([...Object.keys(anon?.confirmed ?? {}), ...scopes])], records };
  }

  // What each entry a sign-in or a sign-out question counts writes, in the order the device committed them: its gesture, its
  // scopes and its records `{scope, t, id}`. `localIds` are a question's `counted`; one the active replica no longer holds
  // is not among them.
  countedWrites(localIds) {
    const counted = new Set(localIds);
    return this.device.activeReplica.entries().filter((entry) => counted.has(entry.localId))
      .map((entry) => ({ gestureId: entry.gestureId, ...writtenBy([entry]) }));
  }

  // An id of `type` by its registry `mint` (engine.md D-8), drawn again while `taken` has it. A caller inside a commit or an
  // act passes the ids of the view it was handed, which its scope and the act so far already bind.
  recordId(type, taken) {
    const definition = this.registry.type(type);
    if (!definition?.mint) throw new CommitError(`${type} mints no ids`);
    let id = mintId(definition, this.draw);
    while (taken.has(id)) id = mintId(definition, this.draw);
    return id;
  }

  armHolds() {
    this.timers.clearTimeout(this.holdTimer);
    if (this.closed || !this.device) return;
    const held = this.device.replicas.flatMap((replica) => replica.outbox.filter((entry) => entry.state === 'held'));
    if (!held.length) return;
    const delay = Math.max(0, Math.min(...held.map((entry) => entry.releaseAt)) - this.now());
    this.holdTimer = this.timers.setTimeout(() => {
      this.write('sync-release', (device, ctx) => {
        for (const replica of device.replicas) releaseDue(replica, this.registry, ctx.ended, ctx.deviceNow);
      }).then(() => this.kick()).catch((error) => this.unheard(error));
    }, delay);
  }

  canSync() {
    return this.started && this.leader && !this.closed && this.online && !this.upgradeRequired && !this.gate.holds()
      && !this.device.activeReplica.meta.authPaused && !this.signOutPaused(this.device);
  }

  // Why a hello stopped the whole store, held in memory alone, or null.
  get registryStop() {
    return this.gate.stop;
  }

  // While the gate holds, the store sends no pull, push or live upgrade: only hello, which its leader says (`greet`).
  mayGreet() {
    return this.started && this.leader && !this.closed && this.online && !this.upgradeRequired;
  }

  // A start, a foreground and a reconnect each say hello at once; any other kick only re-arms the one waiting.
  kickHello() {
    this.gate.kick(this.monotonic());
    this.scheduleHello();
  }

  // The gate's hello is due only while the store has something to ask: a scope to pull, as every bound replica has, or a stop
  // to clear. A signed-out browser that holds no tree open asks the server nothing.
  scheduleHello() {
    this.timers.clearTimeout(this.helloTimer);
    if (!this.gate.holds() || this.gate.greeting || !this.mayGreet()) return;
    if (this.gate.stop === null && this.scopes().length === 0) return;

    this.helloTimer = this.timers.setTimeout(() => this.greet().catch(() => {}), Math.max(0, this.gate.dueAt() - this.monotonic()));
  }

  // The hello a held store says, alone. One that names the registry ends the hold and sends what waited; one that names
  // another, or none, stops the store and applies nothing of itself. Any other answer, or none, is said again after a
  // backoff, as the sender says its own.
  async greet() {
    if (!this.mayGreet() || !this.gate.due(this.monotonic())) return;
    this.gate.greeting = true;
    const binding = this.activeBinding();
    let heard = 'nothing';
    try {
      const { response, timing } = await this.request('hello');
      heard = await this.hearHello(response);
      if (heard === 'named' || (heard === 'unnamed' && this.device.activeReplica.isUnauthenticated(response))) {
        await this.write(null, (device, ctx) => { onHello(device.activeReplica, ctx, response, timing); }, [], { binding })
          .catch((error) => { if (!(error instanceof ReplicaChanged)) throw error; });
      }
    } catch (error) {
      if (error?.name !== 'AbortError' && !(error instanceof CommitError && error.kind === 'store') && this.mayGreet())
        this.telemetry.failure('transport');
    } finally {
      this.gate.greeting = false;
      if (heard === 'unnamed' || heard === 'nothing') this.gate.backoff(this.monotonic(), this.draw);
      this.scheduleHello();
    }
  }

  // What a hello's answer tells the store, for every hello it says (`greet`, `send`, `askSignIn`): `stopped` when it names
  // another registry, or none, which stops the whole store; `upgrade` when the server needs a newer bundle; `named` for
  // any other 200, which opens the gate; `unnamed` for an answer of another status, which leaves the gate as it stands.
  async hearHello(response) {
    if (response.status === 426) return 'upgrade';
    const stop = helloStop(this.registry, response);
    if (stop) {
      this.stopOnRegistry(stop);
      return 'stopped';
    }

    this.validateResponse('hello', response);
    if (response.status !== 200) return 'unnamed';
    if (response.body.minSchema > this.registry.version) {
      await this.upgrade();
      return 'upgrade';
    }

    this.registryNamed();
    return 'named';
  }

  // A hello stopped the whole store: the stop is filed once, as it begins, told to every tab of the store, and the store
  // sends nothing but hello, after a backoff, until one names the registry.
  stopOnRegistry(stop) {
    const began = this.gate.stopped(stop);
    this.gate.backoff(this.monotonic(), this.draw);
    this.stopNetwork();
    this.tellStatus();
    if (began) this.telemetry.failure('registry', stop);
    this.coordination?.post({ type: 'registry', stop });
    this.scheduleHello();
  }

  // A 200 hello named the registry: the gate opens, every tab hears a stop clear, and what waited is sent.
  registryNamed() {
    const cleared = this.gate.stop !== null;
    const held = this.gate.named(this.monotonic());
    this.tellStatus();
    if (cleared) this.coordination?.post({ type: 'registry', stop: null });
    if (held) this.kick();
  }

  // The leader's word on the store's registry: a stop its hello heard, which this tab files once as well, or its clear.
  heardRegistry(stop) {
    if (stop === null) this.gate.named(this.monotonic());
    else if (this.gate.stopped(stop)) this.telemetry.failure('registry', stop);
    this.tellStatus();
  }

  signOutPaused(device) {
    const session = device.meta.signOut;
    return !!session && (session.phase !== 'flush' || this.now() >= session.deadline);
  }

  armReconcile() {
    this.timers.clearTimeout(this.reconcileTimer);
    if (!this.started || !this.leader || this.closed) return;
    this.reconcileTimer = this.timers.setTimeout(async () => {
      try {
        await this.refresh();
        const session = this.device.meta.signOut;
        if (session) {
          const { held } = await this.navigator.locks.query();
          const alive = held.some((lock) => lock.name === session.lock);
          const resumed = await this.write(null, (device) => {
            if (device.meta.signOut?.lock !== session.lock) return false;
            if (!alive) { delete device.meta.signOut; return true; }
            else if (session.phase === 'flush' && (this.now() >= session.deadline
              || !device.activeReplica.outbox.some((entry) => ['ready', 'sent'].includes(entry.state))))
              device.meta.signOut.phase = 'decision';
            return false;
          });
          if (resumed) this.kick();
        }
        this.scheduleSender();
      } catch { if (!this.closed) this.telemetry.failure('storage'); }
      finally { this.armReconcile(); }
    }, 1000);
  }

  kick() {
    this.wait.kick(this.monotonic());
    this.kickPull();
    this.scheduleSender();
  }

  // A round reads the store, so one is armed only while there is work to send, or while a sign-out's flush waits for
  // the round that finds nothing to send and so ends it.
  scheduleSender() {
    this.timers.clearTimeout(this.senderTimer);
    const flushing = this.device.meta.signOut?.phase === 'flush';
    if (!this.canSync() || this.sending || this.device.activeReplica.meta.state !== 'bound'
      || (!flushing && !hasWorkToSend(this.device.activeReplica, this.registry))) return;
    const delay = Math.max(0, this.wait.until - this.monotonic(), (this.helloRetryAt ?? 0) - this.monotonic(), (this.device.activeReplica.meta.pushRetryAt ?? 0) - this.now());
    this.senderTimer = this.timers.setTimeout(() => this.send().catch(() => {}), delay);
  }

  // The anon replica asks without a credential, so a cookie no live session holds costs it nothing (engine.md §9.1). Only a
  // sign-in's question to its service, asked while that replica is active, names the session the browser holds (`asSession`).
  async request(endpoint, body, { asSession = false, ...options } = {}) {
    const controller = new AbortController();
    this.inFlight.add(controller);
    try {
      const { device } = await this.store.read([]);
      if (this.closed || controller.signal.aborted || (endpoint !== 'hello' && (!this.online || !this.leader)))
        throw new DOMException('sync stopped', 'AbortError');
      if (device.meta.upgradeStops?.[`${this.appVersion}:${this.registry.version}`] === true)
        return { response: { status: 426 }, timing: {} };
      if (endpoint !== 'hello' && this.signOutPaused(device)) throw new Error('sync paused');
      let answer;
      try {
        answer = await this.transport.request(endpoint, body, { ...options, signal: controller.signal,
          anonymous: !asSession && device.activeReplica.meta.state === 'anon' });
      } catch (error) {
        if (!controller.signal.aborted && error?.name !== 'AbortError') this.answered(false);
        throw error;
      }
      this.answered(!(answer.response.status >= 500));
      if (answer.response.status === 200) this.pullFaults.served(this.monotonic());
      if (answer.response.status === 426) await this.upgrade();
      return answer;
    } finally { this.inFlight.delete(controller); }
  }

  validateResponse(endpoint, response, request) {
    if (endpoint === 'push' && response.status === 409 && response.body?.as === request.account
      && response.body?.error !== 'account-mismatch') validatePushEnvelope(response);
    if (response.status !== 200) return;
    const body = response.body;
    const expectedAccount = endpoint === 'push' ? request.account : this.device.activeReplica.meta.account;
    if (expectedAccount !== undefined && body?.as !== expectedAccount && endpoint !== 'hello') return;
    const integer = (value) => Number.isSafeInteger(value) && value >= 0;
    const valid = (condition) => { if (!condition) throw new Error('invalid sync response'); };
    valid(body && integer(body.serverTime) && typeof body.epoch === 'string' && body.epoch.length > 0);
    if (endpoint === 'hello') {
      valid(integer(body.schema) && integer(body.minSchema));
      return;
    }
    if (endpoint === 'push') {
      validatePushEnvelope(response);
      valid(integer(body.lastN) && Array.isArray(body.results));
      const numbers = new Set();
      for (const result of body.results) {
        valid(integer(result.n) && result.n > 0 && !numbers.has(result.n)
          && request.intents.some((intent) => intent.n === result.n));
        numbers.add(result.n);
        valid(result.s === 'ok' ? integer(result.seq) : result.s === 'refused' && typeof result.code === 'string');
        if (result.write !== undefined) {
          valid(Array.isArray(result.write));
          for (const write of result.write) {
            valid(this.registry.type(write.t) && write.id !== undefined && (write.born === undefined || Stamp.isValid(write.born)));
            valid(Object.values(write.f ?? {}).every((stamp) => Stamp.isValid(stamp)));
          }
        }
      }
      if (body.retry) valid(integer(body.retry.n) && integer(body.retry.retryAfterMs));
      return;
    }
    valid(Array.isArray(body.pages) && body.pages.length === request.scopes.length);
    const scopes = new Set();
    for (const page of body.pages) {
      valid(request.scopes.some(({ scope }) => scope === page.scope) && !scopes.has(page.scope));
      scopes.add(page.scope);
      valid(['rows', 'reset', 'gone', 'not-found'].includes(page.kind));
      if (page.kind !== 'rows') continue;
      valid(Array.isArray(page.rows) && typeof page.more === 'boolean' && integer(page.seq)
        && /^[0-9a-f]{64}$/.test(page.digest) && Cursor.decode(page.cursor)?.e === body.epoch);
      for (const row of page.rows) {
        valid(this.registry.type(row.t) && row.id !== undefined && integer(row.seq));
        if (row.life) valid(['alive', 'dead'].includes(row.life[0]) && Stamp.isValid(row.life[1]));
        if (row.born !== undefined) valid(Stamp.isValid(row.born));
        valid(Object.values(row.f ?? {}).every((register) => Array.isArray(register) && register.length === 2 && Stamp.isValid(register[1])));
        valid(Object.values(row.x ?? {}).every((text) => text && typeof text.text === 'string' && integer(text.rev)));
      }
    }
  }

  // One sender round (engine.md §7.4): a hello, then a push of what the replica numbers. A round with nothing to push
  // asks nothing and waits for a kick; one that pushed, failed its hello, was overtaken by a change of the replica or
  // waits out the server's retry goes again.
  async send({ leave = false } = {}) {
    if (!this.canSync() || this.sending || (!leave && !this.wait.due(this.monotonic()))
      || (leave && !this.wait.leaveMayPush(this.monotonic())) || (this.helloRetryAt ?? 0) > this.monotonic()) return;
    this.sending = true;
    let request;
    let handle;
    let again = false;
    try {
      const { device: before } = await this.store.read([]);
      const seat = before.activeReplica;
      const generation = before.meta.authGeneration;
      const network = this.networkGeneration;
      const lifecycle = this.lifecycleGeneration;
      const epoch = seat.meta.serverEpoch;
      if (seat.meta.state !== 'bound' || seat.meta.authPaused || this.signOutPaused(before) || !hasWorkToSend(seat, this.registry)) return;
      const hello = await this.request('hello');
      const heard = await this.hearHello(hello.response);
      if (heard === 'stopped' || heard === 'upgrade') return;
      const current = (device) => this.canSync() && network === this.networkGeneration && lifecycle === this.lifecycleGeneration
        && device.meta.authGeneration === generation && device.activeReplica.storageHandle === seat.storageHandle
        && device.activeReplica.id === seat.id && device.activeReplica.meta.account === seat.meta.account
        && device.activeReplica.meta.serverEpoch === epoch
        && device.activeReplica.meta.state === 'bound' && !device.activeReplica.meta.authPaused && !this.signOutPaused(device);
      const ready = await this.write(null, (device, ctx) => {
        if (!current(device)) return false;
        if (hello.response.status === 200 || device.activeReplica.isUnauthenticated(hello.response)) onHello(device.activeReplica, ctx, hello.response, hello.timing);
        return !device.activeReplica.meta.authPaused && hello.response.status === 200
          && hello.response.body?.as === seat.meta.account && hello.response.body.schema >= this.registry.minVersion;
      });
      if (!ready) {
        again = true;
        if (!current(this.device)) return;
        this.wait.backoff(this.monotonic(), this.draw, { liveHint: this.liveHint() });
        this.helloRetryAt = Math.max(this.wait.until, this.monotonic() + this.limits.BACKOFF_BASE_MS,
          this.monotonic() + Math.max(0, hello.response.status === 503 ? hello.response.body?.retryAfterMs ?? 0 : 0));
        return;
      }
      this.helloRetryAt = null;
      request = await this.write(null, (device, ctx) => {
        handle = device.activeReplica.storageHandle;
        if (!current(device) || (device.activeReplica.meta.pushRetryAt ?? 0) > this.now()) {
          again = true;
          return null;
        }
        if (device.meta.upgradeStops?.[`${this.appVersion}:${this.registry.version}`] === true) return null;
        return structuredClone(nextPush(device.activeReplica, ctx, this.pushLimit ? { limit: this.pushLimit } : {}));
      });
      if (!request) return;
      again = true;
      if (leave) {
        while (request.intents.length && bodyBytes(request) > this.limits.KEEPALIVE_BYTES) request.intents.pop();
        if (!request.intents.length) return;
      }
      const { response, timing } = await this.request('push', request, { keepalive: leave });
      if (response.status === 426) return;
      this.validateResponse('push', response, request);
      if (response.status === 200) await this.pushResults(handle, request, response, timing);
      else {
        const outcome = await this.write(null, (device, ctx) => {
          const replica = device.replicas.find((replica) => replica.storageHandle === handle);
          if (replica?.id === request.replica) return onPushResponse(replica, ctx, request, response, timing);
        });
        this.pushLimit = outcome?.limit;
      }
      if (response.status === 503 || response.body?.retry) await this.write(null, (device) => {
        const replica = device.replicas.find((replica) => replica.storageHandle === handle);
        if (replica?.id === request.replica) replica.meta.pushRetryAt = Math.max(replica.meta.pushRetryAt ?? 0,
          this.now() + Math.max(0, response.body?.retry?.retryAfterMs ?? response.body?.retryAfterMs ?? 0));
      });
      const time = this.monotonic();
      const hint = { liveHint: this.liveHint() };
      if (response.status === 503) this.wait.unavailable(time, Math.max(0, response.body?.retryAfterMs ?? 0), this.draw, hint);
      else if (response.status === 200) {
        this.wait.results(response.body.results.map((result) => result.code ?? 'ok'), time, this.draw, hint);
        if (response.body.retry) this.wait.retry(time, response.body.retry.retryAfterMs);
        this.pushLimit = null;
        this.kickPull();
      } else if (![400, 401, 409, 413].includes(response.status)) this.wait.backoff(time, this.draw, hint);
    } catch (error) {
      if (this.canSync()) {
        if (error instanceof ProductHookFailure || error instanceof DeviceHookError) this.telemetry.failure('hook');
        else if (!(error instanceof CommitError && error.kind === 'store')) this.telemetry.failure('transport');
        this.wait.backoff(this.monotonic(), this.draw, { liveHint: this.liveHint() });
      }
    } finally {
      this.sending = false;
      if (this.device.meta.signOut?.phase === 'flush' && this.leader) {
        await this.write(null, (device) => {
          const session = device.meta.signOut;
          if (session?.phase === 'flush' && (this.now() >= session.deadline
            || !request || !device.activeReplica.outbox.some((entry) => ['ready', 'sent'].includes(entry.state))))
            session.phase = 'decision';
        }).catch(() => {});
      }
      if (again) this.scheduleSender();
    }
  }

  // A 200's results, in batches after one transaction that checks every receipt, takes the offset sample and
  // notes the unreadable results, which still acknowledge their entries (engine.md §7.4).
  async pushResults(handle, request, response, timing) {
    const unreadable = await this.write(null, (device, ctx) => {
      const replica = device.replicas.find((replica) => replica.storageHandle === handle);
      if (!replica || replica.id !== request.replica) return null;
      if (replica.isUnauthenticated(response)) { replica.meta.authPaused = true; return null; }
      const found = validatePushReceipts(replica, this.registry, response.body);
      replica.takeOffsetSample(response.body.serverTime, timing, this.limits);
      if (found.size) ctx.telemetry.push({ event: 'sync-push-malformed' });
      return found;
    });
    if (!unreadable) return;
    const results = [...response.body.results].sort((a, b) => a.n - b.n);
    for (let index = 0; index < Math.max(1, results.length); index++) {
      await this.write(null, (device, ctx) => {
        const replica = device.replicas.find((replica) => replica.storageHandle === handle);
        if (!replica || replica.id !== request.replica) return;
        if (replica.meta.serverEpoch !== null && replica.meta.serverEpoch !== response.body.epoch) {
          if (!replica.entries().some((entry) => entry.state === 'acked' && entry.resultEpoch !== response.body.epoch)) {
            for (const result of results) {
              if (result.s !== 'ok') continue;
              hooked(this.onPushResult)(new PushAnswer(replica, result, response.body.epoch, this.registry));
              applyPushResult(replica, ctx, result, response.body, unreadable);
            }
          }
          epochChange(replica, ctx, response.body.epoch);
          return;
        }
        if (results[index]) {
          hooked(this.onPushResult)(new PushAnswer(replica, results[index], response.body.epoch, this.registry));
          applyPushResult(replica, ctx, results[index], response.body, unreadable);
        }
        if (index === results.length - 1 || results.length === 0) {
          replica.meta.serverEpoch ??= response.body.epoch;
          replica.meta.ackThrough = results.at(-1)?.n ?? replica.meta.ackThrough;
        }
      });
    }
  }

  kickPull(scopes = this.scopes()) {
    for (const scope of scopes) this.pullDirty.add(scope);
    this.pullWait.kick(this.monotonic());
    this.schedulePull();
    this.scheduleHello();
  }

  schedulePull() {
    this.timers.clearTimeout(this.pullTimer);
    if (!this.canSync() || this.pulling) return;
    this.pullTimer = this.timers.setTimeout(() => this.pull().catch(() => {}), Math.max(0, this.pullWait.until - this.monotonic()));
  }

  async pull() {
    if (!this.canSync() || this.pulling) return;
    this.pulling = true;
    let request;
    let seat;
    try {
      request = await this.write(null, (device, ctx) => {
        const replica = device.activeReplica;
        seat = { handle: replica.storageHandle, replica: replica.id, binding: bindingOf(replica) };
        const scopes = this.reconcileSet(replica, ctx);
        for (const scope of [...this.doubts.scopes.keys()]) if (!scopes.includes(scope)) this.doubts.left(scope);
        // A scope that holds joined predictions goes alone, taking turns with the batch of the rest, so a failure of its
        // pull is its own and neither holds the other back (engine.md §7.7).
        const waiting = waitingJoins(replica, this.registry);
        const solo = [...this.repullSolo].find((scope) => scopes.includes(scope));
        const batch = [...this.pullDirty].filter((scope) => scopes.includes(scope) && !waiting.has(scope)).slice(0, this.limits.PULL_MAX_SCOPES);
        const joined = [...this.pullDirty].find((scope) => scopes.includes(scope) && waiting.has(scope));
        const joinedTurn = joined !== undefined && (batch.length === 0 || this.batchPulledLast);
        const pending = solo ? [solo] : joinedTurn ? [joined] : batch;
        this.batchPulledLast = !solo && !joinedTurn && batch.length > 0;
        const request = pullRequest(replica, this.registry, pending);
        if (!request) return null;
        while (bodyBytes(request) > this.limits.PULL_MAX_BYTES) request.scopes.pop();
        if (!request.scopes.length) throw new Error('pull scope too large');
        for (const { scope } of request.scopes) {
          this.repullSolo.delete(scope); this.pullDirty.delete(scope); this.pullInFlight.add(scope);
        }
        return request;
      });
      // A run with nothing to pull still keeps the socket in step with the set it reconciled, so a scope that left it is
      // no longer followed (engine.md §7.9 Following).
      if (!request) { this.follow(); return; }
      const asked = this.now();
      const { response, timing } = await this.request('pull', request);
      if (response.status === 426) return;
      this.validateResponse('pull', response, request);
      // An answer that lands after a sign-in, a sign-out or a re-identify changed the replica it was asked for applies
      // nothing, pauses nothing and backs nothing off; its scopes are pulled again for the replica now active (engine.md §7.12).
      // An epoch the replica did not hold kicks the sender (engine.md §7.5 step 1).
      let newEpoch = false;
      const answer = await this.write(null, (device, ctx) => {
        const replica = device.activeReplica;
        if (replica.id !== seat.replica || bindingOf(replica) !== seat.binding) return 'overtaken';
        if (replica.meta.state === 'anon' && response.status === 200 && response.body?.as !== null) {
          replica.meta.authPaused = true;
          return 'refused';
        }
        const held = replica.meta.serverEpoch;
        onPullResponse(replica, ctx, request, { ...response, body: { ...response.body, pages: [] } }, timing);
        newEpoch = replica.meta.serverEpoch !== held;
        return response.status === 200 && !replica.meta.authPaused ? 'accepted' : 'refused';
      });
      if (newEpoch) {
        this.wait.kick(this.monotonic());
        this.scheduleSender();
      }
      if (answer !== 'accepted') {
        for (const { scope } of request.scopes) this.pullDirty.add(scope);
        if (answer === 'overtaken') return;
        await this.releaseFaultedJoins(seat, request, response);
        if (response.status === 503) this.pullWait.unavailable(this.monotonic(), Math.max(0, response.body?.retryAfterMs ?? 0), this.draw);
        else if (response.status !== 401) this.pullWait.backoff(this.monotonic(), this.draw);
        return;
      }
      const outcomes = await this.storePages(seat.handle, response.body.pages.map((page) => {
        const cursor = request.scopes.find(({ scope }) => scope === page.scope)?.cursor;
        if (cursor === undefined) throw new Error('unexpected pull scope');
        return { cursor, page };
      }), seat.binding);
      const whole = [];
      for (const [index, page] of response.body.pages.entries()) {
        const outcome = outcomes[index];
        this.pullFaults.ended(page.scope);
        if (page.more || ['reset', 'stale'].includes(outcome)) this.pullDirty.add(page.scope);
        if (outcome === 'ignored') this.doubts.end(page.scope, this.monotonic(), this.draw);
        if (outcome === 'applied') this.doubts.rows(page.scope);
        if (outcome === 'applied' && !page.more) whole.push(page.scope);
        this.doubts.repulled(page.scope, this.monotonic(), this.draw);
      }
      if (whole.length) {
        this.reachedHead(seat.binding, whole, asked);
        this.coordination?.post({ type: 'pulled', binding: seat.binding, scopes: whole, asked });
      }
      this.pullWait.results(['ok'], this.monotonic(), this.draw);
      this.follow();
    } catch (error) {
      if (this.canSync()) {
        if (!(error instanceof CommitError && error.kind === 'store')) this.telemetry.failure('transport');
        this.pullWait.backoff(this.monotonic(), this.draw);
        for (const { scope } of request?.scopes ?? []) {
          this.pullDirty.add(scope);
          this.doubts.repulled(scope, this.monotonic(), this.draw);
        }
      }
    } finally {
      this.pulling = false;
      for (const { scope } of request?.scopes ?? []) this.pullInFlight.delete(scope);
      for (const { scope } of request?.scopes ?? []) {
        const deferred = this.deferredFrames.get(scope);
        this.deferredFrames.delete(scope);
        if (deferred) await this.receiveFrame(deferred.frame, deferred.binding);
      }
      if (request && this.pullDirty.size) this.schedulePull();
      this.armFallback();
    }
  }

  // engine.md §7.7: a failed pull of one scope extends its run of failures, and a run due releases what waited on the scope's
  // joined projections, reported as `joined`; the sender then goes. A release that did not commit keeps the run, so the
  // next failure tries again.
  async releaseFaultedJoins(seat, request, response) {
    const due = this.pullFaults.failed(request.scopes.map(({ scope }) => scope), response.status, this.monotonic());
    if (!due) return;
    const released = await this.write(null, (device, ctx) => {
      const replica = device.activeReplica;
      return replica.id === seat.replica && bindingOf(replica) === seat.binding && releaseJoined(replica, ctx, due);
    });
    this.pullFaults.ended(due);
    if (!released) return;
    this.telemetry.failure('joined');
    this.wait.kick(this.monotonic());
    this.scheduleSender();
  }

  // A response's pages apply in chunks the writer slice sizes: a chunk takes the rows of one page or of
  // several, hashed before it takes the writer, and checks each page in the transaction that applies it, under the
  // binding it was pulled for. Only a product page or an end can move the subscription set, so the set is read again
  // after one of those.
  async storePages(handle, pages, binding = this.activeBinding()) {
    let outcomes = pages.map(() => 'applied');
    const settling = [];
    for (let index = 0, offset = 0; index < pages.length;) {
      const steps = [];
      let taken = 0;
      while (index < pages.length && taken < this.pullChunk.size) {
        const { page } = pages[index];
        const total = page.kind === 'rows' ? page.rows.length : 0;
        const rows = page.kind === 'rows' ? storedRows(page.rows.slice(offset, offset + this.pullChunk.size - taken), this.rowHashes) : [];
        steps.push({ index, rows, first: offset === 0, last: offset + rows.length >= total });
        taken += Math.max(1, rows.length);
        offset += rows.length;
        if (offset >= total) { index++; offset = 0; }
      }
      const answer = await this.write(null, (device, ctx) => {
        const replica = device.activeReplica;
        let subscribed = new Set(this.scopes(replica));
        const decided = [...outcomes], finished = [];
        for (const { index, rows, first, last } of steps) {
          const { cursor, page } = pages[index];
          if (decided[index] !== 'applied') continue;
          if (bindingOf(replica) !== binding) decided[index] = 'outside';
          else if (page.kind !== 'rows') decided[index] = applyPage(replica, ctx, cursor, page, undefined, (scope) => subscribed.has(scope));
          else if (!subscribed.has(page.scope)) decided[index] = 'outside';
          else if ((replica.meta.serverEpoch !== null && Cursor.decode(page.cursor)?.e !== replica.meta.serverEpoch)
            || replica.cursorOf(page.scope).cursor !== cursor) decided[index] = 'stale';
          else {
            applyChunk(replica, ctx, cursor, page, rows, first, this.rowHashes);
            if (last && finishPage(replica, ctx, cursor, page, 64)) finished.push(index);
          }
          if (page.kind !== 'rows' || this.registry.scopeKindOf(page.scope)?.startsWith('product:')) subscribed = new Set(this.scopes(replica));
        }
        return { decided, finished };
      }, steps.map(({ index, rows }) => ({ handle, scope: pages[index].page.scope, keys: rows.map((row) => recordKey(row.t, row.id)) })),
      { measured: ({ writerMs, queueMs }) => this.pullChunk.record(taken, writerMs - queueMs) });
      outcomes = answer.decided;
      settling.push(...answer.finished);
    }
    for (const index of settling) {
      for (let remaining = true; remaining;) remaining = await this.write(null, (device, ctx) =>
        bindingOf(device.activeReplica) === binding && settle(device.activeReplica, ctx, pages[index].page.scope, 64));
    }
    return outcomes;
  }

  follow() {
    if (!this.canSync() || !this.visible || this.owedSession() !== null) { this.live.stop(); return; }
    const request = pullRequest(this.device.activeReplica, this.registry, this.scopes());
    const wanted = (request?.scopes ?? []).map(({ scope }) => scope).filter((scope) => this.doubts.mayFollow(scope));
    for (const scope of this.live.following) if (!wanted.includes(scope)) this.doubts.unfollowed(scope, this.monotonic());
    this.live.setScopes(wanted);
    if (wanted.length) this.live.start();
    else this.live.stop();
    for (const scope of this.live.following) this.doubts.followed(scope, this.monotonic());
  }

  // A frame lands only under the binding its socket opened under, a frame deferred behind a pull included (engine.md §7.12).
  async receiveFrame(frame, binding = this.activeBinding()) {
    const replica = this.device.activeReplica;
    const handle = replica.storageHandle;
    if (['change', 'gone', 'not-found'].includes(frame.op) && !replica.servedAsOther(frame.as) && this.pullInFlight.has(frame.scope)) {
      this.deferredFrames.set(frame.scope, { frame, binding });
      this.pullDirty.add(frame.scope);
      return;
    }
    if (['gone', 'not-found'].includes(frame.op)) this.doubts.unfollowed(frame.scope, this.monotonic());
    const outcome = await this.write(null, (device, ctx) => {
      if (bindingOf(device.activeReplica) !== binding) return 'outside';
      if (device.activeReplica.meta.state === 'anon' && ['change', 'gone', 'not-found'].includes(frame.op) && frame.as !== null) {
        device.activeReplica.meta.authPaused = true;
        return 'paused';
      }
      return onFrame(device.activeReplica, ctx, frame, (scope) => this.scopes(device.activeReplica).includes(scope));
    }, [{ handle, scope: frame.scope, keys: (frame.rows ?? []).map((row) => recordKey(row.t, row.id)) }]);
    if (outcome === 'pull') this.kickPull([frame.scope]);
    if (outcome === 'ignored' && ['gone', 'not-found'].includes(frame.op)) this.doubts.end(frame.scope, this.monotonic(), this.draw);
    if (outcome === 'applied') this.doubts.rows(frame.scope);
    if (outcome === 'paused') this.live.stop();
    this.follow();
    this.armFallback();
  }

  armFallback() {
    this.timers.clearTimeout(this.fallbackTimer);
    if (!this.canSync() || !this.visible) return;
    this.fallbackAt ??= this.monotonic() + this.limits.PULL_FALLBACK_MS;
    const due = [...this.doubts.scopes.values()].map((scope) => scope.due).filter((due) => due !== null);
    const delay = Math.min(Math.max(0, this.fallbackAt - this.monotonic()), ...due.map((due) => Math.max(0, due - this.monotonic())));
    this.fallbackTimer = this.timers.setTimeout(() => {
      const scopes = this.doubts.due(this.monotonic());
      for (const scope of scopes) this.repullSolo.add(scope);
      if (this.monotonic() >= this.fallbackAt) {
        this.fallbackAt = this.monotonic() + this.limits.PULL_FALLBACK_MS;
        this.kickPull();
      } else this.kickPull(scopes);
    }, delay);
  }

  // What the session owner read of the browser's session: `{ id, account, pushedReplica }`, null where it holds none, or
  // undefined where it could not tell (engine.md §9.1). `since` is the session this store knew as the read was asked
  // (`knownSession`). The store keeps the session it names as `held`, unless the person ended that one here: a read from
  // before says it still. A bound replica pauses while the browser holds no session of its account, as a 401 pauses it, and
  // resumes once it does; a paused anon replica resumes once the browser holds none. It answers false, changing nothing,
  // for a read another tab overtook: the store has since heard of another session, or still owes one its end.
  async hearSession(read, since = this.knownSession()) {
    if (read === undefined) return true;
    const overtaken = (device) => this.knownSession(device) !== (read?.id ?? null)
      && (this.knownSession(device) !== since || this.owedSession(device) !== null);
    if (overtaken(this.device)) return false;

    const heard = (device) => {
      const { state, account, authPaused } = device.activeReplica.meta;
      const known = device.meta.session;
      const held = read !== null && (known?.id !== read.id || known.state === 'held') ? { ...read, state: 'held' } : null;
      return { session: held ?? known, authPaused: state === 'bound' ? held?.account !== account : read !== null && authPaused };
    };
    const stands = (device) => {
      const { session, authPaused } = heard(device);
      return JSON.stringify(session) === JSON.stringify(device.meta.session) && authPaused === device.activeReplica.meta.authPaused;
    };
    if (stands(this.device) && this.clearedFor(this.device) === null) return true;

    const { took, resumed } = await this.write(null, (device, ctx) => {
      if (overtaken(device)) return { took: false };

      const { meta } = device.activeReplica;
      const { session, authPaused } = heard(device);
      const resumed = meta.authPaused && !authPaused;
      if (session) device.meta.session = session;
      meta.authPaused = authPaused;
      this.markCleared(device, ctx);
      return { took: true, resumed };
    });
    if (resumed) {
      this.live.stop({ reset: true });
      this.kick();
    }
    return took;
  }

  // The session this store last heard the browser holds, by its id, ended here since or not, or null.
  knownSession(device = this.device) {
    return device.meta.session?.id ?? null;
  }

  // Whether the browser still holds the session `sessionId` as this store knows it: neither ended here nor followed by another.
  holdsSession(sessionId, device = this.device) {
    return device.meta.session?.id === sessionId && device.meta.session.state === 'held';
  }

  // The session the person ended here whose end the server has not answered yet, by its id, or null.
  owedSession(device = this.device) {
    return device.meta.session?.state === 'owed' ? device.meta.session.id : null;
  }

  // The account of the session the browser still holds as this store knows it, or null.
  sessionAccount() {
    const { session } = this.device.meta;
    return session?.state === 'held' ? session.account : null;
  }

  // Who holds this store once no account change is under way in it: `{ kind: 'account', id }`, or `{ kind: 'anonymous' }`,
  // the person at the device signed out. Null while it is closed or between accounts.
  settledHolder() {
    const { signOut, deviceCleanup, closingAccount } = this.device.meta;
    if (this.closed || this.signingOut || signOut || deviceCleanup || closingAccount || this.owedSession() !== null) return null;

    const { state, account } = this.device.activeReplica.meta;
    if (state === 'bound') return { kind: 'account', id: account };
    return state === 'anon' ? { kind: 'anonymous' } : null;
  }

  // The signed-out work this store holds in each product of `holdsRecords`, as the questions a sign-in asks of it, in this
  // write alone: it says no hello and binds nothing.
  async signInWork(holdsRecords) {
    return this.write(null, (device, ctx) => signInQuestions(device, ctx, holdsRecords));
  }

  // What a sign-in by the session `sessionId` asks of this store, which binds nothing: `{ due, joins, holdsRecords }`, its
  // signed-out decisions, the work that joins the account without one, and the products a hello says the account holds
  // records in. A store with no signed-out work has nothing to ask, so it says no hello, and takes every product as held:
  // work that comes before the bind is then asked about. One whose service could not tell answers `{ failed: true }`, or `{ upgradeRequired: true }`, and `{ superseded:
  // true }` where another tab ended the session meanwhile, which is why it was refused.
  async askSignIn(sessionId) {
    const everyProduct = Object.fromEntries(this.products.map((product) => [product, true]));
    const work = await this.signInWork(everyProduct);
    if (!work.length) return { due: [], joins: [], holdsRecords: everyProduct };

    try {
      const { response } = await this.request('hello', undefined, { asSession: true });
      const heard = await this.hearHello(response);
      if (heard === 'upgrade') return { upgradeRequired: true };

      const { as, holdsRecords } = response.body ?? {};
      if (heard === 'named' && as === this.device.meta.session.account && this.products.every((product) => typeof holdsRecords?.[product] === 'boolean')) {
        return { due: work.filter(({ product }) => holdsRecords[product]), joins: work.filter(({ product }) => !holdsRecords[product]), holdsRecords };
      }
    } catch (error) {
      if (error instanceof CommitError) throw error;
    }

    await this.refresh();
    if (!this.holdsSession(sessionId)) return { superseded: true };

    this.telemetry.failure('auth');
    return { failed: true };
  }

  // Binds the store to the account of the session `sessionId`, with what `askSignIn` heard (`holdsRecords`) and the answers to
  // what it asked. It answers `superseded`, binding nothing, where the browser no longer holds that session, and the questions
  // `due` where the work changed since they were answered. Where the sign-in `asks` nothing more, work that changed joins the
  // account whole, what was answered with it: what came can rest on it. The bound replica then says its own hello.
  async signIn(sessionId, { holdsRecords, decisions, counted, asks = true }) {
    const result = await this.write('sync-signin', (device, ctx) => {
      if (!this.holdsSession(sessionId, device)) return { complete: false, superseded: true };
      if (device.meta.signOut) throw new CommitError('finish or cancel sign-out before signing in', 'not-writable');
      const { account } = device.meta.session;
      const { state, account: bound } = device.activeReplica.meta;
      if (state === 'bound' && bound !== account) throw new CommitError('finish sign-out before changing accounts');
      if (state === 'bound') return { complete: true, due: [] };

      const answered = signIn(device, ctx, { account, holdsRecords, decisions, counted });
      const result = answered.complete || asks ? answered : signIn(device, ctx, { account, holdsRecords: {} });
      // The browser goes on with no sign-in by itself: each read of the account asks again.
      delete device.meta.pendingSignIn;
      this.markCleared(device, ctx);
      return result;
    });
    if (!result.complete) return result;

    this.doubts.clear();
    this.pullFaults.clear();
    this.peerScopes.clear();
    this.live.stop({ reset: true });
    this.kick();
    return result;
  }

  // The person cancels the sign-in `sessionId` began: the store owes that session its end, and from this write on no tab
  // binds it for that session. It answers false, changing nothing, where the store is bound already or the session has ended.
  async cancelSignIn(sessionId) {
    return this.write(null, (device) => {
      if (device.activeReplica.meta.state === 'bound' || !this.holdsSession(sessionId, device)) return false;
      device.meta.session.state = 'owed';
      return true;
    });
  }

  async beginSignOut() {
    if (this.releaseSignOut || this.signOutOpening) throw new CommitError('sign-out already in progress');
    this.signOutOpening = true;
    const lock = `wm-signout:${crypto.randomUUID()}`;
    let acquired, failed;
    const ready = new Promise((resolve, reject) => { acquired = resolve; failed = reject; });
    const task = this.navigator.locks.request(lock, () => {
      acquired();
      return new Promise((resolve) => { this.releaseSignOut = resolve; });
    });
    task.catch(failed);
    try {
      await ready;
      await this.write(null, (device, ctx) => {
        if (device.activeReplica.meta.state !== 'bound') throw new CommitError('sign-out requires a bound account');
        if (device.meta.signOut) throw new CommitError('sign-out already in progress');
        device.meta.authGeneration = (device.meta.authGeneration ?? 0) + 1;
        device.meta.signOut = { lock, phase: this.online ? 'flush' : 'decision', deadline: this.now() + this.limits.SIGNOUT_FLUSH_MS };
        releaseAll(device.activeReplica, this.registry, ctx.ended);
      });
      this.kick();
      if (this.leader) this.flush().catch(() => {});
      if (this.online) await new Promise((resolve, reject) => {
        const check = async () => {
          try {
            await this.refresh();
            if (this.device.meta.signOut?.lock !== lock || this.device.meta.signOut.phase === 'decision') { resolve(); return; }
            this.signoutPoll = this.timers.setTimeout(check, 20);
          } catch (error) { reject(error); }
        };
        this.signoutTimer = this.timers.setTimeout(resolve, this.limits.SIGNOUT_FLUSH_MS);
        check();
      });
      this.timers.clearTimeout(this.signoutTimer);
      this.timers.clearTimeout(this.signoutPoll);
      return await this.write(null, (device, ctx) => {
        if (device.meta.signOut?.lock !== lock) throw new CommitError('sign-out cancelled');
        device.meta.signOut.phase = 'decision';
        return signOut(device, ctx);
      });
    } catch (error) { this.releaseSignOut?.(); this.releaseSignOut = null; throw error; }
    finally { this.signOutOpening = false; }
  }

  async flush() {
    while (this.canSync() && this.device.activeReplica.meta.state === 'bound'
      && this.device.activeReplica.outbox.some((entry) => ['ready', 'sent'].includes(entry.state))) {
      if (this.sending || !this.wait.due(this.monotonic())) return;
      await this.send();
    }
  }

  // `forgetDeviceRows`, `{ [product]: keys }`, names device rows the products take from the account's replica when the
  // sign-out finishes with Keep, in the write that finishes it: a sign-out cancelled or failed keeps them. With `knownSession`
  // it finishes the sign-out of that session alone: a store that has heard of another since stays as it is, unfinished.
  async finishSignOut({ choice, counted, knownSession, deviceCleanup = false, beforeSignOutCommit, forgetDeviceRows = {} }) {
    if (this.device.activeReplica.meta.state !== 'bound') throw new CommitError('sign-out requires a bound account');
    const account = this.device.activeReplica.meta.account;
    const handle = this.device.activeReplica.storageHandle;
    const session = this.device.meta.signOut?.lock;
    const result = await this.write('sync-signout', (device, ctx) => {
      if (device.activeReplica.meta.state !== 'bound' || device.activeReplica.meta.account !== account
        || device.activeReplica.storageHandle !== handle || device.meta.signOut?.lock !== session)
        throw new CommitError('account changed during sign-out');
      if (knownSession !== undefined && this.knownSession(device) !== knownSession) return { complete: false };

      device.meta.authGeneration = (device.meta.authGeneration ?? 0) + 1;
      const bound = device.activeReplica;
      const result = signOut(device, ctx, { choice, counted });
      if (result.complete) {
        for (const [product, keys] of Object.entries(forgetDeviceRows)) for (const key of keys) delete bound.deviceRows(product)[key];
        const fence = beforeSignOutCommit?.();
        if (fence?.then) throw new Error('sign-out fence must be synchronous');
        if (device.meta.session?.account === account && device.meta.session.state === 'held') device.meta.session.state = 'owed';
        if (deviceCleanup) device.meta.deviceCleanup = { previous: account, generation: device.meta.authGeneration };
        delete device.meta.signOut;
      }
      return result;
    });
    if (result.complete) {
      this.releaseSignOut?.(); this.releaseSignOut = null;
      this.signingOut = false;
      this.doubts.clear();
      this.pullFaults.clear();
      this.peerScopes.clear();
      await this.endOwedSession();
      this.kick();
    }
    return result;
  }

  // What a sign-out's finish with `choice` and the work it pinned (`counted`) would answer, read from the store now in a
  // transaction that commits nothing: the question as it stands, and whether that finish completes.
  async previewSignOut({ choice, counted }) {
    const read = { answer: null };
    try {
      await this.write(null, (device, ctx) => {
        if (device.activeReplica.meta.state !== 'bound') throw new CommitError('sign-out requires a bound account');
        const question = signOut(device, ctx);
        read.answer = { ...question, complete: signOutFinishes({ choice, counted }, question) };
        throw read;
      });
    } catch (error) {
      if (error !== read) throw error;
    }
    return read.answer;
  }

  // Ends the session the store owes an end, by its id, so one the browser signed in to since stands. The anon replica then
  // resumes: where another account's session rides its next request, the answer pauses it again (engine.md §9.1).
  async endOwedSession() {
    const owed = this.owedSession();
    if (owed === null || !this.online || !this.endSession) return;
    try {
      await this.endSession(owed);
      await this.write(null, (device) => {
        if (this.owedSession(device) === owed) device.meta.session.state = 'ended';
        const { meta } = device.activeReplica;
        if (meta.state === 'anon') meta.authPaused = false;
      });
      // The live socket waited for it.
      this.kick();
    } catch { this.telemetry.failure('auth'); }
  }

  // The account a cleared store lost its work for, or null: a store bound to the account of the session the browser holds,
  // which neither holds nor let go of the replica that session last pushed for here, was cleared by the browser
  // (web-device-parity.md §7 Cleared).
  clearedFor(device) {
    const { session } = device.meta;
    const { state, account } = device.activeReplica.meta;
    if (!session?.pushedReplica || device.meta.storeCleared || state !== 'bound' || account !== session.account) return null;
    return [...device.replicas.map(({ id }) => id), ...(device.meta.formerReplicas ?? [])].includes(session.pushedReplica) ? null : account;
  }

  // A store is born after at most one clear and tells it once: the write that finds it marks the store with the account it
  // was told for, which a reload, another tab and the next read find, and emits `sync-store-cleared`. The snapshot says it
  // only while that account's seat is active. A write that fails was reported as `storage`, and the next read or sign-in
  // tries again.
  markCleared(device, ctx) {
    const account = this.clearedFor(device);
    if (account === null) return;
    device.meta.storeCleared = { account };
    ctx.telemetry.push({ event: 'sync-store-cleared' });
  }

  // Which tab holds the sign-out that stands in this store: this one ('here') or another that lives ('elsewhere'). Null where
  // none stands, or the tab that began it is gone.
  async signOutHolder() {
    if (this.releaseSignOut) return 'here';
    const { signOut } = this.device.meta;
    if (!signOut) return null;

    const { held } = await this.navigator.locks.query();
    return held.some(({ name }) => name === signOut.lock) ? 'elsewhere' : null;
  }

  // The product cleanup a finished sign-out of `account` owes (`finishSignOut`'s `deviceCleanup`), `{ account, token }`, or null.
  cleanupOwed(device = this.device) {
    const owed = device.meta.deviceCleanup;
    return owed ? { account: owed.previous, token: String(owed.generation) } : null;
  }

  // The cleanup `cleanupOwed` answered is done: its marker goes, unless a later sign-out recorded another.
  async clearDeviceCleanup({ account, token }) {
    await this.write(null, (device) => {
      const owed = this.cleanupOwed(device);
      if (owed?.account === account && owed?.token === token) delete device.meta.deviceCleanup;
    });
  }

  // The session owner's closure of `account`, asked by its session `sessionId`: recorded while the account is the one bound,
  // and kept through the sign-out that ends it and any reload until the owner clears it.
  async recordAccountClosure(account, sessionId) {
    await this.write(null, (device) => {
      if (device.activeReplica.meta.state !== 'bound' || device.activeReplica.meta.account !== account)
        throw new CommitError('account changed during closure');
      device.meta.closingAccount = { account, sessionId };
    });
  }

  // The closure of an account this store keeps a note of, `{ account, sessionId }`, or null. The note is the shell's, and
  // leaves the store with the client library (docs/foundation/sync-client.md §11).
  accountClosure() {
    return this.device.meta.closingAccount ?? null;
  }

  async clearAccountClosure(sessionId) {
    await this.write(null, (device) => { if (device.meta.closingAccount?.sessionId === sessionId) delete device.meta.closingAccount; });
  }

  async cancelSignOut() {
    await this.write(null, (device) => { delete device.meta.signOut; });
    this.releaseSignOut?.(); this.releaseSignOut = null;
    this.signingOut = false;
    this.kick();
  }

  async upgrade() {
    const key = `${this.appVersion}:${this.registry.version}`;
    this.upgradeRequired = true;
    this.stopNetwork();
    await this.write(null, (device) => { (device.meta.upgradeStops ??= {})[key] = true; });
    this.coordination?.post({ type: 'upgrade', key });
    this.telemetry.event('sync-upgrade', { outcome: 'paused' });
  }

  // The store this engine reads and writes. A bundle of a newer store version opening it closes it under this tab.
  attach(store) {
    this.store = store;
    store.superseded?.then(() => { if (this.store === store) this.supersede(); });
  }

  // The store closed for a newer bundle's upgrade, so this tab can keep nothing more (engine.md §7.8). It lets go of its
  // locks and its channel at once, for the newer tabs to lead; the shell shows its update prompt, and the tab reloads
  // into the newer bundle only when that loses nothing on the screen.
  supersede() {
    if (this.superseded) return;
    this.superseded = true;
    this.telemetry.event('sync-upgrade', { outcome: 'superseded' });
    this.upgradeRequired = true;
    if (this.snapshot) {
      this.snapshot = frozen({ ...this.snapshot, upgradeRequired: true, superseded: true });
      this.notify(this.listeners);
    }
    this.close();
    this.reloadWhenClear();
  }

  // A reload loses nothing on the screen while the person has given no input since the tab's last commit, no write was
  // refused since the store closed, no text field holds the focus and no dialog is open; it then waits for the page to
  // be hidden or idle. Once input or a refused write stands unsaved, the update prompt stands until the person reloads.
  reloadWhenClear() {
    const { document, window } = this;
    if (!document || !window) return;
    const check = () => {
      if (this.refusedSinceSuperseded || (this.inputAt ?? -Infinity) > (this.savedAt ?? -Infinity)) return;
      const focused = document.activeElement;
      const holding = focused?.isContentEditable || focused?.tagName === 'TEXTAREA'
        || (focused?.tagName === 'INPUT' && TEXT_FIELDS.has(focused.type))
        || document.querySelector('[role="dialog"], [role="alertdialog"], dialog[open]') !== null;
      if (holding || (document.visibilityState !== 'hidden' && this.monotonic() - (this.inputAt ?? -Infinity) < RELOAD_IDLE_MS)) {
        this.timers.setTimeout(check, 1000);
        return;
      }
      this.telemetry.event('sync-upgrade', { outcome: 'reloaded' });
      window.location.reload();
    };
    this.timers.setTimeout(check, 1000);
  }

  installLifecycle() {
    this.visibilityChanged = () => this.setVisible(this.document.visibilityState !== 'hidden');
    this.connectivityChanged = () => this.setOnline(this.navigator.onLine !== false);
    this.pageHidden = (event) => {
      if (event.persisted) { this.awaitRestore(); this.close({ persisted: true }); return; }
      if (this.coordination.lastTab()) this.leave().finally(() => this.close()).catch((error) => this.unheard(error));
      else this.close();
    };
    this.pageShown ??= (event) => {
      if (event.persisted && this.suspended) this.resume().catch(() => {});
    };
    // The person's last input outlives a close: a superseded tab reads it before it reloads.
    this.inputSeen ??= () => { this.inputAt = this.monotonic(); };
    for (const type of ['pointerdown', 'touchstart', 'wheel', 'keydown']) this.window?.addEventListener(type, this.inputSeen, { capture: true, passive: true });
    this.document?.addEventListener('visibilitychange', this.visibilityChanged);
    this.window?.addEventListener('online', this.connectivityChanged);
    this.window?.addEventListener('offline', this.connectivityChanged);
    this.window?.addEventListener('pagehide', this.pageHidden);
    this.window?.addEventListener('pageshow', this.pageShown);
    // The store opened while no listener stood: a tab shown, or a connection back, meanwhile is heard now.
    if (this.visible !== (this.document?.visibilityState !== 'hidden')) this.visibilityChanged();
    if (this.online !== (this.navigator?.onLine !== false)) this.connectivityChanged();
  }

  // From the page entering the back/forward cache, or being shown again after a restore that failed, every write waits
  // for the restore that follows: settled by that restore, or failed by the restore failing or the engine closing for good.
  awaitRestore() {
    if (this.restoration) return;
    const restoration = {};
    restoration.restored = new Promise((resolve, reject) => Object.assign(restoration, { resolve, reject }));
    restoration.restored.catch(() => {});
    this.restoration = restoration;
  }

  // What a write issued while the page is suspended waits on. Once a restore has failed the engine has given up until the
  // page is shown again: the write fails at once, a write the store did not commit (web-device-parity.md §7).
  restored() {
    if (this.restoration) return this.restoration.restored;
    this.telemetry.failure('storage');
    return Promise.reject(new CommitError('the device store did not reopen', 'store'));
  }

  async resume() {
    if (this.restoring) return this.restoring;
    this.awaitRestore();
    this.restoring = (async () => {
      const generation = this.lifecycleGeneration;
      try {
        const store = await this.store.reopen();
        if (!this.suspended || generation !== this.lifecycleGeneration) { store.close(); return; }
        this.attach(store);
        this.closed = false;
        this.suspended = false;
        this.started = false;
        this.visible = this.document?.visibilityState !== 'hidden';
        this.online = this.navigator?.onLine !== false;
        this.peerScopes.clear();
        this.doubts.clear();
        this.pullFaults.clear();
        await this.refresh();
        if (this.closed) return;
        await this.start();
        if (this.closed) return;
        this.announceScopes();
        this.emit({ event: 'restored' });
        this.restoration.resolve();
        this.restoration = null;
      } catch (error) {
        if (generation !== this.lifecycleGeneration) throw error;
        this.telemetry.failure(openFailure(error));
        const failed = this.restoration;
        this.restoration = null;
        this.close({ persisted: true });
        failed.reject(new CommitError('the device store did not reopen', 'store', { cause: error }));
        this.emit({ event: 'restoreFailed' });
        throw error;
      } finally { this.restoring = null; }
    })();
    return this.restoring;
  }

  setOnline(online) {
    if (this.online !== online) this.networkGeneration += 1;
    this.online = online;
    this.tellStatus();
    if (!online) { this.stopNetwork(); return; }
    this.kick();
    this.kickHello();
    this.endOwedSession();
  }

  setVisible(visible) {
    this.visible = visible;
    this.coordination?.setVisible(visible);
    this.timers.clearTimeout(this.leaveTimer);
    if (visible) { this.kick(); this.kickHello(); return; }
    this.live.stop();
    this.timers.clearTimeout(this.fallbackTimer);
    this.fallbackAt = undefined;
    this.leaveTimer = this.timers.setTimeout(() => {
      if (!this.coordination.anyVisible()) this.leave().catch((error) => this.unheard(error));
    }, this.limits.LEAVE_DEBOUNCE_MS);
  }

  async leave() {
    await this.write('sync-release', (device, ctx) => {
      for (const replica of device.replicas) releaseAll(replica, this.registry, ctx.ended);
    });
    if (this.leader) await this.send({ leave: true });
  }

  stopNetwork() {
    this.live.stop();
    this.deferredFrames.clear();
    this.fallbackAt = undefined;
    for (const controller of this.inFlight) controller.abort();
    for (const timer of ['senderTimer', 'pullTimer', 'fallbackTimer', 'helloTimer']) this.timers.clearTimeout(this[timer]);
  }

  close({ persisted = false } = {}) {
    if (this.closed && !this.suspended) return;
    this.lifecycleGeneration++;
    this.suspended = persisted;
    this.closed = true;
    if (!persisted) {
      this.restoration?.reject(new CommitError('the device store closed', 'store'));
      this.restoration = null;
    }
    this.releaseSignOut?.(); this.releaseSignOut = null;
    this.timers.clearTimeout(this.reconcileTimer);
    this.timers.clearTimeout(this.cleanupTimer);
    this.cleanupTimer = null;
    this.stopNetwork();
    this.coordination?.close();
    for (const timer of ['holdTimer', 'leaveTimer', 'signoutTimer', 'signoutPoll']) this.timers.clearTimeout(this[timer]);
    this.document?.removeEventListener('visibilitychange', this.visibilityChanged);
    this.window?.removeEventListener('online', this.connectivityChanged);
    this.window?.removeEventListener('offline', this.connectivityChanged);
    this.window?.removeEventListener('pagehide', this.pageHidden);
    if (!persisted) this.window?.removeEventListener('pageshow', this.pageShown);
    this.store.close();
    if (persisted) this.emit({ event: 'suspended' });
    else { this.listeners.clear(); this.eventListeners.clear(); }
  }
}
