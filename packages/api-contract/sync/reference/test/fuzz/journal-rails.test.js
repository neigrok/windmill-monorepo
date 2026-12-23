// Journal at version 16 and at 17 over random histories of saves and claims: the two answer every write alike, with the
// same rows, revisions and receipts, but for a claim whose text holds the account's inside a longer word, a clearing made on
// another page than the one that stands, a save a clearing had not seen, and a save that names its page by no content stamp.
// Each history starts from a case of the corpus, one after another.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { CONSTANTS } from "../../core/constants.js";
import { jcs } from "../../core/jcs.js";
import { PageJoin, isBlank } from "../../journal/join.js";
import { compareDocumentStamps, isDocumentStamp } from "../../journal/product.js";
import { admit } from "../../server/admit.js";
import { ServerState } from "../../server/state.js";
import { Rng } from "../../vectors/fixtures.js";
import { asSixteen, journalProduct, journalRailsRegistry, journalRegistry, withoutDigests } from "../../vectors/journal.js";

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

// Of the stamps a save may name, the page that stands is the one a device in step with its service names.
function written(rng, step, serverNow, page) {
  const args = { day: rng.chance(0.05) ? DAYS[2] : rng.pick(DAYS.slice(0, 2)), body: text(rng), mood: rng.pick([null, 0, 7]), energy: rng.pick([null, 5]), source: rng.pick(["typed", "spoken"]) };
  const stamp = () => ({ ms: serverNow + 60_000 - rng.int(120_000), counter: rng.int(3), actor: rng.pick(["web:writer", "ios:writer", ""]) });
  const over = rng.chance(0.6) ? page(args.day)?.f.documentStamp[0] ?? null : rng.pick([null, stamp()]);
  const cmd = rng.chance(0.5)
    ? { name: "journal.savePage", args: { ...args, stamp: stamp(), over } }
    : { name: "journal.claimPage", args: { ...args, claimId: `claim_${rng.chance(0.1) ? rng.int(step) : step}` } };
  return { origin: { kind: "replica", replica: "rp_00000000000000000000000000000001", account: "A", authority: true }, intent: { scope: "self/journal", cmd, gestureId: `g${step}` } };
}

// Where the two versions part over the page that stands.
function partsOver(page, { name, args }) {
  const isNamed = args.over === null || isDocumentStamp(args.over);
  if (name === "journal.savePage" && !isNamed) return "no page named";
  if (page === undefined) return null;
  const { body: { text } } = page.x;
  if (name === "journal.claimPage") {
    const [sixteen, seventeen] = [journalRegistry, journalRailsRegistry].map((registry) => new PageJoin(registry).holds(args.body, text));
    return sixteen && !seventeen ? "whole words" : null;
  }

  const stamp = page.f.documentStamp[0];
  if (isBlank(args.body)) return !isBlank(text) && jcs(args.over) !== jcs(stamp) ? "page not seen" : null;
  const { clearedOver } = page.f;
  const isUnseen = isBlank(text) && clearedOver?.[0] && compareDocumentStamps(args.stamp, stamp) <= 0 && compareDocumentStamps(args.stamp, clearedOver[0]) > 0;
  return isUnseen ? "save not seen" : null;
}

function simulate(seed) {
  const rng = new Rng(seed);
  const seen = { saved: 0, claimed: 0, refused: 0, "refused by one": 0, "whole words": 0, "no page named": 0, "page not seen": 0, "save not seen": 0 };
  const start = corpus[seed % corpus.length];
  let state = new ServerState(start.state);
  let serverNow = 1_760_036_000_000;
  for (let step = 1; step <= steps; step++) {
    serverNow += 1 + rng.int(60_000);
    const { origin, intent } = step === 1 ? start : written(rng, step, serverNow, (day) => state.row(KEY, "page", day));
    const judged = (registry, before, asked) => admit({ state: before, registry, product: journalProduct, origin, intent: asked, serverNow, limits: CONSTANTS });
    const sixteen = judged(journalRegistry, new ServerState(asSixteen(state.toJSON())), asSixteen(intent));
    const seventeen = judged(journalRailsRegistry, state, intent);

    const [older, newer] = [sixteen, seventeen].map((outcome) => jcs(withoutDigests(asSixteen([outcome.result, outcome.state.toJSON()]))));
    const isAlike = older === newer;
    const parting = intent.cmd ? partsOver(state.row(KEY, "page", intent.cmd.args.day), intent.cmd) : null;
    assert.ok(isAlike || parting !== null, jcs(intent));
    seen[seventeen.result.s === "refused" ? "refused" : intent.cmd?.name === "journal.claimPage" ? "claimed" : "saved"] += 1;
    if (!isAlike) seen[parting] += 1;
    if (sixteen.result.s !== seventeen.result.s) seen["refused by one"] += 1;

    state = seventeen.state;
  }
  return seen;
}

test(`journal is judged alike at 16 and 17 but for whole words and what a clearing had seen: ${runs} histories of ${steps} writes from seed ${first}`, () => {
  const totals = {};
  for (let seed = first; seed < first + runs; seed++) {
    for (const [event, count] of Object.entries(simulate(seed))) totals[event] = (totals[event] ?? 0) + count;
  }
  if (process.env.FUZZ_SHOW) console.log(totals);
  if (runs >= 120 && steps >= 15) for (const [event, count] of Object.entries(totals)) assert.ok(count > 0, `journal event missing: ${event}`);
});
