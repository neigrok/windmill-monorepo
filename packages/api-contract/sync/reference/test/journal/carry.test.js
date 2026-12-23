// The carry (§7.13) and the unsent page (A.3): journal/sync/corpus/carry.json replays, and each case ends with the page
// it is named for. Random play is test/fuzz/carry.test.js.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { jcs } from "../../core/jcs.js";
import { Cursor } from "../../core/wire.js";
import { drawnPages } from "../../journal/client.js";
import { DayWriting } from "../../journal/day.js";
import { journalHooks } from "../../journal/hooks.js";
import { Scenario, TwoStores, runCarry } from "../../vectors/carry-scenario.js";
import { journalRailsRegistry } from "../../vectors/journal.js";

const cases = JSON.parse(readFileSync(new URL("../../../../journal/sync/corpus/carry.json", import.meta.url), "utf8"));
const OLDER = { build: "older" };

test("journal/sync/corpus/carry.json replays over the two stores", () => {
  for (const { name, input, expect } of cases) assert.equal(jcs(runCarry(input)), jcs(expect), name);
});

test("a run cut before any of its transactions, or repeated after them, ends as the whole one does", () => {
  const ends = [[3], [0, 3], [1, 3], [2, 3], [1, 1, 3], [3, 3]].map((runs) => {
    const phone = new Scenario().elsewhere("Morning walk").signIn("shared", OLDER).sync("shared", OLDER);
    phone.write("Morning walk then tea", OLDER).begin();
    const stores = new TwoStores(phone.input);
    for (const commits of runs) {
      stores.step({ op: "carry", commits, at: phone.now });
      stores.step({ op: "restart" });
    }

    const { shared, own } = stores.toJSON();
    for (const { meta } of own.replicas) delete meta.replica;
    return jcs({ shared, own: { ...own, active: null } });
  });

  assert.deepEqual(ends, ends.map(() => ends[0]));
});

test("the shared store keeps nothing of journal once it let go, and both stores record it", () => {
  const whole = cases.filter(({ input }) => input.steps.some(({ op, commits }) => op === "carry" && commits === 3));
  for (const { name, expect } of whole) {
    const left = expect.shared.replicas.flatMap((replica) => [...Object.keys(replica.confirmed ?? {}), ...Object.keys(replica.cursors ?? {}),
      ...[...(replica.outbox ?? []), ...(replica.notices ?? [])].map(({ scope }) => scope), ...Object.keys(replica.device ?? {})]);
    assert.deepEqual(left.filter((scope) => scope !== "self/gym"), [], name);
    assert.deepEqual([expect.shared.meta.carried, expect.own.meta.carried], [["journal"], ["journal"]], name);
  }
});

test("a refused save an older build left is added once, however often the run is cut short", () => {
  const phone = new Scenario().elsewhere("Morning walk").signIn("shared", OLDER).sync("shared", OLDER).carry().restart();
  phone.sync("shared", OLDER).write("a".repeat(131_073), OLDER);
  phone.push("shared", OLDER);

  phone.restart().carry(1).restart().carry();

  const notices = phone.stores.own.activeReplica.notices.map(({ code, content }) => [code, content.cmd.args.day]);
  assert.deepEqual(notices, [["too-large", "2026-10-01"]]);
});

test("a day not yet read ends as version 16's claim of it does, saved before the first pull or typed before it and saved after", () => {
  const accounts = {
    "no page": [],
    "a page": [["Account words", { mood: 7, source: "spoken" }]],
    "a page of the same words": [["Tea", { energy: 2 }]],
    "an emptied page": [["Account words"], [""]],
  };
  const stories = { written: [["Tea", { mood: 3 }]], "typed on": [["Tea"], ["Tea and cake"]], emptied: [["Tea"], [""]] };
  const account = (pages) => pages.reduce((phone, [body, extra]) => phone.elsewhere(body, extra), new Scenario());

  for (const [page, pages] of Object.entries(accounts)) for (const [story, texts] of Object.entries(stories)) {
    const [last, extra] = texts.at(-1);

    const older = account(pages);
    if (last !== "") older.write(last, { ...OLDER, ...extra });
    older.signIn("shared", { ...OLDER, decisions: { journal: "add" } }).sync("shared", OLDER);

    const before = account(pages).signIn("shared", OLDER).switched().carry();
    for (const [body, scales] of texts) before.write(body, scales);
    before.sync("own");

    const after = account(pages).signIn("shared", OLDER).switched().carry().sync("own");
    after.write(last, { ...extra, typedOver: "" }).sync("own");

    const ends = [before, after].map((phone) => phone.standing()?.document);
    assert.deepEqual(ends, [older.standing()?.document, older.standing()?.document], `${page}, ${story}`);
  }
});

test("an unsent page settles only after the first pull, and only over the whole page of rows its server holds", () => {
  const phone = new Scenario().elsewhere("Morning walk").signIn("shared", OLDER).sync("shared", OLDER).write("Morning walk then tea", OLDER).switched().carry();
  const settled = () => phone.stores.step({ op: "settle", store: "own", at: phone.now });

  const beforeThePull = settled();
  phone.pull("own");
  phone.pull("own");
  const { staging } = phone.stores.own.activeReplica;
  staging["self/journal"] = { rows: [] };
  const amidAPull = settled();
  delete staging["self/journal"];
  const afterIt = settled();

  assert.deepEqual([beforeThePull, amidAPull, afterIt], [[], [], [{ day: "2026-10-01", outcome: "saved" }]]);
});

test("a second run leaves the pages here where the older build pulled only part of its server's", () => {
  const phone = new Scenario().elsewhere("Morning walk").signIn("shared", OLDER).sync("shared", OLDER).carry().restart();
  phone.elsewhere("Written elsewhere").sync("shared", OLDER);
  const record = phone.stores.shared.activeReplica.cursors["self/journal"];
  record.cursor = Cursor.encode({ ...Cursor.decode(record.cursor), k: ["page", "2026-10-01"] });

  phone.restart().carry();

  const pages = drawnPages(phone.stores.own.activeReplica, journalRailsRegistry);
  assert.deepEqual(pages.map(({ day, body }) => [day, body]), [["2026-10-01", "Morning walk"]]);
});

test("beside a day in parts, the service keeps no older version once the day held no writing, and every one while it holds some", () => {
  const besideAClaim = () => {
    const phone = new Scenario().elsewhere("Secret text").elsewhere("Secret text and more").carry().switched().write("Evening").signIn("own", { decisions: { journal: "add" } });
    phone.pull("own");
    phone.pull("own");
    return phone;
  };
  const left = (phone) => {
    phone.sync("own");
    return [phone.served(), phone.versions()];
  };

  const partCleared = besideAClaim().write("Evening");
  const partClearedAfterTheClaim = besideAClaim();
  partClearedAfterTheClaim.push("own");
  partClearedAfterTheClaim.write("Evening");
  const dayCleared = besideAClaim().write("");
  const clearedElsewhere = besideAClaim();
  clearedElsewhere.push("own", { isLost: true });
  clearedElsewhere.write("Secret text and more\n\nEvening tea").elsewhere("");
  const wordsNeverSeen = new Scenario().elsewhere("Secret text").signIn("shared", OLDER).sync("shared", OLDER);
  wordsNeverSeen.elsewhere("Written elsewhere").write("", OLDER).carry().switched();

  assert.deepEqual([partCleared, partClearedAfterTheClaim, dayCleared, clearedElsewhere, wordsNeverSeen].map(left), [
    ["Evening", []],
    ["Evening", ["Secret text and more\n\nEvening", "Secret text and more", "Secret text"]],
    ["", []],
    ["Evening tea", []],
    ["Written elsewhere", ["Secret text"]],
  ]);
});

test("a delete in journal's own store erases the page it was made on, with its older versions, and no words its device had not received, whichever comes first", () => {
  const inUse = () => new Scenario().elsewhere("Secret text").carry().switched().signIn("own").sync("own");
  const left = (phone) => {
    phone.sync("own");
    return [phone.served(), phone.versions()];
  };

  const seen = inUse().elsewhere("Secret text and more").sync("own").write("");
  const unseen = inUse().elsewhere("Secret text and more").write("");
  const editedUnsent = inUse().elsewhere("Secret text and more").write("Secret text edited").write("");
  const editedAndSent = inUse().elsewhere("Secret text and more").write("Secret text edited");
  editedAndSent.push("own");
  editedAndSent.write("");
  const cleared = inUse().elsewhere("").write("");
  const waiting = inUse().write("Secret text and tea").elsewhere("");
  const waitingFirst = inUse().write("Secret text and tea");
  const loaded = waitingFirst.standing().stamp;
  waitingFirst.push("own");
  waitingFirst.elsewhere("", { over: loaded });

  assert.deepEqual([seen, unseen, editedUnsent, editedAndSent, cleared, waiting, waitingFirst].map(left), [
    ["", []],
    ["Secret text and more", ["Secret text"]],
    ["Secret text and more", ["Secret text"]],
    ["", []],
    ["", []],
    ["Secret text and tea", []],
    ["Secret text and tea", ["Secret text"]],
  ]);
});

test("a day cleared before the rule keeps its older versions through the carry, though this device cleared it too, until it is cleared again", () => {
  const phone = new Scenario().elsewhere("Secret text").elsewhere("Secret text and more").signIn("shared", OLDER).sync("shared", OLDER);
  const { revisions } = phone.older;
  phone.write("", OLDER).elsewhere("");
  phone.older.revisions = revisions;

  phone.switched().carry().sync("own");
  const afterTheCarry = [phone.served(), phone.versions()];
  phone.write("Evening").sync("own");
  const writtenAgain = [phone.served(), phone.versions()];
  phone.write("").sync("own");
  const clearedAgain = [phone.served(), phone.versions()];

  assert.deepEqual([afterTheCarry, writtenAgain, clearedAgain], [["", ["Secret text"]], ["Evening", ["Secret text"]], ["", []]]);
});

test("a claim edited past what a page may hold waits on the device, and is saved once it is shortened", () => {
  const phone = new Scenario().elsewhere("Morning walk").carry().switched().write("Evening").signIn("own", { decisions: { journal: "add" } });
  phone.write(`Evening ${"a".repeat(131_060)}`).sync("own");
  const whileTooLong = phone.served();
  const refused = phone.stores.own.activeReplica.notices.length;
  phone.write("Morning walk\n\nEvening tea").sync("own");

  assert.deepEqual([whileTooLong, refused, phone.served()], ["Morning walk\n\nEvening", 0, "Morning walk\n\nEvening tea"]);
});

test("where two stores meet, the higher content clock and the take heard later stand, whichever side has them", () => {
  const { adoptDeviceRows } = journalHooks(journalRailsRegistry);
  const take = (heardAt) => ({ day: "2026-10-01", bytesBefore: 0, pageDigest: "0123456789abcdef", sessions: [{ callId: "aaaaaaaaaaaaaaaaaaaaaa", bytesSaved: 0, heardAt }] });
  const earlier = { contentClock: { ms: 1000, counter: 2 }, talkTake: take(1000) };
  const later = { contentClock: { ms: 2000, counter: 1 }, talkTake: take(2000) };

  assert.deepEqual([adoptDeviceRows("journal", later, earlier), adoptDeviceRows("journal", earlier, later)], [later, later]);
});

test("the text two unsent pages make together takes the next content stamp, which the clock observes", () => {
  const { adoptDeviceRows } = journalHooks(journalRailsRegistry);
  const holding = (body, ms) => ({
    contentClock: { ms, counter: 0 },
    "unsentPage:2026-10-01": { latest: { body, mood: null, energy: null, source: "typed" }, stamp: { ms, counter: 0, actor: "r_a" }, seen: [], over: [] },
  });

  assert.deepEqual(adoptDeviceRows("journal", holding("Small task", 2000), holding("Big task", 1000)), {
    contentClock: { ms: 2000, counter: 1 },
    "unsentPage:2026-10-01": {
      latest: { body: "Big task\n\nSmall task", mood: null, energy: null, source: "typed" }, stamp: { ms: 2000, counter: 1, actor: "r_a" }, seen: [], over: [],
    },
  });
});

test("a day's claims stand in the order they were written, answered by this epoch, by an earlier one, or by none", () => {
  const document = { body: "Big task", mood: null, energy: null, source: "typed" };
  const day = "2026-10-01";
  const claim = (claimId, claimResult) => [`pendingClaim:${claimId}`, {
    day, claimId, base: document, latest: document, touched: [], retirements: {}, claimResult, refusal: null,
  }];
  const entry = (claimId, commitOrder) => ({
    state: "ready", commitOrder, intent: { cmd: { name: "journal.claimPage", args: { day, claimId } } },
  });
  const rows = Object.fromEntries([
    claim("claim_a", null), claim("claim_b", null),
    claim("claim_c", { epoch: "ep-old", seq: 9 }), claim("claim_d", { epoch: "ep-old", seq: 5 }),
    claim("claim_e", { epoch: "ep-new", seq: 20 }),
  ]);
  const entries = [entry("claim_b", 1), entry("claim_a", 2), entry("claim_d", 3)];

  const writing = new DayWriting({ entries, rows, confirmed: [], notices: [], epoch: "ep-new" }, day, journalRailsRegistry);

  assert.deepEqual(writing.claims.map(({ claimId }) => claimId), ["claim_e", "claim_d", "claim_c", "claim_b", "claim_a"]);
});
