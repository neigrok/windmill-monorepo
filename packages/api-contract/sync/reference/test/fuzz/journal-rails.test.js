// Journal at version 16 and at 17 over random histories of saves and claims: the two answer every write alike, with the
// same rows, revisions, receipts and digest, but for a claim whose text holds the account's inside a longer word. Each
// history starts from a case of the corpus, one after another.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { CONSTANTS } from "../../core/constants.js";
import { jcs } from "../../core/jcs.js";
import { PageJoin } from "../../journal/join.js";
import { admit } from "../../server/admit.js";
import { ServerState } from "../../server/state.js";
import { Rng } from "../../vectors/fixtures.js";
import { journalProduct, journalRailsRegistry, journalRegistry } from "../../vectors/journal.js";

const runs = Number(process.env.FUZZ_N ?? 120);
const steps = Math.ceil(Number(process.env.FUZZ_STEPS ?? 60) / 4);
const first = Number(process.env.FUZZ_SEED ?? 1);
const KEY = "acct:A/journal";
const DAYS = ["2026-10-01", "2026-10-02", "2026-02-30"];
const WORDS = ["no", "know", "now", "a", "walk", "walk,", "\"no\"", "é", "\u0085no"];
const SPACES = [" ", " ", "\n", "\u3000", "\ufeff", "  \n"];
const corpus = JSON.parse(readFileSync(new URL("../../../../journal/sync/corpus/admit.json", import.meta.url), "utf8")).map(({ input }) => input);

function text(rng) {
  const parts = Array.from({ length: rng.int(4) }, () => rng.pick(WORDS) + rng.pick(SPACES));
  return rng.chance(0.5) ? parts.join("") : parts.join("").trim();
}

function written(rng, step, serverNow) {
  const args = { day: rng.chance(0.05) ? DAYS[2] : rng.pick(DAYS.slice(0, 2)), body: text(rng), mood: rng.pick([null, 0, 7]), energy: rng.pick([null, 5]), source: rng.pick(["typed", "spoken"]) };
  const cmd = rng.chance(0.5)
    ? { name: "journal.savePage", args: { ...args, stamp: { ms: serverNow + 60_000 - rng.int(120_000), counter: rng.int(3), actor: rng.pick(["web:writer", "ios:writer", ""]) } } }
    : { name: "journal.claimPage", args: { ...args, claimId: `claim_${rng.chance(0.1) ? rng.int(step) : step}` } };
  return { origin: { kind: "replica", replica: "rp_00000000000000000000000000000001", account: "A", authority: true }, intent: { scope: "self/journal", cmd, gestureId: `g${step}` } };
}

function simulate(seed) {
  const rng = new Rng(seed);
  const seen = { saved: 0, claimed: 0, refused: 0, parted: 0, "refused by one": 0 };
  const start = corpus[seed % corpus.length];
  let state = new ServerState(start.state);
  let serverNow = 1_760_036_000_000;
  for (let step = 1; step <= steps; step++) {
    serverNow += 1 + rng.int(60_000);
    const { origin, intent } = step === 1 ? start : written(rng, step, serverNow);
    const [sixteen, seventeen] = [journalRegistry, journalRailsRegistry].map((registry) =>
      admit({ state, registry, product: journalProduct, origin, intent, serverNow, limits: CONSTANTS }));

    const page = state.row(KEY, "page", intent.cmd?.args.day ?? DAYS[0]);
    const held = [journalRegistry, journalRailsRegistry].map((registry) => new PageJoin(registry).holds(intent.cmd?.args.body ?? "", page?.x.body.text ?? ""));
    const isAlike = jcs([sixteen.result, sixteen.state.toJSON()]) === jcs([seventeen.result, seventeen.state.toJSON()]);
    assert.ok(isAlike || (intent.cmd.name === "journal.claimPage" && held[0] && !held[1]), jcs(intent));
    seen[seventeen.result.s === "refused" ? "refused" : intent.cmd?.name === "journal.claimPage" ? "claimed" : "saved"] += 1;
    if (!isAlike) seen.parted += 1;
    if (sixteen.result.s !== seventeen.result.s) seen["refused by one"] += 1;

    state = seventeen.state;
  }
  return seen;
}

test(`journal is judged alike at 16 and 17 but for whole words: ${runs} histories of ${steps} writes from seed ${first}`, () => {
  const totals = {};
  for (let seed = first; seed < first + runs; seed++) {
    for (const [event, count] of Object.entries(simulate(seed))) totals[event] = (totals[event] ?? 0) + count;
  }
  if (process.env.FUZZ_SHOW) console.log(totals);
  if (runs >= 120 && steps >= 15) for (const [event, count] of Object.entries(totals)) assert.ok(count > 0, `journal event missing: ${event}`);
});
