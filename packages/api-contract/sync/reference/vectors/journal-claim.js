import { CONSTANTS } from "../core/constants.js";
import { steadyTiming } from "../core/clock.js";
import { scopeDigest } from "../core/digest.js";
import { commit } from "../client/commit.js";
import { epochChange, signIn, signOut } from "../client/lifecycle.js";
import { Device, Replica } from "../client/replica.js";
import { onPullResponse, pullRequest } from "../client/puller.js";
import { nextPush, onPushResponse } from "../client/sender.js";
import { pendingClaimKey } from "../journal/claims.js";
import { editPendingClaim, onClaimPushResponse, queueClaim, reconcilePendingClaim } from "../journal/client.js";
import { keepsUnsentPages } from "../journal/day.js";
import { pendingJournalWork } from "../journal/hooks.js";
import { nextDocumentStamp } from "../journal/product.js";
import { pull } from "../server/pull.js";
import { push } from "../server/push.js";
import { ServerState } from "../server/state.js";
import { ACTOR, vector } from "./fixtures.js";
import { journalRailsRegistry, journalRegistry, journalProduct, admissionVectors } from "./journal.js";

export function runClaimEdit(input, registry = journalRegistry) {
  const { now, day, claim, edit, claimAt, editAt, saveAt } = input;
  let device = new Device({ active: input.replica, replicas: [Replica.fresh({ replica: input.replica }).toJSON()] });
  let state = new ServerState(input.server);
  let gestures = 0;
  const skewMs = input.skewMs ?? 0;
  const trace = [], ended = [], telemetry = [], events = [];
  const ctx = (at) => ({
    registry, device, actor: ACTOR, deviceNow: now + at + skewMs,
    limits: CONSTANTS, ended, telemetry, events, nextGestureId: () => `g${++gestures}`,
    pendingDeviceWork: pendingJournalWork,
    newReplicaId: () => "rp_00000000000000000000000000000002",
    newActor: () => ACTOR,
  });
  const timing = (at) => steadyTiming(now + at + skewMs, now + at + skewMs);
  const snapshot = (op, value = null) => trace.push({ op, value, device: structuredClone(device.toJSON()) });
  const leaveAndReturn = (choice, at) => {
    snapshot("signOutQuestion", signOut(device, ctx(at)));
    snapshot("signOut", signOut(device, ctx(at), { choice }));
    device = new Device(device.toJSON());
    snapshot("signedOutRestart");
    if (choice === "keep") snapshot("signIn", signIn(device, ctx(at + 1), {
      account: "A", holdsRecords: { journal: input.occupied },
    }));
  };
  const claimChanges = skewMs ? [{ op: "write", t: "journalState", id: "journalState", f: { firstPage: "retired" } }] : [];
  const queue = input.strategy === "eager" ? commit(device.activeReplica, ctx(0), "self/journal", [], {
    cmd: { name: "journal.claimPage", args: claim },
    predict: [{ op: "write", t: "page", id: day, x: { body: claim.body } }],
  }) : queueClaim(device.activeReplica, ctx(0), claim, claimChanges);
  snapshot("claimCommit", queue);
  signIn(device, ctx(1), {
    account: "A", holdsRecords: { journal: input.occupied },
    ...(input.occupied ? { decisions: { journal: "add" } } : {}),
  });
  let request = nextPush(device.activeReplica, ctx(2));
  snapshot("claimSent", request);
  if (input.strategy === "eager") {
    const stamp = nextDocumentStamp({ now: now + editAt, actor: ACTOR });
    const { claimId, ...args } = { ...claim, ...edit, stamp, ...(keepsUnsentPages(registry) ? { over: null } : {}) };
    snapshot("editCommit", commit(device.activeReplica, ctx(editAt), "self/journal", [], {
      cmd: { name: "journal.savePage", args },
      predict: [{ op: "write", t: "page", id: day, x: { body: edit.body } }],
      local: { contentClock: { ms: stamp.ms, counter: stamp.counter } },
    }));
  } else {
    snapshot("editCommit", editPendingClaim(device.activeReplica, ctx(editAt), claim.claimId, edit, input.retirements));
    snapshot("beforeConfirmation", reconcilePendingClaim(device.activeReplica, ctx(editAt), claim.claimId));
  }
  if (input.restart) {
    device = new Device(device.toJSON());
    snapshot("restart");
  }
  if (input.signOut) {
    leaveAndReturn(input.signOut, editAt + 1);
    if (input.signOut === "discard") return { trace, device: device.toJSON(), server: state.toJSON(),
      claimResponse: null, saveRequest: null, saveResponse: null, pending: null };
    request = nextPush(device.activeReplica, ctx(editAt + 2));
    snapshot("claimRetriedAfterSignIn", request);
  }
  let served = push({ state, registry, product: journalProduct,
    account: "A", request, serverNow: now + claimAt });
  state = served.state;
  if (skewMs) {
    onClaimPushResponse(device.activeReplica, ctx(claimAt), request, served.response, timing(claimAt));
    snapshot("skewResult", served.response);
    device = new Device(device.toJSON());
    request = nextPush(device.activeReplica, ctx(claimAt + 1));
    snapshot("skewRetry", request);
    served = push({ state, registry, product: journalProduct,
      account: "A", request, serverNow: now + claimAt + 1 });
    state = served.state;
  }
  const applyPull = (at) => {
    const request = pullRequest(device.activeReplica, registry, ["self/journal"]);
    const pulled = pull({ state, registry, product: journalProduct,
      account: "A", request, serverNow: now + at });
    snapshot("pull", onPullResponse(device.activeReplica, ctx(at), request, pulled.response,
      timing(at)));
  };
  if (input.pullFirst) {
    applyPull(claimAt + 1);
    snapshot("pullBeforeResult", reconcilePendingClaim(device.activeReplica, ctx(claimAt + 1), claim.claimId));
    device = new Device(device.toJSON());
  }
  (input.strategy === "eager" ? onPushResponse : onClaimPushResponse)(
    device.activeReplica, ctx(claimAt + 2), request, served.response,
    timing(claimAt + 2));
  snapshot("claimResult", served.response);
  if (!input.pullFirst) {
    if (input.strategy !== "eager")
      snapshot("resultBeforePull", reconcilePendingClaim(device.activeReplica, ctx(claimAt + 2), claim.claimId));
    applyPull(claimAt + 2);
  }
  if (input.restart) device = new Device(device.toJSON());
  if (input.signOutAfterResult) {
    leaveAndReturn("keep", saveAt - 2);
    applyPull(saveAt - 1);
  }
  if (input.epochChange) {
    state.epoch = "ep-2";
    epochChange(device.activeReplica, ctx(saveAt), "ep-2");
    snapshot("epochReplayCommit", reconcilePendingClaim(device.activeReplica, ctx(saveAt), claim.claimId));
    device = new Device(device.toJSON());
    const replayRequest = nextPush(device.activeReplica, ctx(saveAt));
    const replayed = push({ state, registry, product: journalProduct,
      account: "A", request: replayRequest, serverNow: now + saveAt });
    state = replayed.state;
    onClaimPushResponse(device.activeReplica, ctx(saveAt), replayRequest, replayed.response,
      timing(saveAt));
    snapshot("epochReplayResult", replayed.response);
    applyPull(saveAt);
  }
  let outcome = null;
  if (input.strategy !== "eager") {
    if (input.failCommit) {
      snapshot("failedReconciliation", reconcilePendingClaim(device.activeReplica,
        { ...ctx(saveAt), limits: { ...CONSTANTS, PUSH_MAX_BYTES: 1 } }, claim.claimId));
      device = new Device(device.toJSON());
    }
    outcome = reconcilePendingClaim(device.activeReplica, ctx(saveAt), claim.claimId);
    snapshot("reconcile", outcome);
  }
  const saveRequest = nextPush(device.activeReplica, ctx(saveAt));
  let saveResponse = null;
  if (saveRequest) {
    const saved = push({ state, registry, product: journalProduct,
      account: "A", request: saveRequest, serverNow: now + saveAt });
    state = saved.state;
    saveResponse = saved.response;
    onPushResponse(device.activeReplica, ctx(saveAt), saveRequest, saveResponse,
      timing(saveAt));
    snapshot("saveResult", saveResponse);
    applyPull(saveAt + 1);
  }
  return { trace, device: device.toJSON(), server: state.toJSON(),
    claimResponse: served.response, saveRequest, saveResponse,
    pending: device.activeReplica.deviceRows("journal")[pendingClaimKey(claim.claimId)] ?? null };
}

function claimEdits() {
  const empty = admissionVectors().find((v) => v.name === "new whole page").input.state;
  const occupied = admissionVectors().find((v) => v.name === "equal stamp retains stored bytes and scales").input.state;
  const day = "2026-10-01", now = 1760000000000;
  const occupiedAs = (change) => {
    const s = structuredClone(occupied);
    change(s.rows["acct:A/journal"][0]);
    const state = new ServerState(s);
    state.scope("acct:A/journal").digest = scopeDigest(state.rowsOf("acct:A/journal"));
    return state.toJSON();
  };
  const spokenAccount = occupiedAs((page) => { page.f.source[0] = "spoken"; });
  const claim = { day, body: "First words.", mood: null, energy: null, source: "typed", claimId: "claim_delayed_01" };
  const base = { now, day, claim, edit: { body: "First words. New signed-in words.", mood: 0 },
    replica: "rp_00000000000000000000000000000001", editAt: 4000, claimAt: 100000, saveAt: 100003 };
  const cases = [
    ["prescribed eager save loses post-sign-in words at delayed claim admission", { strategy: "eager", occupied: true, server: occupied }],
    ["delayed occupied claim preserves typing across restart and resaves newer", { occupied: true, server: occupied, restart: true }],
    ["delayed empty-account claim preserves typing across restart", { occupied: false, server: empty, restart: true }],
    ["Keep preserves delayed frozen claim and newer typing through sign-out and sign-in", { occupied: true, server: occupied, restart: true, signOut: "keep" }],
    ["Keep preserves settled pending typing with no remaining claim outbox", { occupied: true, server: occupied, restart: true, signOutAfterResult: true, saveAt: base.saveAt + 10 }],
    ["Discard purges delayed frozen claim and pending typing", { occupied: true, server: occupied, restart: true, signOut: "discard" }],
    ["clock skew retry reconciles retained pending typing after recovery", { occupied: true, server: occupied, restart: true, skewMs: CONSTANTS.MAX_SKEW_MS + base.claimAt + 10_000 }],
    ["joined pull before result cannot release durable typing", { occupied: true, server: occupied, pullFirst: true, restart: true }],
    ["epoch change after claim resolution replays the same receipt without appending", { occupied: true, server: occupied, pullFirst: true, restart: true, epochChange: true }],
    ["failed reconciliation commit retains draft then retries once", { occupied: true, server: occupied, failCommit: true, restart: true }],
    ["pending edits replace anonymous body and explicitly clear account scale", { occupied: true, server: occupied, edit: { body: "Replacement signed-in words.", mood: null, energy: 0 } }],
    ["invitation dismissal while claim pending survives without a text edit", { occupied: true, server: occupied, edit: {}, retirements: { scales: "retired" }, restart: true }],
    ["Keep preserves pending invitation dismissal through sign-out and sign-in", { occupied: true, server: occupied, edit: {}, retirements: { scales: "retired" }, restart: true, signOut: "keep" }],
    ["future account content stamp is observed only at reconciliation", { occupied: true,
      server: occupiedAs((page) => { page.f.documentStamp[0].ms = now + 10000000; }) }],
    ["a typed claim and its touched typed source keep a spoken account page spoken", { occupied: true,
      server: spokenAccount, edit: { ...base.edit, source: "typed" } }],
    ["a contribution emptied before reconciliation saves the emptied page", { occupied: false, server: empty,
      claim: { ...claim, mood: 5 }, edit: { body: "" } }],
    ["a contribution emptied before reconciliation over a spoken account page saves the emptied page typed", {
      occupied: true, server: spokenAccount, claim: { ...claim, body: "First words. Account words." }, edit: { body: "" } }],
    ["a spoken edit named before a scale marks a typed account page spoken, its touched fields in document order", {
      occupied: true, server: occupied, edit: { body: base.edit.body, source: "spoken", mood: 0 } }],
  ];
  return cases.map(([name, extra]) => [name, { ...base, ...extra }]);
}

export function files() {
  return { "journal/claim-edit.json": claimEdits().map(([name, input]) => vector(name, input, runClaimEdit(input))) };
}

// Journal's rails corpus: the shared cases under the rails registry, then the reconciliations whole words change.
export function railsFiles() {
  const [, [, base]] = claimEdits();
  const over = (text) => {
    const server = structuredClone(base.server);
    server.rows["acct:A/journal"][0].x.body.text = text;
    const state = new ServerState(server);
    state.scope("acct:A/journal").digest = scopeDigest(state.rowsOf("acct:A/journal"));
    return state.toJSON();
  };
  const cases = [
    ["an account's word inside a longer word of the edited contribution is kept beside it",
      { ...base, server: over("no"), claim: { ...base.claim, body: "Good day." }, edit: { body: "I know." } }],
    ["an account's word that stands alone in the edited contribution is not added again",
      { ...base, server: over("no"), claim: { ...base.claim, body: "Good day." }, edit: { body: "oh no\nwell" } }],
  ];
  return { "claim-edit.json": [...claimEdits(), ...cases].map(([name, input]) => vector(name, input, runClaimEdit(input, journalRailsRegistry))) };
}
