// The carry's cases (carry.js) and its random play: `TwoStores` runs a case's steps over a device's two stores, and
// `Scenario` plays a device against the reference servers and writes down the steps and the answers it was given.

import assert from "node:assert/strict";
import { steadyTiming } from "../core/clock.js";
import { CONSTANTS } from "../core/constants.js";
import { steppedCarry, livesInOwnStore, roomReplica } from "../client/carry.js";
import { signIn, signOut } from "../client/lifecycle.js";
import { onPullResponse, pullRequest } from "../client/puller.js";
import { Device, Replica } from "../client/replica.js";
import { nextPush } from "../client/sender.js";
import { reconcile, subscriptionsOf } from "../client/subscriptions.js";
import { commit } from "../client/commit.js";
import { isClaimKey } from "../journal/claims.js";
import { confirmedPage, keepsUnsentPages } from "../journal/day.js";
import { drawnPages, keepDraft, onClaimPushResponse, reconcilePendingClaim, settleUnsentPages, writePage } from "../journal/client.js";
import { journalHooks } from "../journal/hooks.js";
import { nextDocumentStamp } from "../journal/product.js";
import { pull } from "../server/pull.js";
import { push } from "../server/push.js";
import { ServerState } from "../server/state.js";
import { ACTOR, vector, windmill } from "./fixtures.js";
import { gymProduct, gymRailsRegistry } from "./gym.js";
import { journalProduct, journalRailsRegistry } from "./journal.js";

const PRODUCT = "journal";
export const DAY = "2026-10-01";
export const NOW = 1760000000000;
const ACCOUNTS = { A: { name: "Ann" }, B: { name: "Bea" } };
const scopeKey = (account) => `acct:${account}/journal`;
const document = (body, extra = {}) => ({ body, mood: null, energy: null, source: "typed", ...extra });
// The page a text was typed over, as a step names it: given as its text or whole, as null, or not at all.
const typedOverPage = (page) => (page === undefined ? {} : { typedOver: typeof page === "string" ? document(page) : page });
const replicaId = (n) => `rp_${String(n).padStart(32, "0")}`;

// The two stores of a device, and the steps of ../../../journal/sync/corpus/README.md ("The carry"). `build` "older" is the build before the
// carry, which keeps every product in the shared store; any other step is the version 17 build's.
export class TwoStores {
  constructor({ shared, own, replicaIds, gestures }) {
    this.shared = new Device(structuredClone(shared));
    this.own = new Device(structuredClone(own));
    this.replicaIds = replicaIds;
    this.gestures = gestures;
    this.requests = {};
    this.ended = [];
  }

  registryOf({ store, build }) {
    if (build === "older") return windmill;
    return store === "own" ? journalRailsRegistry : gymRailsRegistry;
  }

  ctx(step, device, registry) {
    return {
      registry, device, actor: ACTOR, deviceNow: step.at, limits: CONSTANTS, ended: this.ended, telemetry: [], events: [],
      nextGestureId: () => `g${(this.gestures += 1)}`,
      newReplicaId: () => replicaId((this.replicaIds += 1)),
      newActor: () => ACTOR,
      ...journalHooks(registry === gymRailsRegistry ? windmill : registry),
    };
  }

  // Where the journal's room reads and writes: its own store once carried, and else the shared one, through the registry
  // that declared it.
  room(step) {
    if (step.build === "older") return { device: this.shared, replica: this.shared.activeReplica, registry: windmill };
    if (livesInOwnStore(this.shared, this.own, PRODUCT)) return { device: this.own, replica: this.own.activeReplica, registry: journalRailsRegistry };
    return { device: this.shared, replica: roomReplica(this.shared, this.ctx(step, this.shared, windmill), PRODUCT), registry: windmill };
  }

  step(step) {
    const device = step.store === "own" ? this.own : this.shared;
    const registry = this.registryOf(step);
    const ctx = this.ctx(step, device, registry);
    const replica = device.activeReplica;
    const timing = steadyTiming(step.at, step.at);
    const isSilent = step.store === "own" && !livesInOwnStore(this.shared, this.own, PRODUCT);
    switch (step.op) {
      case "carry": {
        const run = steppedCarry(this.shared, this.own, this.ctx(step, this.own, journalRailsRegistry), PRODUCT);
        for (const commitStep of run.steps.slice(0, step.commits)) commitStep();
        return run.kind;
      }
      case "write": {
        const room = this.room(step);
        return writePage(room.replica, this.ctx(step, room.device, room.registry), step.day, step.document, step);
      }
      case "draft": {
        const room = this.room(step);
        return keepDraft(room.replica, this.ctx(step, room.device, room.registry), step.day, step.document, step.typedOver);
      }
      case "restart":
        this.shared = new Device(this.shared.toJSON());
        this.own = new Device(this.own.toJSON());
        this.requests = {};
        return null;
      case "commit":
        return commit(replica, ctx, step.scope, step.changes);
      case "push":
        this.requests[step.store] = isSilent ? null : nextPush(replica, ctx);
        return this.requests[step.store];
      case "pushResponse":
        onClaimPushResponse(replica, ctx, this.requests[step.store], step.response, timing);
        return null;
      case "pull": {
        if (isSilent) return null;
        const scopes = subscriptionsOf(replica, registry, step.build === "older" ? ["gym", PRODUCT] : Object.keys(registry.products));
        reconcile(replica, ctx, scopes);
        this.requests[step.store] = pullRequest(replica, registry, scopes);
        return this.requests[step.store];
      }
      case "pullResponse":
        return onPullResponse(replica, ctx, this.requests[step.store], step.response, timing);
      case "settle": {
        if (registry === gymRailsRegistry) return null;
        const claims = Object.keys(replica.deviceRows(PRODUCT)).filter(isClaimKey).sort();
        for (const key of claims) reconcilePendingClaim(replica, ctx, key.slice("pendingClaim:".length));
        return registry === journalRailsRegistry ? settleUnsentPages(replica, ctx) : null;
      }
      case "signIn":
        return isSilent ? null : signIn(device, ctx, { account: step.account, holdsRecords: step.holdsRecords, decisions: step.decisions });
      case "signOut":
        return isSilent ? null : signOut(device, ctx, { choice: step.choice });
      case "read": {
        const room = this.room(step);
        return drawnPages(room.replica, room.registry);
      }
      default:
        throw new Error(`unknown step ${step.op}`);
    }
  }

  toJSON() {
    return { shared: this.shared.toJSON(), own: this.own.toJSON() };
  }
}

export function runCarry({ steps, ...input }) {
  const stores = new TwoStores(input);
  const returns = structuredClone(steps).map((step) => structuredClone(stores.step(step)));
  return { returns, ...stores.toJSON(), ended: stores.ended };
}

const EMPTY_STORE = new Device({ active: replicaId(1), replicas: [Replica.fresh({ replica: replicaId(1) }).toJSON()] }).toJSON();
const SERVERS = {
  shared: { registry: gymRailsRegistry, product: gymProduct },
  own: { registry: journalRailsRegistry, product: journalProduct },
};

// A device played against the reference servers: the shared composition's until `switched`, which moves journal's rows to
// its own service under a new epoch. `begin` ends the prelude: the stores as they stand are a case's input.
export class Scenario {
  constructor() {
    this.now = NOW;
    this.stores = new TwoStores({ shared: EMPTY_STORE, own: EMPTY_STORE, replicaIds: 1, gestures: 0 });
    this.older = ServerState.empty({ epoch: "ep-1", accounts: ACCOUNTS });
    this.servers = null;
    this.steps = [];
    this.claims = 0;
    this.elsewheres = {};
  }

  step(step) {
    this.now += 1000;
    const timed = { ...step, at: this.now };
    this.steps.push(timed);
    return this.stores.step(structuredClone(timed));
  }

  begin() {
    this.steps = [];
    this.stores.ended = [];
    this.input = structuredClone({ ...this.stores.toJSON(), replicaIds: this.stores.replicaIds, gestures: this.stores.gestures });
    return this;
  }

  switched() {
    const moved = this.older.toJSON();
    for (const part of ["replicas", "results"]) delete moved[part];
    this.servers = { own: new ServerState({ ...moved, epoch: "ep-journal" }), shared: ServerState.empty({ epoch: "ep-gym", accounts: ACCOUNTS }) };
    this.elsewheres = {};
    return this;
  }

  serve(name, build) {
    const isOlder = build === "older" || this.servers === null;
    return isOlder ? { state: this.older, registry: windmill, product: journalProduct } : { ...SERVERS[name], state: this.servers[name] };
  }

  answered(name, build, exchange, request, account = this.stores[name].activeReplica.meta.account) {
    const { state, registry, product } = this.serve(name, build);
    const served = exchange({ state, registry, product, account, request, serverNow: this.now + 1000 });
    if (this.servers === null || build === "older") this.older = served.state;
    else this.servers[name] = served.state;
    return served.response;
  }

  // One exchange each: the request asked for, the server's answer, and with `isLost` the answer that never arrives.
  push(store, { build, isLost = false } = {}) {
    const request = this.step({ op: "push", store, ...(build ? { build } : {}) });
    if (request === null) return null;
    const response = this.answered(store, build, push, request);
    if (!isLost) this.step({ op: "pushResponse", store, response, ...(build ? { build } : {}) });
    return response;
  }

  pull(store, { build } = {}) {
    const request = this.step({ op: "pull", store, ...(build ? { build } : {}) });
    if (request === null) return null;
    const response = this.answered(store, build, pull, request);
    this.step({ op: "pullResponse", store, response, ...(build ? { build } : {}) });
    return response;
  }

  // As an engine runs: pulls until the whole page is here, settles, and pushes until nothing is left, then pulls what it wrote.
  sync(store, { build } = {}) {
    for (let round = 0; round < 6; round++) {
      this.pull(store, { build });
      this.step({ op: "settle", store, ...(build ? { build } : {}) });
      if (this.push(store, { build }) === null && round > 0) return this;
    }
    throw new Error("the store did not come to rest");
  }

  carry(commits = 3) {
    this.step({ op: "carry", commits });
    return this;
  }

  // `claimId` names the claim a writing signed out makes. A device mints it at random, so its order says nothing. `typedOver`
  // is the page the editor's screen showed, where the day has moved on from it.
  write(body, { day = DAY, build, retirements, typedOver, claimId = `claim_${String(this.claims += 1).padStart(8, "0")}`, ...scales } = {}) {
    this.step({ op: "write", day, document: document(body, scales), claimId, ...typedOverPage(typedOver),
      ...(retirements ? { retirements } : {}), ...(build ? { build } : {}) });
    return this;
  }

  // Writing the device's own rules refused, which stays in the editor. An older build names the page it was typed over as
  // null, where that is the account's own, or whole.
  draft(body, { day = DAY, build, typedOver } = {}) {
    this.step({ op: "draft", day, document: document(body), ...typedOverPage(typedOver), ...(build ? { build } : {}) });
    return this;
  }

  // A weigh-in of gym's, to stand in the shared store beside journal's work.
  weighIn(kg, { build } = {}) {
    this.step({ op: "commit", store: "shared", scope: "self/gym", changes: [{ op: "put", t: "weighin", id: "2025-10-09", f: { kg, recordedAt: this.now } }], ...(build ? { build } : {}) });
    return this;
  }

  signIn(store, { account = "A", decisions, build } = {}) {
    const { state } = this.serve(store, build);
    const holds = state.rowsOf(scopeKey(account)).some((row) => row.t === "page" && row.x.body.text !== "");
    const holdsRecords = build === "older" ? { gym: false, journal: holds, roadmap: false } : store === "own" ? { journal: holds } : { gym: false };
    this.step({ op: "signIn", store, account, holdsRecords, ...(decisions ? { decisions } : {}), ...(build ? { build } : {}) });
    return this;
  }

  // Without a choice the sign-out only asks its question.
  signOut(store, choice, { build } = {}) {
    this.step({ op: "signOut", store, ...(choice ? { choice } : {}), ...(build ? { build } : {}) });
    return this;
  }

  read() {
    this.step({ op: "read" });
    return this;
  }

  // The process dies: what was in flight is forgotten, and the stores are read again from the disk.
  restart() {
    this.step({ op: "restart" });
    return this;
  }

  // A page another device of the account saves now, on the server journal lives on. It was written `over` the page that
  // stands, unless the stamp of an earlier one is given.
  elsewhere(body, { day = DAY, account = "A", over, ...scales } = {}) {
    this.now += 1000;
    this.elsewheres[account] = (this.elsewheres[account] ?? 0) + 1;
    const standing = this.standing(day, account)?.stamp ?? null;
    const args = { day, ...document(body, scales), stamp: nextDocumentStamp({ observed: standing, now: this.now, actor: "web:writer" }) };
    if (keepsUnsentPages(this.serve("own").registry)) args.over = over === undefined ? standing : over;
    const { body: answer } = this.answered("own", undefined, push, { replica: `rp_0000000000000000000000000000000${account.toLowerCase()}`, account, ackThrough: 0,
      intents: [{ n: this.elsewheres[account], scope: "self/journal", cmd: { name: "journal.savePage", args } }] }, account);
    assert.equal(answer.results[0].s, "ok", "the other device's save lands");
    return this;
  }

  // The page the server holds of a day, or null.
  standing(day = DAY, account = "A") {
    const state = this.servers?.own ?? this.older;
    return confirmedPage(state.rowsOf(scopeKey(account)), day);
  }

  // Its text.
  served(day, account) {
    return this.standing(day, account)?.document.body;
  }

  // The older versions the server keeps of a day, the last replaced first.
  versions(day = DAY, account = "A") {
    const state = this.servers?.own ?? this.older;
    return (state.revisions[scopeKey(account)] ?? []).filter(({ id }) => id === day).sort((a, b) => b.rev - a.rev).map(({ text }) => text);
  }

  // One of the two stores is gone from the disk, and the app begins it anew.
  lose(name) {
    const fresh = replicaId(this.stores.replicaIds += 1);
    this.stores[name] = new Device({ active: fresh, replicas: [Replica.fresh({ replica: fresh }).toJSON()] });
    return this;
  }

  vector(name) {
    const input = { ...this.input, steps: this.steps };
    return vector(name, input, runCarry(input));
  }
}
