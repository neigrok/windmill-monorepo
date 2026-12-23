// Journal's rails (journal-service.md §6.1): their corpus replays under the rails registry and journal's binding, every
// shared case is answered as version 16 answers it, and the two versions part only where whole words decide, or what a
// clearing had seen.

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
import { asSixteen, clientUnder, journalProduct, journalRailsRegistry, journalRegistry, pruneExpanded, withoutDigests } from "../../vectors/journal.js";

const FILES = ["admit.json", "claim-edit.json", "client.json", "content-clock.json", "revisions.json"];
const load = (url) => JSON.parse(readFileSync(new URL(url, import.meta.url), "utf8"));
const rails = Object.fromEntries(FILES.map((file) => [file, load(`../../../../journal/sync/corpus/${file}`)]));

const admitUnder = (registry, { input }) => {
  const outcome = admit({ ...input, state: new ServerState(input.state), registry, product: journalProduct, limits: CONSTANTS });
  return { result: outcome.result, state: outcome.state.toJSON() };
};
const comparable = (value) => jcs(withoutDigests(asSixteen(value)));
const claimEditUnder = (registry, { input }) => runClaimEdit(input, registry);

test("journal/sync/corpus replays under the rails registry and journal's binding", () => {
  for (const sample of rails["admit.json"]) assert.equal(jcs(admitUnder(journalRailsRegistry, sample)), jcs(sample.expect), sample.name);
  for (const sample of rails["claim-edit.json"]) assert.equal(jcs(claimEditUnder(journalRailsRegistry, sample)), jcs(sample.expect), sample.name);
  for (const sample of rails["client.json"]) assert.equal(jcs(clientUnder(journalRailsRegistry, sample.name, sample.input)), jcs(sample), sample.name);
  for (const sample of rails["content-clock.json"]) assert.equal(jcs({ stamp: nextDocumentStamp(sample.input) }), jcs(sample.expect), sample.name);
  for (const sample of rails["revisions.json"]) assert.equal(jcs({ kept: pruneExpanded(sample.input).map(({ rev }) => rev) }), jcs(sample.expect), sample.name);
});

test("every shared journal case runs first on the rails, its saves naming their page, and is answered as on the shared registry", () => {
  for (const file of FILES) {
    const shared = load(`../../../corpus/journal/${file}`);
    assert.equal(comparable(rails[file].slice(0, shared.length)), comparable(shared), file);
  }
});

test("version 16 parts from version 17 only over an account's text that stands inside a longer word, and over what a clearing had seen", () => {
  assert.deepEqual([journalRegistry.version, journalRailsRegistry.version], [16, 17]);
  const parting = (samples, answer) => samples.filter((sample) => comparable(answer(journalRegistry, asSixteen(sample))) !== comparable(sample.expect));
  const parted = parting(rails["admit.json"], admitUnder);
  const [admissions, saves] = ["journal.claimPage", "journal.savePage"].map((name) => parted.filter(({ input }) => input.intent.cmd.name === name));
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
  assert.deepEqual(saves.map(({ name }) => name), [
    "a clearing over a page another device has written on since writes nothing, and every older version stays",
    "a clearing of a day its device held no page of writes nothing where the day has one",
    "a clearing over its device's own save, which lost to a later page, writes nothing",
    "a clearing over its device's own save, which was refused, writes nothing over the page that save was written on",
    "a page name that is no content stamp is invalid",
    "a save that would lose is still refused for a page name that is no content stamp",
    "a save that says nothing of its page is invalid",
    "a save its clearing had not seen brings the page back whole, under the save's own stamp",
    "the clearing sent again after the page came back writes nothing",
    "a clearing that arrives after the save it had not seen writes nothing, and the same page stands",
    "the later of two saves a clearing had not seen brings its page back",
    "a clearing that had seen no page stands against no save",
    "a save neither clearing had seen brings the page back",
    "a save written between the two brings the page back",
  ]);
  assert.deepEqual(edits.map(({ name }) => name), ["an account's word inside a longer word of the edited contribution is kept beside it"]);
});
