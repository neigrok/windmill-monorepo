// The carry of journal (§7.13) and its unsent pages (A.3) in random play: a person writes on a phone and on the web, clears
// pages, leaves drafts and an editor open, signs in and out of two accounts, loses the network, answers and a whole store,
// has the app killed at any step, puts an older build back, and the servers switch once. A word they wrote stands on a page
// or on the device until they take it back, or until one of the few rules a word is lost by takes it; no page leaves the
// screen, no word reaches another person, and nothing takes effect twice. From version 17 a delete takes no word its device
// had not received, whether the word or the delete arrives first, but for words that had left the page already.

import assert from "node:assert/strict";
import test from "node:test";
import { livesInOwnStore } from "../../client/carry.js";
import { firstPullComplete } from "../../client/subscriptions.js";
import { scopeDigest } from "../../core/digest.js";
import { jcs } from "../../core/jcs.js";
import { checkDomain } from "../../core/values.js";
import { EDITOR_DRAFT_KEY, isClaimKey, isDraftKey } from "../../journal/claims.js";
import { DayWriting, confirmedPage } from "../../journal/day.js";
import { BLANK_DOCUMENT } from "../../journal/join.js";
import { compareDocumentStamps } from "../../journal/product.js";
import { Rng } from "../../vectors/fixtures.js";
import { Scenario } from "../../vectors/carry-scenario.js";
import { journalRailsRegistry } from "../../vectors/journal.js";

const runs = Number(process.env.FUZZ_N ?? 200);
const steps = Number(process.env.FUZZ_STEPS ?? 60);
const first = Number(process.env.FUZZ_SEED ?? 1);
const SCOPE = "self/journal";
const ACCOUNTS = ["A", "B"];
const DAYS = ["2026-10-01", "2026-10-02"];
const EVENTS = ["write", "clear", "draft", "elsewhere", "restart", "answer lost", "sign-in", "sign-in resumed", "sign-in between runs",
  "sign-out keep", "sign-out discard", "sign-out keep between runs", "sign-out discard between runs", "shared store lost", "own store lost",
  "web deleted offline", "web deleted where words wait", "web deleted a page written on since", "phone deleted", "phone deleted a page written on since",
  "a save came back over a delete that had not seen it", "an unsent page stood over a delete that had not seen it",
  "lost: to a later save", "lost: to a save sent before the page was pulled", "lost: under a draft", "settled saved", "settled already",
  "typed over an earlier page", "deleted over an earlier page", "settled held", "settled joined", "settled cleared", "settled unseen", "carry nothing 3",
  ...["copy", "add"].flatMap((kind) => [0, 1, 2, 3].map((commits) => `carry ${kind} ${commits}`))];

const words = (text) => text.split(/\s+/u).filter((word) => word !== "");
const scopeKey = (account) => `acct:${account}/journal`;

class Play {
  constructor(seed) {
    this.rng = new Rng(seed);
    this.scenario = new Scenario();
    this.build = "older";
    // At times the person writes on this phone alone, whose app is only ever updated: then no word a page took back returns.
    this.isAlone = this.rng.chance(0.3);
    // At other times journal has moved before the play begins, and the phone and the web write and delete on its service.
    this.hasMoved = !this.isAlone && this.rng.chance(0.4);
    this.isOnline = true;
    this.word = 0;
    this.owed = new Set();
    this.takenBack = new Set();
    this.readers = new Map();
    this.writtenOver = new Map();
    this.effects = new Map();
    this.seen = {};
    // What the phone had shown its person when each text was written, by content stamp, when each save was first sent, and
    // what took each word off a server's page: a save of this phone by its stamp, or null for another writer's.
    this.moment = 0;
    this.shown = new Set();
    this.shownAt = new Map();
    this.sentAt = new Map();
    this.takenBy = new Map();
    // The page the web last loaded of each day, which it may go offline with, and all the words it received of an account.
    this.loaded = new Map();
    this.received = new Map(ACCOUNTS.map((account) => [account, new Set()]));
    // Each clearing of version 17 by content stamp: the stamp of the page it was made on, and the words its device had received.
    this.clearings = new Map();
    // The editor left open: its day, who sits there, and the page it shows.
    this.editor = null;
    if (!this.hasMoved) return;
    this.scenario.signIn("shared", { build: "older" }).sync("shared", { build: "older" }).switched().carry().sync("own");
    this.build = "carry";
  }

  count(event) {
    this.seen[event] = (this.seen[event] ?? 0) + 1;
  }

  get stores() {
    return this.scenario.stores;
  }

  get isCarried() {
    return livesInOwnStore(this.stores.shared, this.stores.own, "journal");
  }

  // The store journal syncs through, and the build that says so.
  get journalStore() {
    if (this.build === "older") return this.scenario.servers === null ? { store: "shared", build: "older" } : null;
    return this.isCarried && this.scenario.servers !== null ? { store: "own" } : null;
  }

  get journalServer() {
    return this.scenario.servers?.own ?? this.scenario.older;
  }

  // The stores journal lives in. The copy a broken run left in the own store counts for nothing.
  get livingStores() {
    return [this.stores.shared, ...(this.isCarried ? [this.stores.own] : [])];
  }

  room() {
    return this.stores.room({ build: this.build });
  }

  get isOwnRoom() {
    return this.room().device === this.stores.own;
  }

  // Who reads the screen: an account, or whoever is at the device signed out.
  get reader() {
    const { meta } = this.room().replica;
    return meta.state === "bound" ? meta.account : "signed out";
  }

  read() {
    return this.stores.step({ op: "read", build: this.build, at: this.scenario.now });
  }

  pages(server = this.journalServer) {
    return ACCOUNTS.flatMap((account) => server.rowsOf(scopeKey(account)).filter(({ t }) => t === "page").map((row) => ({ account, day: row.id, body: row.x.body.text })));
  }

  // The words of a replica's claims, and of the last save queued for each day.
  standing(replica) {
    const saves = replica.entries().filter(({ intent }) => intent.cmd?.name === "journal.savePage").map(({ intent: { cmd } }) => [cmd.args.day, cmd.args.body]);
    const claims = Object.entries(replica.device.journal ?? {}).filter(([key]) => isClaimKey(key)).map(([, claim]) => claim.latest.body);
    return words([...new Map(saves).values(), ...claims].join(" "));
  }

  // The texts of a store by day: its queued and refused saves, its claims as last edited, its drafts and its unsent pages.
  written(store) {
    return store.replicas.flatMap((replica) => {
      const commands = [...replica.entries().map(({ intent }) => intent.cmd), ...replica.notices.map(({ content }) => content?.cmd)];
      const saves = commands.filter((cmd) => cmd?.name === "journal.savePage").map(({ args: { day, body } }) => ({ day, body }));
      const rows = Object.entries(replica.device.journal ?? {}).flatMap(([key, row]) => {
        if (isDraftKey(key)) return [{ day: row.day, body: row.document.body, isDraft: true }];
        if (isClaimKey(key)) return [{ day: row.day, body: row.latest.body }];
        return key.startsWith("unsentPage:") ? [{ day: key.slice("unsentPage:".length), body: row.latest.body }] : [];
      });
      return [...saves, ...rows];
    });
  }

  // Every word that stands: on a page a server shows, or in a store journal lives in. An older text a server keeps counts
  // for nothing.
  places() {
    const texts = [...this.livingStores.flatMap((store) => this.written(store)), ...this.pages(), ...this.pages(this.scenario.older)];
    return new Set(texts.flatMap(({ body }) => words(body)));
  }

  lose(gone, why) {
    for (const word of gone) {
      if (!this.owed.delete(word)) continue;
      this.count(`lost: ${why}`);
    }
  }

  // Runs a step that may let go of words, and counts what it let go of as owed no longer.
  allowing(why, run) {
    const before = this.places();
    run();
    const after = this.places();
    this.lose([...before].filter((word) => !after.has(word)), why);
  }

  // A Discard lets go of the edits too, so the page is again what the server held before them.
  discarding(run) {
    this.allowing("discarded", run);
    this.isAlone = false;
  }

  // A new text of a day over the one its writer sees: a word more, one word less, another text altogether, or none. The
  // words the writer saw and took back are owed no longer. Neither a draft nor a page written signed out is empty.
  composed(seen, reader, mayClear) {
    const before = words(seen);
    const kind = this.rng.int(this.hasMoved ? 10 : 8);
    if (kind >= 7 && mayClear && before.length > 0) {
      for (const word of before) this.owed.delete(word);
      this.count("clear");
      return "";
    }

    this.word += 1;
    // The full stop keeps one word from being part of another, which up to version 16 any run of letters is.
    const added = `word${this.word}.`;
    const kept = kind === 0 ? [] : kind === 1 ? before.slice(1) : before;
    const after = kind === 2 ? [added, ...kept] : [...kept, added];
    for (const word of before) if (!after.includes(word)) this.owed.delete(word);
    this.owed.add(added);
    this.readers.set(added, new Set([reader]));
    return after.join(this.rng.chance(0.3) ? "\n" : " ");
  }

  get ofBuild() {
    return this.build === "older" ? { build: "older" } : {};
  }

  // The editor's draft of a day, where the room holds one.
  dayDraft(day) {
    const draft = this.room().replica.device.journal?.[EDITOR_DRAFT_KEY];
    return draft?.day === day ? draft : undefined;
  }

  // The person leaves the editor open on a day, whose page may move on beneath it.
  openEditor() {
    if (this.isAlone || !this.isOwnRoom) return;
    const day = this.rng.pick(DAYS);
    if (this.dayDraft(day)) return;
    const { mood, energy, source, body } = this.read().find((page) => page.day === day) ?? BLANK_DOCUMENT;
    this.editor = { day, seat: this.seat, page: { body, mood, energy, source } };
  }

  // The page the open editor shows of a day, unless a draft of the day stands or someone else sits here by now.
  shownPage(day) {
    const { editor } = this;
    return editor?.day === day && editor.seat === this.seat && this.isOwnRoom && !this.dayDraft(day) ? editor.page : undefined;
  }

  // A device draws a claim's id at random, so its order says nothing. A draft hides what else the device holds of its day. Up
  // to version 16 writing the day replaces that too. In journal's own store only the page the draft was typed over goes, and
  // what version 16 had named so without having shown it.
  write() {
    const day = this.editor && this.rng.chance(0.6) ? this.editor.day : this.rng.pick(DAYS);
    const { replica } = this.room();
    const typedOver = this.shownPage(day);
    const drawn = this.read().find((page) => page.day === day);
    const seen = typedOver ?? drawn;
    const confirmed = replica.confirmedRow(SCOPE, "page", day)?.x.body.text ?? "";
    const held = this.written({ replicas: [replica] }).filter((text) => text.day === day && !text.isDraft).map((text) => text.body);
    const hidden = this.isOwnRoom ? this.dayDraft(day)?.typedOver?.body ?? "" : [confirmed, ...held].join(" ");
    const beneath = drawn?.from === "draft" ? words(hidden) : [];

    for (const word of beneath) this.shown.add(word);
    const { reader } = this;
    const page = replica.confirmedRow(SCOPE, "page", day);
    const row = replica.device.journal?.[`unsentPage:${day}`];
    const erased = this.build === "carry" && seen === undefined && row ? this.takenByClearing(page, row) : [];
    const body = this.composed(seen?.body ?? "", reader, reader !== "signed out");
    const claimId = `claim_${String(this.rng.int(1e8)).padStart(8, "0")}`;
    const mood = this.rng.pick([null, 3]);
    const mayJoin = this.isOwnRoom && (typedOver !== undefined || drawn?.from === "draft");
    this.scenario.write(body, { day, claimId, typedOver, ...this.ofBuild, mood });
    if (typedOver) this.editor.page = body === "" ? BLANK_DOCUMENT : { body, mood, energy: null, source: "typed" };

    const now = this.read().find((page) => page.day === day)?.body ?? "";
    if (now !== body) this.count(body === "" ? "deleted over an earlier page" : "typed over an earlier page");
    if (mayJoin) assert.ok(words(body).every((word) => words(now).includes(word)), `${day} is drawn with what was written`);
    else assert.equal(now, body, `${day} is drawn as it was written`);
    // An older build draws one claim of a day, and an edit there leaves the others as they are.
    const left = this.build === "older" ? this.standing(this.room().replica) : [];
    for (const word of words(seen?.body ?? "")) if (![...words(body), ...left].includes(word)) this.takenBack.add(word);
    const places = this.places();
    this.lose(beneath.filter((word) => !words(body).includes(word) && !(this.isOwnRoom && places.has(word))), "under a draft");
    this.lose(erased, "cleared since");
    this.count("write");
  }

  draft() {
    const day = this.rng.pick(DAYS);
    const typedOver = this.isOwnRoom ? this.shownPage(day) : this.typedOverAt16(day);
    const seen = (this.isOwnRoom ? typedOver : undefined) ?? this.read().find((page) => page.day === day);
    this.scenario.draft(this.composed(seen?.body ?? "", this.reader, false), { day, typedOver, ...this.ofBuild });
    this.count("draft");
  }

  // The page version 16 names in a draft: null for the account's own, and none for one without writing. An earlier build
  // names none at all.
  typedOverAt16(day) {
    if (!this.isAlone && this.rng.chance(0.2)) return undefined;
    const draft = this.dayDraft(day);
    if (draft) return draft.typedOver;

    const { replica, registry } = this.room();
    const writing = new DayWriting(replica.holding("journal"), day, registry);
    const isClaimed = replica.meta.state === "anon" || writing.claims.length > 0 || (!writing.isHeld && !firstPullComplete(replica, SCOPE, [SCOPE]));
    if (!isClaimed) return null;
    return writing.document.body === "" ? undefined : writing.document;
  }

  // The web writes over the page its server holds, and at times what the phone shows its reader is typed there again. From
  // version 17 it may also delete, offline, the page it last loaded, which the phone may have written on since.
  elsewhere() {
    if (this.isAlone) return;
    const day = this.rng.pick(DAYS);
    const account = this.rng.pick(ACCOUNTS);
    const { scenario } = this;
    const loaded = this.loaded.get(`${account} ${day}`);
    if (scenario.servers !== null && loaded && this.rng.chance(0.4)) return this.deletedOffline(day, account, loaded);

    const served = scenario.served(day, account) ?? "";
    const shown = this.reader === account ? this.read().find((page) => page.day === day)?.body ?? "" : "";
    const seen = this.rng.chance(0.3) ? `${served} ${shown}` : served;
    const before = scenario.standing(day, account);
    const body = this.composed(seen, account, true);
    scenario.elsewhere(body, { day, account });
    this.noteElsewhere(day, account, seen, body, before);
    if (this.rng.chance(0.5)) this.loaded.set(`${account} ${day}`, scenario.standing(day, account));
    this.count("elsewhere");
  }

  // The web deletes a day whose words wait on the phone, over the page its server holds.
  deletedWhereWordsWait() {
    const { scenario } = this;
    const { activeReplica } = this.stores.own;
    const { meta, device } = activeReplica;
    const queued = activeReplica.entries().map(({ intent }) => intent.cmd).filter((cmd) => cmd?.name === "journal.savePage").map(({ args }) => args.day);
    const day = DAYS.find((one) => (queued.includes(one) || device.journal?.[`unsentPage:${one}`]) && scenario.served(one, meta.account));
    if (this.isAlone || meta.state !== "bound" || day === undefined) return;

    const before = scenario.standing(day, meta.account);
    const seen = before.document.body;
    for (const word of words(seen)) this.owed.delete(word);
    scenario.elsewhere("", { day, account: meta.account });
    this.noteElsewhere(day, meta.account, seen, "", before);
    this.count("web deleted where words wait");
  }

  // The web saved `body` over the text it saw.
  noteElsewhere(day, account, seen, body, before) {
    const { scenario } = this;
    this.noteTaken(account, new Map([[day, before?.document.body ?? ""]]));

    const received = this.received.get(account);
    for (const word of words(`${seen} ${body}`)) received.add(word);
    if (body === "" && scenario.servers !== null) this.noteClearing(scenario.standing(day, account).stamp, before?.stamp ?? null, received, before);
  }

  deletedOffline(day, account, loaded) {
    const { scenario } = this;
    const before = [scenario.standing(day, account), scenario.versions(day, account)];
    const isWrittenOn = jcs(before[0].stamp) !== jcs(loaded.stamp);
    if (!isWrittenOn) for (const word of words(loaded.document.body)) this.owed.delete(word);

    scenario.elsewhere("", { day, account, over: loaded.stamp });
    if (isWrittenOn && before[0].document.body !== "")
      assert.deepEqual([scenario.standing(day, account), scenario.versions(day, account)], before, "a page the web never loaded stands");
    else {
      this.noteTaken(account, new Map([[day, before[0].document.body]]));
      this.noteClearing(scenario.standing(day, account).stamp, loaded.stamp, this.received.get(account), before[0]);
    }
    this.loaded.delete(`${account} ${day}`);
    this.count(isWrittenOn ? "web deleted a page written on since" : "web deleted offline");
  }

  // A clearing made on the page `over`, which left a day blank where `before` stood. Over a blank page it takes no more.
  noteClearing(stamp, over, received, before) {
    const wasBlank = before !== null && before.document.body === "";
    const earlier = wasBlank ? this.clearings.get(jcs(before.stamp)) ?? { over: before.stamp, received: [] } : { over, received: [] };
    this.clearings.set(jcs(stamp), { over: earlier.over, received: new Set([...earlier.received, ...received]) });
  }

  // The words of an unsent page a clearing may take: those its device had received, and up to version 16 all written before it
  // over a page the phone held.
  takenByClearing(page, { stamp, latest, over }) {
    if (page?.x.body.text !== "") return [];
    const clearing = this.clearings.get(jcs(page.f.documentStamp[0]));
    const isBefore = compareDocumentStamps(stamp, page.f.documentStamp[0]) < 0 && over.length > 0;
    return words(latest.body).filter((word) => (clearing ? clearing.received.has(word) : isBefore));
  }

  // The words the last exchange took off an account's pages, and by whose save.
  noteTaken(account, bodies, saves = new Map()) {
    for (const [day, body] of bodies) {
      const left = words(this.scenario.served(day, account) ?? "");
      for (const word of words(body)) if (!left.includes(word)) this.takenBy.set(word, saves.get(day) ?? null);
    }
  }

  exchange() {
    const journal = this.journalStore;
    if (!this.isOnline) return;
    if (this.build === "carry" && this.rng.chance(0.3)) this.exchangeWith("shared", {});
    if (journal === null) return;
    this.resumeSignIn(journal);
    this.exchangeWith(journal.store, journal);
  }

  exchangeWith(store, { build }) {
    const kind = this.rng.int(4);
    if (kind === 0) this.scenario.pull(store, { build });
    if (kind === 1) this.settle(store, build);
    if (kind >= 2) this.push(store, build, this.rng.chance(0.25));
  }

  // Settles a store's claims and unsent pages. An older build settles each claim over the confirmed page, and so over what it
  // settled or saved on the day just before: version 16 loses those words, and no carry can tell. Version 17 loses words
  // here only where the page or the row was cleared since the other was written.
  settle(store, build) {
    const { activeReplica } = this.stores[store];
    if (build) {
      // A save it settles beside another claim says it was written over that one, so the page's own words may return.
      const days = Object.entries(activeReplica.device.journal ?? {}).filter(([key]) => isClaimKey(key)).map(([, { day }]) => day);
      for (const day of DAYS.filter((one) => days.filter((other) => other === one).length > 1))
        for (const word of words(activeReplica.confirmedRow(SCOPE, "page", day)?.x.body.text ?? "")) this.takenBack.delete(word);

      const before = this.standing(activeReplica);
      this.scenario.step({ op: "settle", store, build });
      const after = this.standing(activeReplica);
      this.lose(before.filter((word) => !after.includes(word)), "to a claim at 16");
      return;
    }

    const rows = Object.entries(structuredClone(activeReplica.device.journal ?? {})).filter(([key]) => key.startsWith("unsentPage:"));
    this.noteSaves();
    const outcomes = this.scenario.step({ op: "settle", store }) ?? [];
    for (const { outcome } of outcomes) this.count(`settled ${outcome}`);

    for (const [key, row] of rows) {
      if (Object.hasOwn(activeReplica.device.journal, key)) continue;
      const day = key.slice("unsentPage:".length);
      const page = activeReplica.confirmedRow(SCOPE, "page", day);
      const taken = this.takenByClearing(page, row);
      this.lose(taken, "cleared since");

      const saved = activeReplica.entries().map(({ intent }) => intent.cmd).filter((cmd) => cmd?.name === "journal.savePage" && cmd.args.day === day).at(-1);
      // The save was written when the row was, whatever this device was shown since.
      if (saved && !this.shownAt.has(jcs(saved.args.stamp))) this.shownAt.set(jcs(saved.args.stamp), this.shownAt.get(jcs(row.stamp)));
      const isCleared = page !== undefined && this.clearings.has(jcs(page.f.documentStamp[0])) && compareDocumentStamps(row.stamp, page.f.documentStamp[0]) < 0;
      if (saved && isCleared && words(saved.args.body).some((word) => !taken.includes(word))) this.count("an unsent page stood over a delete that had not seen it");
      if (row.latest.body === "" && saved) this.lose(words(page?.x.body.text ?? "").filter((word) => !words(saved.args.body).includes(word)), "cleared since");
    }
  }

  // What each queued save was written over, by content stamp, and what the phone had shown when it or a row was written.
  noteSaves() {
    for (const store of this.livingStores) {
      for (const replica of store.replicas) {
        const rows = Object.entries(replica.device.journal ?? {}).filter(([key]) => key.startsWith("unsentPage:")).map(([, { stamp }]) => stamp);
        const saves = replica.entries().filter(({ intent }) => intent.cmd?.name === "journal.savePage").map(({ intent }) => intent.cmd.args.stamp);
        for (const stamp of [...rows, ...saves]) if (!this.shownAt.has(jcs(stamp))) this.shownAt.set(jcs(stamp), { at: (this.moment += 1), words: new Set(this.shown), build: this.build });

        const queued = new Map();
        for (const { intent } of replica.entries()) {
          if (intent.cmd?.name !== "journal.savePage") continue;
          const { day, stamp } = intent.cmd.args;
          const page = replica.confirmedRow(SCOPE, "page", day)?.f.documentStamp[0] ?? null;
          // A save written while another of its day waits is written over that one, which the screen drew. An older build's
          // names no page.
          const { over: named = page } = intent.cmd.args;
          const over = queued.get(day) ?? (named === null ? [] : [jcs(named)]);
          if (!this.writtenOver.has(jcs(stamp))) this.writtenOver.set(jcs(stamp), over);
          queued.set(day, [...this.writtenOver.get(jcs(stamp)), jcs(stamp)]);
        }
      }
    }
  }

  // One push, with what the server made of it: a save or a claim takes effect once. Of two saves of a page the later stands
  // (A.3 savePage step 2), and it takes words with it only where it was written before its device pulled the other.
  push(store, build, isLost) {
    this.noteSaves();
    const { scenario } = this;
    const key = scopeKey(this.stores[store].activeReplica.meta.account);
    const before = store === "own" ? scenario.servers.own : scenario.older;
    const receipts = (server) => server.product.journalClaims?.[key] ?? {};
    const claimed = new Set(Object.keys(receipts(before)));
    const pageBefore = new Map(before.rowsOf(key).filter(({ t }) => t === "page").map((row) => [row.id, { stamp: jcs(row.f.documentStamp[0]), body: row.x.body.text }]));
    const response = scenario.push(store, { build, isLost });
    if (response === null || (store === "shared" && !build)) return response;

    const after = store === "own" ? scenario.servers.own : scenario.older;
    const saves = this.stores.requests[store].intents.map(({ cmd }) => cmd).filter((cmd) => cmd?.name === "journal.savePage").map(({ args }) => args);
    for (const { stamp } of saves) if (!this.sentAt.has(jcs(stamp))) this.sentAt.set(jcs(stamp), (this.moment += 1));
    if (store === "own") for (const args of saves) this.checkDelete(key, args, saves, before, after);
    this.noteTaken(this.stores[store].activeReplica.meta.account, new Map([...pageBefore].map(([day, { body }]) => [day, body])),
      new Map(saves.map(({ day, stamp }) => [day, jcs(stamp)]).reverse()));
    if (store === "own") for (const { day, stamp, over } of saves.filter((save) => save.body === "")) {
      if (jcs(after.row(key, "page", day).f.documentStamp[0]) !== jcs(stamp)) continue;
      // Made on a save sent with it, it found that save's page.
      const isOverSent = saves.some((save) => save.day === day && save.body !== "" && jcs(save.stamp) === jcs(over));
      this.noteClearing(stamp, over, this.shownAt.get(jcs(stamp)).words, isOverSent ? null : confirmedPage(before.rowsOf(key), day));
    }

    for (const { cmd } of this.stores.requests[store].intents) {
      if (cmd === undefined) continue;
      const isClaim = cmd.name === "journal.claimPage";
      const effect = isClaim ? cmd.args.claimId : jcs(cmd.args.stamp);
      const page = after.row(key, "page", cmd.args.day);
      const replaced = pageBefore.get(cmd.args.day);
      const stands = page && jcs(page.f.documentStamp[0]) === effect;
      const landed = isClaim ? !claimed.has(effect) && Object.hasOwn(receipts(after), effect) : stands && replaced?.stamp !== effect;
      if (landed) this.effects.set(effect, (this.effects.get(effect) ?? 0) + 1);
      if (isClaim) continue;

      const isAdmitted = response.body.results?.some(({ s }) => s === "ok");
      if (isAdmitted && !stands) {
        const clearing = this.clearings.get(jcs(page.f.documentStamp[0]));
        const hasSeenPage = !clearing || (clearing.over !== null && compareDocumentStamps(cmd.args.stamp, clearing.over) <= 0);
        this.lose(words(cmd.args.body).filter((word) => hasSeenPage || clearing.received.has(word)), "to a later save");
      }
      if (landed && replaced?.body === "" && compareDocumentStamps(cmd.args.stamp, JSON.parse(replaced.stamp)) < 0) this.count("a save came back over a delete that had not seen it");
      if (landed && replaced && !this.writtenOver.get(effect).includes(replaced.stamp))
        this.lose(words(replaced.body).filter((word) => !words(cmd.args.body).includes(word)), "to a save sent before the page was pulled");
    }
    if (isLost) this.count("answer lost");
    return response;
  }

  // The ruling on a delete (journal-service.md R-16): of the words it erased from the page and its older versions, the phone
  // had shown each one when the delete was written, or it had left the page by another writer's save, or by one of its own
  // that was already sent. A delete an older build wrote goes after the saves it found unsent, and one of them may take it.
  checkDelete(key, { day, body, stamp }, saves, before, after) {
    const replaced = before.row(key, "page", day);
    if (body !== "" || !replaced || replaced.x.body.text === "") return;
    if (jcs(after.row(key, "page", day).f.documentStamp[0]) !== jcs(stamp)) {
      this.count("phone deleted a page written on since");
      return;
    }

    const written = this.shownAt.get(jcs(stamp));
    const wasSent = (save) => this.sentAt.get(save) < written.at;
    const standing = words(replaced.x.body.text).filter((word) => !written.words.has(word));
    const earlier = saves.filter((save) => save.day === day && save.stamp !== stamp && wasSent(jcs(save.stamp)));
    if (standing.length > 0) this.count("phone deleted what its sent save had replaced");
    assert.ok(standing.length === 0 || earlier.length > 0, `the delete of ${day} took ${standing} off the page, never shown here`);

    const versions = words((before.revisions[key] ?? []).filter(({ id }) => id === day).map(({ text }) => text).join(" "));
    for (const word of versions.filter((one) => !words(replaced.x.body.text).includes(one) && !written.words.has(one))) {
      const by = this.takenBy.get(word);
      if (by) this.count("phone deleted what its sent save had replaced");
      assert.ok(!by || written.build === "older" || wasSent(by), `the delete of ${day} took ${word} from its older versions, never shown here`);
    }
    this.count("phone deleted");
  }

  // What was written signed out becomes the account's, unless it is discarded, which is asked only where the account has pages.
  signs(store, account, { build, decisions } = {}) {
    const held = this.stores[store].anonReplica();
    const texts = held ? this.written({ replicas: [held] }) : [];
    const isAsked = this.pages().some((page) => page.account === account && page.body !== "");
    const isDiscarded = isAsked && decisions?.journal === "discard";
    this.scenario.signIn(store, { account, build, decisions });
    const isJournals = store === "own" || build === "older";
    if (isJournals && !isDiscarded) for (const word of texts.flatMap(({ body }) => words(body))) this.readers.get(word).add(account);
  }

  resumeSignIn({ store, build }) {
    const { pendingSignIn } = this.stores[store].meta;
    if (!pendingSignIn) return;
    this.signs(store, pendingSignIn.account, { build, decisions: { journal: "add" } });
    this.count("sign-in resumed");
  }

  signIn() {
    if (!this.isOnline || this.stores.shared.activeReplica.meta.state === "bound") return;
    if (this.build === "older" && this.scenario.servers !== null) return;
    const account = this.rng.chance(0.7) ? "A" : "B";
    const decisions = { journal: this.rng.chance(0.85) ? "add" : "discard" };
    const { build } = this.ofBuild;
    const run = () => {
      this.signs("shared", account, { build, ...(build ? { decisions } : {}) });
      if (!build && this.isCarried && this.scenario.servers === null) this.stores.own.meta.pendingSignIn = { account };
      if (!build && this.isCarried && this.scenario.servers !== null) this.signs("own", account, { decisions });
    };
    if (decisions.journal === "discard" && (build || this.isCarried)) this.discarding(run);
    else run();
    this.count(this.isCarried || build ? "sign-in" : "sign-in between runs");
  }

  signOut() {
    if (this.stores.shared.activeReplica.meta.state !== "bound") return;
    const choice = this.rng.chance(0.7) ? "keep" : "discard";
    const { build } = this.ofBuild;
    const run = () => {
      this.scenario.signOut("shared", choice, { build });
      if (!build && this.isCarried && this.stores.own.activeReplica.meta.state === "bound") this.scenario.signOut("own", choice);
      if (!build && this.isCarried) delete this.stores.own.meta.pendingSignIn;
    };
    if (choice === "discard" && (build || this.isCarried)) this.discarding(run);
    else run();
    this.count(this.isCarried || build ? `sign-out ${choice}` : `sign-out ${choice} between runs`);
  }

  // The disk loses one of the two stores, and the app starts over what is left.
  loseStore() {
    if (this.isAlone) return;
    const name = this.rng.pick(["shared", "own"]);
    this.allowing(`with the ${name} store`, () => this.scenario.lose(name));
    this.count(`${name} store lost`);
    this.restart();
  }

  // The app is killed, perhaps updated or put back to the older build, and started again. A version 17 build runs the carry,
  // which may die or fail after any of its transactions.
  restart() {
    this.scenario.restart();
    this.editor = null;
    this.count("restart");
    if (this.rng.chance(0.5) && !((this.isAlone || this.hasMoved) && this.build === "carry")) this.build = this.build === "older" ? "carry" : "older";
    if (this.build === "older") return;
    this.carry(this.rng.pick([0, 1, 2, 3, 3, 3]));
  }

  // A run takes no word of a page off the screen but where the day was cleared since the word was written, a later page an older
  // build pulled of it, the draft an older build's editor holds of it, or signed-out writing an account took there.
  carry(commits) {
    const { reader } = this;
    const drawnBefore = this.read();
    const kind = this.scenario.step({ op: "carry", commits });
    this.count(`carry ${kind} ${kind === "nothing" ? 3 : commits}`);

    const cleared = (day) => this.stores.own.replicas.some((replica) => (
      replica.device.journal?.[`unsentPage:${day}`]?.latest.body === "" || replica.confirmedRow(SCOPE, "page", day)?.x.body.text === ""));

    if (this.reader === reader) {
      const drawn = new Map(this.read().map((page) => [page.day, page]));
      const accounts = this.stores.own.replicas.filter(({ meta }) => meta.state !== "anon");
      const taken = new Set(this.written({ replicas: accounts }).flatMap(({ body }) => words(body)));
      for (const { day, from, body } of drawnBefore) {
        const now = drawn.get(day);
        const isLater = kind === "add" && (from === "page" || now?.from === "draft");
        const isDrawn = (word) => !this.owed.has(word) || words(now?.body ?? "").includes(word) || (reader === "signed out" && taken.has(word));
        assert.ok(isLater || cleared(day) || words(body).every(isDrawn), `the carry (${kind}) took words of ${day} off the screen`);
      }
    }
    if (this.isCarried) this.followSeat();
  }

  // The app brings the own store's seat to the shared one's, where an older build signed in or out meanwhile.
  followSeat() {
    const seat = this.stores.shared.activeReplica.meta;
    const { own } = this.stores;
    const { state, account } = own.activeReplica.meta;
    if (state === "bound" && (seat.state !== "bound" || seat.account !== account)) this.scenario.signOut("own", "keep");
    if (seat.state !== "bound") delete own.meta.pendingSignIn;
    else if (own.activeReplica.meta.state === "anon") own.meta.pendingSignIn = { account: seat.account };
  }

  check(before, what) {
    this.noteSaves();
    const places = this.places();
    for (const word of this.owed) assert.ok(places.has(word), `${word} is nowhere after ${what}`);
    for (const [effect, times] of this.effects) assert.equal(times, 1, `${effect} took effect ${times} times`);

    const { reader } = this;
    const drawn = this.read();
    for (const { body } of drawn) for (const word of words(body)) this.shown.add(word);
    for (const { day, body } of drawn) for (const word of words(body)) assert.ok(this.readers.get(word).has(reader), `${reader} reads ${word} of ${day} after ${what}`);
    // Up to version 16 two claims of a day settle over each other, which can bring back what the page took back.
    if (this.build === "older") for (const { body } of drawn) for (const word of words(body)) this.takenBack.delete(word);
    if (this.isAlone) for (const { day, body } of drawn) for (const word of words(body)) assert.ok(!this.takenBack.has(word), `${word} of ${day} came back after ${what}`);
    for (const { account, body } of this.pages()) for (const word of words(body)) assert.ok(this.readers.get(word).has(account), `${account}'s page holds ${word} after ${what}`);

    // A cleared day keeps no older version of itself.
    for (const server of [this.journalServer, this.scenario.older]) for (const { account, day, body } of this.pages(server)) {
      const versions = (server.revisions[scopeKey(account)] ?? []).filter(({ id }) => id === day);
      assert.ok(body !== "" || versions.length === 0, `${account}'s ${day} keeps an older version after ${what}`);
    }

    for (const replica of this.stores.own.replicas) this.checkOwn(replica);

    if (before.build === this.build && before.replica === this.seat) {
      const { replica } = this.room();
      const isCleared = (day) => replica.confirmedRow(SCOPE, "page", day)?.x.body.text === "";
      const days = new Set(drawn.map(({ day }) => day));
      // A draft another took the place of is kept apart, where no page draws it.
      for (const { day, from, body } of before.drawn) {
        const stands = days.has(day) || from === "draft" || isCleared(day) || words(body).every((word) => !this.owed.has(word));
        assert.ok(stands, `${day} left the screen at ${what}`);
      }
    }
  }

  checkOwn(replica) {
    for (const [scope, { digest }] of Object.entries(replica.cursors)) assert.equal(digest, scopeDigest(replica.confirmedRows(scope)));
    const rows = replica.device.journal ?? {};
    for (const [key, row] of Object.entries(rows)) {
      const { value } = journalRailsRegistry.products.journal.device[key.split(":")[0]];
      assert.equal(checkDomain(value, row), null, key);
      if (!key.startsWith("unsentPage:")) continue;
      const { ms, counter } = rows.contentClock;
      assert.ok(row.stamp.ms < ms || (row.stamp.ms === ms && row.stamp.counter <= counter), `${key} is stamped above the content clock`);
    }
  }

  // Where the room reads: its store, who is at it, and how many stores were lost by then.
  get seat() {
    const { device, replica } = this.room();
    const lost = ["shared", "own"].map((name) => this.seen[`${name} store lost`] ?? 0);
    return [device === this.stores.own, replica.meta.state, replica.meta.account, ...lost].join(":");
  }

  play() {
    const { rng } = this;
    const moves = [
      ["write", 5, () => this.write()],
      ["draft", 0.8, () => this.draft()],
      ["openEditor", 2, () => this.openEditor()],
      ["elsewhere", this.hasMoved ? 4 : 1.2, () => this.elsewhere()],
      ["deletedWhereWordsWait", 4, () => this.deletedWhereWordsWait()],
      ["exchange", 9, () => this.exchange()],
      ["restart", 2, () => this.restart()],
      ["signIn", 1.2, () => this.signIn()],
      ["signOut", 0.7, () => this.signOut()],
      ["loseStore", 0.1, () => this.loseStore()],
      ["network", 1, () => { this.isOnline = !this.isOnline || rng.chance(0.5); }],
      ["switch", 0.5, () => { if (this.scenario.servers === null && this.word > 4) this.scenario.switched(); }],
    ];
    const total = moves.reduce((sum, [, weight]) => sum + weight, 0);
    for (let k = 0; k < steps; k++) {
      let at = rng.int(10_000) / 10_000 * total;
      const [name, , move] = moves.find(([, weight]) => (at -= weight) < 0) ?? moves[0];
      const before = { build: this.build, replica: this.seat, drawn: this.read() };
      move();
      this.check(before, `${name} (step ${k})`);
    }
    this.finish();
    return this.seen;
  }

  // At last the version 17 build runs to the end online, for each account in turn: nothing waits but drafts, and the phone
  // shows what its service holds.
  finish() {
    const { scenario } = this;
    if (scenario.servers === null) scenario.switched();
    this.build = "carry";
    this.isOnline = true;
    scenario.restart();
    this.carry(3);

    const { own, shared } = this.stores;
    for (const account of [own.meta.pendingSignIn?.account ?? own.activeReplica.meta.account ?? "A", ...ACCOUNTS]) {
      delete own.meta.pendingSignIn;
      const { meta } = own.activeReplica;
      if (meta.state === "bound" && meta.account !== account) scenario.signOut("own", "keep");
      if (own.activeReplica.meta.state !== "bound") this.signs("own", account, { decisions: { journal: "add" } });
      this.comesToRest();
    }
    assert.deepEqual(shared.replicas.flatMap((replica) => Object.keys(replica.device.journal ?? {})), []);
  }

  comesToRest() {
    let isQuiet = false;
    for (let round = 0; round < 60 && !isQuiet; round++) {
      this.scenario.pull("own");
      this.settle("own");
      isQuiet = this.push("own", undefined, false) === null && round > 1;
      this.check({ build: null }, "the last sync");
    }

    const { activeReplica } = this.stores.own;
    assert.deepEqual(activeReplica.entries(), []);
    assert.deepEqual(Object.keys(activeReplica.device.journal ?? {}).filter((key) => key !== "contentClock" && !isDraftKey(key)), []);
    for (const { day, from, body } of this.read()) if (from !== "draft") assert.equal(body, this.scenario.served(day, activeReplica.meta.account));
  }
}

test(`journal's carry in random play: ${runs} plays of ${steps} steps from seed ${first}`, () => {
  const totals = {};
  for (let seed = first; seed < first + runs; seed++) {
    const play = new Play(seed);
    try {
      for (const [event, count] of Object.entries(play.play())) totals[event] = (totals[event] ?? 0) + count;
    } catch (error) {
      const tail = play.scenario.steps.slice(-14).map(({ response, ...step }) => JSON.stringify(step).slice(0, 220));
      error.message = [`seed ${seed}: ${error.message}`, ...tail].join("\n");
      throw error;
    }
  }
  if (process.env.FUZZ_SHOW) console.log(totals);
  if (runs >= 200 && steps >= 60) assert.deepEqual(EVENTS.filter((event) => !totals[event]), [], "events the play never met");
});
