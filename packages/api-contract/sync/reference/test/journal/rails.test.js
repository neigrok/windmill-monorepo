// Journal's rails (journal-service.md §6.1): their corpus replays under the rails registry and journal's binding, every
// shared case is answered as version 16 answers it, and the two versions part only where whole words decide.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { CONSTANTS } from "../../core/constants.js";
import { jcs } from "../../core/jcs.js";
import { PageJoin } from "../../journal/join.js";
import { nextDocumentStamp } from "../../journal/product.js";
import { admit } from "../../server/admit.js";
import { ServerState } from "../../server/state.js";
import { runClaimEdit } from "../../vectors/journal-claim.js";
import { clientUnder, journalProduct, journalRailsRegistry, journalRegistry, pruneExpanded } from "../../vectors/journal.js";

const FILES = ["admit.json", "claim-edit.json", "client.json", "content-clock.json", "revisions.json"];
const load = (url) => JSON.parse(readFileSync(new URL(url, import.meta.url), "utf8"));
const rails = Object.fromEntries(FILES.map((file) => [file, load(`../../../../journal/sync/corpus/${file}`)]));

const admitUnder = (registry, { input }) => {
  const outcome = admit({ ...input, state: new ServerState(input.state), registry, product: journalProduct, limits: CONSTANTS });
  return { result: outcome.result, state: outcome.state.toJSON() };
};
const claimEditUnder = (registry, { input }) => runClaimEdit(input, registry);

test("journal/sync/corpus replays under the rails registry and journal's binding", () => {
  for (const sample of rails["admit.json"]) assert.equal(jcs(admitUnder(journalRailsRegistry, sample)), jcs(sample.expect), sample.name);
  for (const sample of rails["claim-edit.json"]) assert.equal(jcs(claimEditUnder(journalRailsRegistry, sample)), jcs(sample.expect), sample.name);
  for (const sample of rails["client.json"]) assert.equal(jcs(clientUnder(journalRailsRegistry, sample.name, sample.input)), jcs(sample), sample.name);
  for (const sample of rails["content-clock.json"]) assert.equal(jcs({ stamp: nextDocumentStamp(sample.input) }), jcs(sample.expect), sample.name);
  for (const sample of rails["revisions.json"]) assert.equal(jcs({ kept: pruneExpanded(sample.input).map(({ rev }) => rev) }), jcs(sample.expect), sample.name);
});

test("every shared journal case runs first on the rails and is answered as on the shared registry", () => {
  for (const file of FILES) {
    const shared = load(`../../../corpus/journal/${file}`);
    assert.equal(jcs(rails[file].slice(0, shared.length)), jcs(shared), file);
  }
});

test("version 16 parts from version 17 only over an account's text that stands inside a longer word", () => {
  assert.deepEqual([journalRegistry.version, journalRailsRegistry.version], [16, 17]);
  const parting = (samples, answer) => samples.filter((sample) => jcs(answer(journalRegistry, sample)) !== jcs(sample.expect));
  const admissions = parting(rails["admit.json"], admitUnder);
  const edits = parting(rails["claim-edit.json"], claimEditUnder);

  assert.deepEqual(admissions.map(({ name }) => name), [
    "an account's word inside a longer word of the claim is not part of it",
    "an account's word that ends a longer word of the claim is not part of it",
    "an account's words cut mid-word are not part of the whole ones",
    "a comma after the account's words is no boundary",
    "a quote before the account's word is no boundary",
    "the next line character is no whitespace, so no boundary",
    "a join that whole words ask for is refused past the cap, where any run of letters lets the claim stand",
  ]);
  for (const { name, input } of admissions) {
    const account = input.state.rows["acct:A/journal"][0].x.body.text;
    const here = input.intent.cmd.args.body;
    assert.deepEqual([journalRegistry, journalRailsRegistry].map((registry) => new PageJoin(registry).holds(here, account)), [true, false], name);
  }
  assert.deepEqual(edits.map(({ name }) => name), ["an account's word inside a longer word of the edited contribution is kept beside it"]);
});
