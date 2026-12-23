// The carry of journal (§7.13) and its unsent pages (A.3) in random play: a person writes on a phone and on the web, clears
// pages, leaves drafts, signs in and out of two accounts, loses the network, answers and a whole store, has the app killed at
// any step, puts an older build back, and the servers switch once. A word they wrote stands on a page or on the device until
// they take it back, or until one of the few rules a word is lost by takes it; no page leaves the screen, no word reaches
// another person, and nothing takes effect twice.

import assert from "node:assert/strict";
import test from "node:test";
import { livesInOwnStore } from "../../client/carry.js";
import { scopeDigest } from "../../core/digest.js";
import { jcs } from "../../core/jcs.js";
import { checkDomain } from "../../core/values.js";
import { isClaimKey, isDraftKey } from "../../journal/claims.js";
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
  "lost: to a later save", "lost: to a save sent before the page was pulled", "lost: cleared since", "lost: under a draft", "settled saved", "settled already",
  "settled held", "settled joined", "settled cleared", "settled unseen", "carry nothing 3",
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
    this.isOnline = true;
    this.word = 0;
    this.owed = new Set();
    this.takenBack = new Set();
    this.readers = new Map();
    this.writtenOver = new Map();
    this.effects = new Map();
    this.seen = {};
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
    const kind = this.rng.int(8);
    if (kind === 7 && mayClear && before.length > 0) {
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

  // A device draws a claim's id at random, so its order says nothing. A draft hides what else the device holds of its day,
  // and writing the day replaces that too.
  write() {
    const day = this.rng.pick(DAYS);
    const { replica } = this.room();
    const seen = this.read().find((page) => page.day === day);
    const confirmed = replica.confirmedRow(SCOPE, "page", day)?.x.body.text ?? "";
    const held = this.written({ replicas: [replica] }).filter((text) => text.day === day && !text.isDraft).map((text) => text.body);
    const beneath = seen?.from === "draft" ? words([confirmed, ...held].join(" ")) : [];
    const erased = this.build === "carry" && seen === undefined ? words(replica.device.journal?.[`unsentPage:${day}`]?.latest.body ?? "") : [];

    const { reader } = this;
    const body = this.composed(seen?.body ?? "", reader, reader !== "signed out");
    const claimId = `claim_${String(this.rng.int(1e8)).padStart(8, "0")}`;
    this.scenario.write(body, { day, claimId, ...this.ofBuild, mood: this.rng.pick([null, 3]) });
    assert.equal(this.read().find((page) => page.day === day)?.body ?? "", body, `${day} is drawn as it was written`);
    // An older build draws one claim of a day, and an edit there leaves the others as they are.
    const left = this.build === "older" ? this.standing(this.room().replica) : [];
    for (const word of words(seen?.body ?? "")) if (![...words(body), ...left].includes(word)) this.takenBack.add(word);
    this.lose(beneath.filter((word) => !words(body).includes(word)), "under a draft");
    this.lose(erased, "cleared since");
    this.count("write");
  }

  draft() {
    const day = this.rng.pick(DAYS);
    const seen = this.read().find((page) => page.day === day)?.body ?? "";
    this.scenario.draft(this.composed(seen, this.reader, false), { day, ...this.ofBuild });
    this.count("draft");
  }

  // The web writes over the page its server holds, and at times what the phone shows its reader is typed there again.
  elsewhere() {
    if (this.isAlone) return;
    const day = this.rng.pick(DAYS);
    const account = this.rng.pick(ACCOUNTS);
    const served = this.scenario.served(day, account) ?? "";
    const shown = this.reader === account ? this.read().find((page) => page.day === day)?.body ?? "" : "";
    const seen = this.rng.chance(0.3) ? `${served} ${shown}` : served;
    this.scenario.elsewhere(this.composed(seen, account, true), { day, account });
    this.count("elsewhere");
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
    const outcomes = this.scenario.step({ op: "settle", store }) ?? [];
    for (const { outcome } of outcomes) this.count(`settled ${outcome}`);

    for (const [key, row] of rows) {
      if (Object.hasOwn(activeReplica.device.journal, key)) continue;
      const day = key.slice("unsentPage:".length);
      const page = activeReplica.confirmedRow(SCOPE, "page", day);
      const isClearedSince = page?.x.body.text === "" && compareDocumentStamps(row.stamp, page.f.documentStamp[0]) < 0;
      if (isClearedSince) this.lose(words(row.latest.body), "cleared since");

      const saved = activeReplica.entries().map(({ intent }) => intent.cmd).filter((cmd) => cmd?.name === "journal.savePage" && cmd.args.day === day).at(-1);
      if (row.latest.body === "" && saved) this.lose(words(page?.x.body.text ?? "").filter((word) => !words(saved.args.body).includes(word)), "cleared since");
    }
  }

  // What each queued save was written over, by content stamp.
  noteSaves() {
    for (const store of this.livingStores) {
      for (const replica of store.replicas) {
        const queued = new Map();
        for (const { intent } of replica.entries()) {
          if (intent.cmd?.name !== "journal.savePage") continue;
          const { day, stamp } = intent.cmd.args;
          const page = replica.confirmedRow(SCOPE, "page", day);
          // A save written while another of its day waits is written over that one, which the screen drew.
          const over = queued.get(day) ?? (page ? [jcs(page.f.documentStamp[0])] : []);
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
      if (isAdmitted && !stands) this.lose(words(cmd.args.body), "to a later save");
      if (landed && replaced && !this.writtenOver.get(effect).includes(replaced.stamp))
        this.lose(words(replaced.body).filter((word) => !words(cmd.args.body).includes(word)), "to a save sent before the page was pulled");
    }
    if (isLost) this.count("answer lost");
    return response;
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
    this.count("restart");
    if (this.rng.chance(0.5) && !(this.isAlone && this.build === "carry")) this.build = this.build === "older" ? "carry" : "older";
    if (this.build === "older") return;
    this.carry(this.rng.pick([0, 1, 2, 3, 3, 3]));
  }

  // A run takes no word of a page off the screen but where the day was cleared since the word was written, a later page an older
  // build pulled of it, the draft an older build's editor holds of it, or signed-out writing an account took there.
  carry(commits) {
    const { reader } = this;
    const drawnBefore = this.read();
    const textsBefore = this.livingStores.flatMap((store) => this.written(store));
    const kind = this.scenario.step({ op: "carry", commits });
    this.count(`carry ${kind} ${kind === "nothing" ? 3 : commits}`);

    const cleared = (day) => this.stores.own.replicas.some((replica) => (
      replica.device.journal?.[`unsentPage:${day}`]?.latest.body === "" || replica.confirmedRow(SCOPE, "page", day)?.x.body.text === ""));
    const textsAfter = new Set(this.livingStores.flatMap((store) => this.written(store)).flatMap(({ body }) => words(body)));
    for (const { day, body } of textsBefore) if (cleared(day)) this.lose(words(body).filter((word) => !textsAfter.has(word)), "cleared since");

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
      ["draft", 0.4, () => this.draft()],
      ["elsewhere", 1.2, () => this.elsewhere()],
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
