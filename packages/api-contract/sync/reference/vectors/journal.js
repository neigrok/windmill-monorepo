// Journal admission, retention, content-clock and client vectors.
import { readFileSync } from "node:fs";
import { CONSTANTS } from "../core/constants.js";
import { replaceRow } from "../core/digest.js";
import { Registry } from "../core/registry.js";
import { JournalProduct, nextDocumentStamp } from "../journal/product.js";
import { admit } from "../server/admit.js";
import { ServerState } from "../server/state.js";
import { push } from "../server/push.js";
import { Device, Replica } from "../client/replica.js";
import { ACTOR, composedRegistry, vector } from "./fixtures.js";
import { runSteps } from "./steps.js";
export const journalRegistry = new Registry(
  JSON.parse(readFileSync(new URL("../../journal.registry.json", import.meta.url), "utf8")),
);
// Journal's own composition, version 17: the registry its service and the apps' journal stores speak.
export const journalRailsRegistry = composedRegistry(new URL("../../../journal/sync/", import.meta.url));
export const journalProduct = new JournalProduct();
const NOW = 1760000000000,
  DAY = "2026-10-01",
  KEY = "acct:A/journal";
const ORIGIN = {
  kind: "replica",
  account: "A",
  replica: "rp_00000000000000000000000000000001",
  n: 1,
};
const SERVER = { kind: "server", account: "A" };
const content = (ms = NOW - 100, counter = 0, actor = "old:writer") => ({
  ms,
  counter,
  actor,
});
const args = (edit = {}) => ({
  day: DAY,
  body: "New words.",
  mood: null,
  energy: null,
  source: "typed",
  stamp: content(),
  ...edit,
});
const claimArgs = (edit = {}) => {
  const { stamp, ...out } = args(edit);
  return { ...out, claimId: edit.claimId ?? "claim_00000001" };
};
const command = (name, args, d) => ({
  scope: "self/journal",
  cmd: { name, args },
  ...(d ? { d } : {}),
});
const save = (a, d) => command("journal.savePage", args(a), d);
const claim = (a, d) => command("journal.claimPage", claimArgs(a), d);
const regs = (f, stamp) =>
  Object.fromEntries(Object.entries(f).map(([k, v]) => [k, [v, stamp]]));
const page = (edit = {}) => ({
  t: "page",
  id: DAY,
  f: regs(
    { mood: 6, energy: 3, source: "typed", documentStamp: content(NOW - 200) },
    `${NOW - 200}:0:srv`,
  ),
  x: { body: { text: "Account words.", rev: 1, merged: false } },
  seq: 1,
  rc: NOW - 200,
  ru: NOW - 200,
  ...edit,
});
const empty = () =>
  ServerState.empty({
    epoch: "ep-1",
    accounts: { A: { name: "Ann" }, B: { name: "Bob" } },
  }).toJSON();
function state(rows = [], revisions = [], product = {}) {
  const s = new ServerState(empty()),
    scope = s.insertScope(KEY, { kind: "product", owner: "A" });
  for (const row of rows) {
    s.putRow(KEY, row);
    scope.digest = replaceRow(
      scope.digest,
      undefined,
      s.row(KEY, row.t, row.id),
    );
  }
  scope.seq = Math.max(
    0,
    ...rows.map((r) => r.seq),
    ...revisions.map((r) => r.rev),
  );
  if (revisions.length) s.revisions[KEY] = structuredClone(revisions);
  s.product = structuredClone(product);
  return s.toJSON();
}
function admittedUnder(registry, name, { state: before, origin, intent, serverNow }) {
  const outcome = admit({
    state: new ServerState(before),
    registry,
    product: journalProduct,
    origin,
    intent,
    serverNow,
    limits: CONSTANTS,
  });
  return vector(
    name,
    { state: before, origin, intent, serverNow },
    { result: outcome.result, state: outcome.state.toJSON() },
  );
}
const admission = (name, intent, before = state(), origin = ORIGIN, serverNow = NOW) =>
  admittedUnder(journalRegistry, name, { state: before, origin, intent, serverNow });
// A page rewritten twice, beside another day rewritten once.
const archived = (id, rev, text) => ({
  t: "page",
  id,
  field: "body",
  rev,
  text,
  archivedAt: NOW - 1000 + rev,
  documentStamp: content(NOW - 2000 + rev),
});
const rewritten = (text, ...others) =>
  state(
    [page({ x: { body: { text, rev: 4, merged: false } }, seq: 4 }), ...others],
    [
      archived(DAY, 1, "First words."),
      archived(DAY, 2, "Second words."),
      archived("2026-10-02", 3, "Another day's words."),
    ],
  );
export function admissionVectors() {
  const old = state([page()]);
  // An account page stored spoken; one whose body holds no text is only what Appendix D's adoption could leave.
  const spokenPage = (text) =>
    state([
      page({
        f: regs(
          { mood: 6, energy: 3, source: "spoken", documentStamp: content(NOW - 200) },
          `${NOW - 200}:0:srv`,
        ),
        x: { body: { text, rev: 1, merged: false } },
      }),
    ]);
  const spoken = spokenPage("Account words.");
  const emptied = admission("emptied spoken page", save({ body: "" }), spoken);
  const cleared = admission(
    "clearing erases every older version of its day and archives nothing",
    save({ body: "" }),
    rewritten("Account words."),
  );
  const out = [
    admission("new whole page", save()),
    admission("server-origin whole page", save(), old, SERVER),
    admission(
      "equal stamp retains stored bytes and scales",
      save({ stamp: content(NOW - 200), body: "Tie loser.", mood: 10 }),
      old,
    ),
    admission(
      "older stamp retains row",
      save({ stamp: content(NOW - 300) }),
      old,
    ),
    admission(
      "counter orders content",
      save({ stamp: content(NOW - 200, 1) }),
      old,
    ),
    admission(
      "actor orders content including colon",
      save({ stamp: content(NOW - 200, 0, "z:writer") }),
      old,
    ),
    admission(
      "future content does not advance envelope",
      save({ stamp: content(NOW + 999999999) }),
      old,
    ),
    admission(
      "unset legacy stamp accepted",
      save({ stamp: content(0, 0, "") }),
    ),
    admission(
      "nonzero empty actor refused",
      save({ stamp: content(1, 0, "") }),
    ),
    admission(
      "blank persisted resource remains in feed but invisible",
      save({ body: "" }),
    ),
    admission("ratings without writing stay invisible", save({ body: "", mood: 0, energy: 10 })),
    admission("Unicode whitespace with ratings stays invisible", save({ body: " \t\n\u00a0\u1680\u2000\u2028\ufeff", mood: 4, energy: 8 })),
    admission(
      "scale-only save archives duplicate body",
      save({ body: "Account words.", mood: 0, energy: 10 }),
      old,
    ),
    cleared,
    admission(
      "clearing an empty page erases the older versions it still had",
      save({ body: "" }),
      rewritten(""),
    ),
    admission(
      "a stale clearing erases nothing",
      save({ body: "", stamp: content(NOW - 300) }),
      rewritten("Account words."),
    ),
    admission(
      "an edit older than the clearing cannot bring the page back",
      save({ body: "Account words, edited offline.", stamp: content(NOW - 150) }),
      cleared.expect.state,
    ),
    admission(
      "an edit newer than the clearing stands whole and archives nothing",
      save({ body: "Written after the clearing.", stamp: content(NOW - 50) }),
      cleared.expect.state,
    ),
    admission("blank legacy claim keeps account writing and ratings", claim({ body: " \n\ufeff", mood: 0, energy: 10, source: "spoken" }), old),
    admission(
      "empty outgoing head is not archived",
      save(),
      state([page({ x: { body: { text: "", rev: 1, merged: false } } })]),
    ),
    admission(
      "replacement clears merged without diff3",
      save(),
      state([
        page({ x: { body: { text: "Account words.", rev: 1, merged: true } } }),
      ]),
    ),
    admission(
      "first durable page and state atomic",
      save({}, [
        {
          t: "journalState",
          id: "journalState",
          f: regs(
            {
              placeholder: "retired",
              privacyLine: "retired",
              firstPage: "retired",
              scales: "retired",
            },
            `${NOW}:0:${ACTOR}`,
          ),
        },
      ]),
    ),
    admission(
      "pending cannot resurrect retired state",
      {
        scope: "self/journal",
        d: [
          {
            t: "journalState",
            id: "journalState",
            f: regs(
              { firstPage: "pending", scales: "pending" },
              `${NOW}:0:${ACTOR}`,
            ),
          },
        ],
      },
      state([
        {
          t: "journalState",
          id: "journalState",
          f: regs(
            { firstPage: "retired", scales: "retired" },
            `${NOW - 100}:0:srv`,
          ),
          seq: 1,
          rc: NOW - 100,
          ru: NOW - 100,
        },
      ]),
    ),
    admission(
      "replica bare delta forbidden",
      {
        scope: "self/journal",
        d: [{ t: "page", id: DAY, f: regs({ mood: 0 }, `${NOW}:0:${ACTOR}`) }],
      },
      old,
    ),
    admission(
      "server bare delta forbidden",
      {
        scope: "self/journal",
        d: [{ t: "page", id: DAY, f: { mood: [0, null] } }],
      },
      old,
      SERVER,
    ),
    admission(
      "internal marker cannot be smuggled",
      {
        scope: "self/journal",
        d: [
          {
            t: "page",
            id: DAY,
            x: { body: { text: "bad", base: { rev: 1 }, replace: true } },
          },
        ],
      },
      old,
      SERVER,
    ),
    admission(
      "bare delta beside command forbidden",
      save({}, [{ t: "page", id: DAY, f: { mood: [0, null] } }]),
      old,
      SERVER,
    ),
    admission(
      "claim account-first preserves null incoming scales",
      claim(),
      old,
    ),
    admission(
      "claim incoming zero scales replace the account's answers",
      claim({ mood: 0, energy: 10, source: "spoken" }),
      old,
    ),
    admission("claim typed words over a spoken account page stay spoken", claim(), spoken),
    admission("claim spoken words over a typed account page are spoken", claim({ source: "spoken" }), old),
    admission("claim typed words over an emptied spoken page are typed", claim(), emptied.expect.state),
    admission("claim typed words over an adopted blank page stored spoken are typed", claim(), spokenPage("")),
    admission(
      "claim typed words over an adopted whitespace-only page stored spoken are typed",
      claim(),
      spokenPage(" \n\t\u00a0"),
    ),
    admission(
      "claim typed words holding the spoken account page's words stay spoken",
      claim({ body: "Before\nAccount words.\nAfter" }),
      spoken,
    ),
    admission("claim empty account creates page", claim()),
    admission(
      "claim whitespace account yields local exact bytes",
      claim({ body: " local \n" }),
      state([page({ x: { body: { text: " \n", rev: 1, merged: false } } })]),
    ),
    admission(
      "claim whitespace local preserves account",
      claim({ body: " \n" }),
      old,
    ),
    admission(
      "a claim that leaves the page blank erases the older versions it still had",
      claim({ body: " \n" }),
      rewritten(""),
    ),
    admission(
      "claim recognizes included account paragraph",
      claim({ body: "Before\nAccount words.\nAfter" }),
      old,
    ),
    admission(
      "claim observes future legacy clock and carries counter",
      claim(),
      state([
        page({
          f: regs(
            {
              mood: 6,
              energy: 3,
              source: "typed",
              documentStamp: content(NOW + 10000000, 4294967295),
            },
            `${NOW - 200}:0:srv`,
          ),
        }),
      ]),
    ),
  ];
  for (const day of [
    "0000-01-01",
    "2026-02-29",
    "1900-02-29",
    "2026-13-01",
    "2026-04-31",
  ])
    out.push(admission(`invalid calendar ${day}`, save({ day })));
  for (const day of ["0001-01-01", "2000-02-29", "9999-12-31"])
    out.push(admission(`valid calendar ${day}`, save({ day })));
  for (const [name, edit] of [
    ["fractional mood", { mood: 1.5 }],
    ["bad energy", { energy: 11 }],
    ["strict source", { source: "bad" }],
    ["ms bound", { stamp: content(2 ** 53) }],
    ["counter bound", { stamp: content(NOW, 2 ** 32) }],
    ["actor controls", { stamp: content(NOW, 0, "\n") }],
    ["actor length", { stamp: content(NOW, 0, "x".repeat(65)) }],
  ])
    out.push(admission(name, save(edit)));
  const missing = save();
  delete missing.cmd.args.body;
  out.push(admission("missing body invalid", missing));
  out.push(
    admission(
      "raw oversized body checked before stale",
      save({ body: "😀".repeat(32769), stamp: content(0, 0, "") }),
      old,
    ),
  );
  out.push(
    admission("raw body at byte cap", save({ body: "😀".repeat(32768) })),
  );
  const first = admission("claim receipt first", claim(), old);
  out.push(
    first,
    admission("claim receipt replay no writes", claim(), first.expect.state),
    admission(
      "changed claim receipt conflicts",
      claim({ body: "different" }),
      first.expect.state,
    ),
  );
  for (const claimId of ["constructor", "toString", "hasOwnProperty", "__proto__"]) {
    const first = admission(`claim prototype id ${claimId} first`, claim({ claimId }), old);
    out.push(first,
      admission(`claim prototype id ${claimId} replay`, claim({ claimId }), first.expect.state),
      admission(`claim prototype id ${claimId} changed conflicts`, claim({ claimId, body: "different" }), first.expect.state));
  }
  out.push(
    admission(
      "joined cap rolls back receipt",
      claim({ body: "x".repeat(131061) }),
      old,
    ),
  );
  // Appendix D's adopted shape: a head over the cap and the retired first run, at the adoption's stamp.
  const adopted = `${NOW}:0:srv`;
  out.push(
    admission(
      "valid save replaces oversized adopted head",
      save({ stamp: content(NOW + 10000001) }),
      state(
        [
          page({
            f: regs(
              {
                mood: null,
                energy: null,
                source: "typed",
                documentStamp: content(NOW + 10000000, 42, "legacy:actor"),
              },
              adopted,
            ),
            x: { body: { text: "x".repeat(131073), rev: 1, merged: false } },
            rc: NOW - 900,
            ru: NOW - 900,
          }),
          {
            t: "journalState",
            id: "journalState",
            f: regs(
              {
                placeholder: "retired",
                privacyLine: "retired",
                firstPage: "retired",
                scales: "retired",
              },
              adopted,
            ),
            seq: 2,
            rc: NOW,
            ru: NOW,
          },
        ],
        [],
        { journalPages: { [KEY]: { [DAY]: { updatedAt: NOW - 900 } } } },
      ),
    ),
  );
  return out;
}
export function pruneExpanded(input) {
  return journalProduct.pruneRevisions({
    scopeKey: KEY,
    productState: {},
    serverNow: input.serverNow,
    archived: input.days.map((id) => ({ t: "page", id, field: "body" })),
    written: input.emptied.map((id) => ({ t: "page", id, x: { body: { text: "" } } })),
    revisions: input.revisions.map(({ day: id, bytes, ...rest }) => ({
      t: "page",
      id,
      field: "body",
      text: "x".repeat(bytes),
      ...rest,
    })),
  });
}
export function revisionVectors() {
  return [
    [
      "ten per day retains duplicate bodies",
      Array.from({ length: 12 }, (_, i) => ({
        day: DAY,
        rev: i + 1,
        bytes: 4,
        archivedAt: NOW - i,
      })),
      [DAY],
    ],
    [
      "five hundred per account",
      Array.from({ length: 502 }, (_, i) => ({
        day: `day${i}`,
        rev: i + 1,
        bytes: 1,
        archivedAt: NOW - i,
      })),
      ["day0"],
    ],
    [
      "8 MiB inclusive prefix",
      Array.from({ length: 65 }, (_, i) => ({
        day: `day${i}`,
        rev: i + 1,
        bytes: 131072,
        archivedAt: NOW - i,
      })),
      ["day0"],
    ],
    [
      "ninety day inclusive edge",
      [
        { day: DAY, rev: 1, bytes: 1, archivedAt: NOW - 90 * 86400000 },
        { day: DAY, rev: 2, bytes: 1, archivedAt: NOW - 90 * 86400000 - 1 },
      ],
      [DAY],
    ],
    [
      "same instant newest revision first",
      [
        { day: DAY, rev: 1, bytes: 1, archivedAt: NOW },
        { day: DAY, rev: 2, bytes: 1, archivedAt: NOW },
      ],
      [DAY],
    ],
    [
      "daily pruning only touches archived day",
      Array.from({ length: 12 }, (_, i) => ({
        day: "untouched",
        rev: i + 1,
        bytes: 1,
        archivedAt: NOW,
      })),
      [DAY],
    ],
    [
      "an emptied day keeps none and every other day keeps all it had",
      [
        { day: DAY, rev: 14, bytes: 4, archivedAt: NOW },
        ...Array.from({ length: 11 }, (_, i) => ({
          day: "untouched",
          rev: 13 - i,
          bytes: 4,
          archivedAt: NOW - 1 - i,
        })),
        { day: "untouched", rev: 2, bytes: 4, archivedAt: NOW - 91 * 86400000 },
        { day: DAY, rev: 1, bytes: 4, archivedAt: NOW - 92 * 86400000 },
      ],
      [],
      [DAY],
    ],
  ].map(([name, revisions, days, emptied = []]) => {
    const input = { revisions, days, emptied, serverNow: NOW };
    return vector(name, input, {
      kept: pruneExpanded(input).map((r) => r.rev),
    });
  });
}
export function clockVectors() {
  return [
    [
      "future payload observed independently",
      {
        pair: { ms: 0, counter: 0 },
        observed: content(NOW + 10000000, 3),
        now: NOW,
        actor: "ios:writer",
      },
    ],
    [
      "counter carry",
      { pair: { ms: NOW, counter: 4294967295 }, now: NOW, actor: "ios:writer" },
    ],
    [
      "physical advances",
      { pair: { ms: 1, counter: 9 }, now: NOW, actor: "ios:writer" },
    ],
  ].map(([name, input]) =>
    vector(name, input, { stamp: nextDocumentStamp(input) }),
  );
}
export function clientVectors() {
  const fresh = (bound = false) =>
    new Device({
      active: ORIGIN.replica,
      replicas: [
        Replica.fresh({
          replica: ORIGIN.replica,
          state: bound ? "bound" : "anon",
          ...(bound ? { account: "A" } : {}),
        }).toJSON(),
      ],
    }).toJSON();
  const firstArgs = claimArgs({ body: "First words." }),
    latestArgs = claimArgs({
      body: "Latest words.",
      mood: 0,
      claimId: "claim_00000002",
    });
  const first = {
    op: "commit",
    scope: "self/journal",
    deviceNow: NOW,
    changes: [
      {
        op: "write",
        t: "journalState",
        id: "journalState",
        f: {
          placeholder: "retired",
          privacyLine: "retired",
          firstPage: "retired",
          scales: "pending",
        },
      },
    ],
    opts: {
      cmd: { name: "journal.claimPage", args: firstArgs },
      predict: [
        {
          op: "put",
          t: "page",
          id: DAY,
          f: { mood: null, energy: null, source: "typed" },
          x: { body: firstArgs.body },
        },
      ],
    },
  };
  const next = {
    ...first,
    deviceNow: NOW + 1,
    changes: [
      {
        op: "write",
        t: "journalState",
        id: "journalState",
        f: {
          placeholder: "retired",
          privacyLine: "retired",
          firstPage: "retired",
          scales: "retired",
        },
      },
    ],
    opts: {
      ...first.opts,
      supersede: ["g1"],
      cmd: { name: "journal.claimPage", args: latestArgs },
      predict: [
        {
          op: "put",
          t: "page",
          id: DAY,
          f: { mood: 0, energy: null, source: "typed" },
          x: { body: latestArgs.body },
        },
      ],
    },
  };
  return [
    ...["", " \t\n\u00a0\u1680\u2000\u2028\ufeff"].map((body) => [
      `legacy unwritten anonymous page ${JSON.stringify(body)} has no visible written page`, false, true,
      [{ ...first, opts: { cmd: { name: "journal.claimPage", args: claimArgs({ body, mood: 0, energy: 10 }) },
        predict: [{ op: "put", t: "page", id: DAY, f: { mood: 0, energy: 10, source: "typed" }, x: { body } }] } },
      { op: "signIn", account: "A", holdsRecords: { journal: true } },
      { op: "view", scope: "self/journal", withHeld: true }],
    ]),
    [
      "latest snapshot state preserved, binds empty account",
      false,
      false,
      [
        first,
        next,
        { op: "view", scope: "self/journal", withHeld: true },
        { op: "signIn", account: "A", holdsRecords: { journal: false } },
        { op: "push", deviceNow: NOW + 2 },
      ],
    ],
    [
      "latest snapshot claims occupied account",
      false,
      true,
      [
        first,
        next,
        {
          op: "signIn",
          account: "A",
          holdsRecords: { journal: true },
          decisions: { journal: "add" },
        },
        { op: "push", deviceNow: NOW + 2 },
      ],
    ],
    [
      "bound ready cannot supersede; throw leaves prior snapshot",
      true,
      false,
      [first, next],
    ],
    [
      "missing gesture supersede atomic throw",
      false,
      false,
      [first, { ...next, opts: { ...next.opts, supersede: ["absent"] } }],
    ],
    [
      "duplicate gesture supersede atomic throw",
      false,
      false,
      [first, { ...next, opts: { ...next.opts, supersede: ["g1", "g1"] } }],
    ],
    [
      "numbered bound entry cannot supersede",
      false,
      false,
      [
        first,
        { op: "signIn", account: "A", holdsRecords: { journal: false } },
        { op: "push", deviceNow: NOW + 2 },
        next,
      ],
    ],
    [
      "malformed replacement leaves old snapshot",
      false,
      false,
      [
        first,
        {
          ...next,
          changes: [
            {
              op: "write",
              t: "journalState",
              id: "journalState",
              f: { unknown: "retired" },
            },
          ],
        },
      ],
    ],
    [
      "bound save atomically persists separate device content clock",
      true,
      false,
      [
        {
          op: "commit",
          scope: "self/journal",
          deviceNow: NOW,
          changes: [],
          opts: {
            cmd: {
              name: "journal.savePage",
              args: args({ stamp: content(NOW + 10000000, 4, "ios:writer") }),
            },
            predict: [
              { op: "write", t: "page", id: DAY, x: { body: "New words." } },
            ],
            local: { contentClock: { ms: NOW + 10000000, counter: 4 } },
          },
        },
      ],
    ],
    [
      "failed bound local commit keeps separate clock unchanged",
      true,
      false,
      [
        {
          op: "commit",
          scope: "self/journal",
          deviceNow: NOW,
          changes: [
            { op: "write", t: "page", id: DAY, x: { body: "forbidden" } },
          ],
          opts: { local: { contentClock: { ms: NOW + 10000000, counter: 4 } } },
        },
      ],
    ],
  ].map(([name, bound, occupied, steps]) => {
    const input = {
      device: fresh(bound),
      steps,
      server: occupied ? state([page()]) : state(),
      serverNow: NOW + 3,
    };
    return clientUnder(journalRegistry, name, input);
  });
}
export function clientUnder(registry, name, input) {
  const expect = runSteps(input, registry);
  const last = expect.returns.at(-1);
  if (last?.intents) {
    const served = push({
      state: new ServerState(input.server),
      registry,
      product: journalProduct,
      account: "A",
      request: last,
      serverNow: input.serverNow,
    });
    expect.server = served.state.toJSON();
    expect.response = served.response;
  }
  return vector(name, input, expect);
}
export function files() {
  return {
    "journal/admit.json": admissionVectors(),
    "journal/revisions.json": revisionVectors(),
    "journal/content-clock.json": clockVectors(),
    "journal/client.json": clientVectors(),
  };
}

// The cases that tell version 17's whole words from version 16's any run of letters, each an account's page and the
// device's claim of the same day, and the order of a save's refusals.
function railsAdmissions() {
  const over = (text) => state([page({ x: { body: { text, rev: 1, merged: false } } })]);
  const joins = (name, account, here) => [name, claim({ body: here }), over(account)];
  // 131,068 bytes that hold "words" only inside "swords": joined after it, they pass the cap.
  const filled = `swords ${"x".repeat(131061)}`;
  return [
    joins("an account's word inside a longer word of the claim is not part of it", "no", "I know"),
    joins("an account's word that ends a longer word of the claim is not part of it", "well", "Farewell"),
    joins("an account's word that stands at the claim's end is part of it", "no", "oh no"),
    joins("an account's word that stands before a line break is part of it", "no", "oh no\nwell"),
    joins("an account's word is part of a claim where only a later occurrence stands alone", "no", "I know, no doubt"),
    joins("a later occurrence that overlaps the first is tried too", "no no", "piano no no"),
    joins("an account's words cut mid-word are not part of the whole ones", "Had a good mor", "Had a good morning"),
    joins("a comma after the account's words is no boundary", "a walk", "a walk, and lunch"),
    joins("a quote before the account's word is no boundary", "no", "\"no way\""),
    joins("every whitespace of the trim is a boundary", "no", "oh\u3000no\ufeffwell"),
    joins("the next line character is no whitespace, so no boundary", "no", "oh no\u0085well"),
    joins("an account's page is trimmed before it is looked for", "  no\n", "oh no"),
    joins("a join that whole words ask for is refused past the cap, where any run of letters lets the claim stand", "words", filled),
    ["an over-long body with an invalid stamp is too large", save({ body: "x".repeat(131073), stamp: content(NOW, 0, "bad\u0001actor") })],
    ["an impossible day comes before an over-long body", save({ day: "2026-02-30", body: "x".repeat(131073) })],
  ].map(([name, intent, before]) => admission(name, intent, before));
}

// A cleared day's older versions beside a claim of the day, and where the server the pages came from had left them.
function railsErasures() {
  const cleared = admission("cleared", save({ body: "" }), rewritten("Account words.")).expect.state;
  const landed = admission("landed", claim(), rewritten("Account words.")).expect.state;
  const clearedSince = admission("cleared since", save({ body: "", stamp: content(NOW, 1) }), landed).expect.state;
  const anotherDay = page({ id: "2026-10-02", x: { body: { text: "Another day's later words.", rev: 5, merged: false } }, seq: 5 });
  return [
    admission("a claim that comes after its day was cleared is the whole page, and no older version returns", claim(), cleared),
    admission("a claim answered before its day was cleared, and asked again after it, writes nothing", claim(), clearedSince),
    admission("words taken out of a day that still holds a claim's stay among its older versions", save({ stamp: content(NOW, 1) }), landed),
    admission("a day cleared before the rule keeps its older versions while another day is written", save({ day: "2026-10-02" }), rewritten("", anotherDay)),
    admission("a day cleared before the rule keeps its older versions once it is written again", save(), rewritten("")),
  ];
}

// What a clearing may say of the page it was written over, and what the service then leaves of the page and its older
// versions. "Account words." is written by another device over "Second words.".
function railsClearings() {
  const standing = content(NOW - 200);
  const before = content(NOW - 1998);
  const own = content(NOW - 50, 0, "ios:writer");
  const clearing = (edit) => save({ body: "", ...edit });
  const words = rewritten("Account words.");
  const saved = admission("saved", save({ body: "Own words.", stamp: own }), words).expect.state;
  const adopted = state([page({ f: regs({ mood: 6, energy: 3, source: "typed", documentStamp: content(0, 0, "") }, `${NOW - 200}:0:srv`) })]);
  const malformed = content(NOW, 0, "bad\u0001actor");
  return [
    ["a clearing over a page another device has written on since writes nothing, and every older version stays", clearing({ body: " \n", over: before }), words],
    ["a clearing of a day its device held no page of writes nothing where the day has one", clearing({ over: null }), words],
    ["a clearing over its device's own save, which lost to a later page, writes nothing", clearing({ over: content(NOW - 300, 0, "ios:writer") }), words],
    ["a clearing over its device's own save, which was refused, writes nothing over the page that save was written on", clearing({ over: content(NOW - 150, 0, "ios:writer") }), words],
    ["a clearing over its device's own save that stands erases what that save had replaced", clearing({ over: own, stamp: content(NOW, 0, "ios:writer") }), saved],
    ["a clearing over an adopted page names the unset stamp", clearing({ over: content(0, 0, "") }), adopted],
    ["a clearing that names a page the day no longer has leaves the marker", clearing({ over: before })],
    ["a clearing over another page than the blank one that stands moves the marker, and erases the older versions still there", clearing({ over: before }), rewritten("")],
    ["written words replace the page that stands, whichever they name", save({ over: null }), words],
    ["a page name that is no content stamp is invalid", save({ over: malformed }), words],
    ["a save that would lose is still refused for a page name that is no content stamp", save({ stamp: before, over: malformed }), words],
    ["a save that says nothing of its page is invalid", save(), words],
    ["an over-long body that names no content stamp is too large", save({ body: "x".repeat(131073), over: malformed }), words],
  ].map(([name, intent, on]) => admission(name, intent, on ?? state()));
}

// A page cleared from version 17 on keeps what its clearing had seen, and stands against no save written after that. "Account
// words." is the page the clearing was made on. "Words" waited unsent on one device when another cleared the day, and "Later
// words" on a third.
function railsReturns() {
  const [waiting, later, cleared, again] = [150, 120, 50, 10].map((ago) => content(NOW - ago, 0, "ios:writer"));
  const standing = content(NOW - 200);
  const steps = [];
  const then = (name, intent, on) => {
    const step = admittedUnder(journalRailsRegistry, name, { state: on, origin: ORIGIN, intent, serverNow: NOW });
    steps.push(step);
    return step.expect.state;
  };
  const clearing = save({ body: "", stamp: cleared, over: standing });
  const words = save({ body: "Words", stamp: waiting, over: standing });
  const laterWords = save({ body: "Later words", stamp: later, over: standing });
  const markerMoved = save({ body: "", stamp: again, over: cleared });
  const claimed = claim({ body: "Evening" });

  const blank = then("a clearing keeps the content stamp of the page it was made on", clearing, rewritten("Account words."));
  const back = then("a save its clearing had not seen brings the page back whole, under the save's own stamp", words, blank);
  then("the same save sent again writes nothing", words, back);
  then("the clearing sent again after the page came back writes nothing", clearing, back);
  then("a clearing that arrives after the save it had not seen writes nothing, and the same page stands", clearing,
    then("a save its clearing had not seen lands first", words, rewritten("Account words.")));
  const blankAgain = then("a second clearing, made on the page that came back, erases it", save({ body: "", stamp: again, over: waiting }), back);
  then("a save the second clearing had seen writes nothing", words, blankAgain);
  then("a save sent again that the first clearing was made on writes nothing", save({ body: "Account words.", stamp: standing, over: null }), blank);
  then("a save older than the page a clearing was made on writes nothing", save({ body: "Words", stamp: content(NOW - 300), over: null }), blank);

  then("of two saves a clearing had not seen the later stands, and the earlier is an older version", laterWords, back);
  then("of two saves a clearing had not seen the earlier writes nothing after the later", words,
    then("the later of two saves a clearing had not seen brings its page back", laterWords, blank));

  then("a clearing that had seen no page keeps the unset stamp", save({ body: "", stamp: cleared, over: null }), state());
  then("a clearing that had seen no page stands against no save", save({ body: "Words", stamp: waiting, over: null }), steps.at(-1).expect.state);
  const moved = then("a clearing over a blank page moves the marker, and takes nothing more", markerMoved, blank);
  then("a save neither clearing had seen brings the page back", words, moved);
  then("a clearing older than the blank page writes nothing", save({ body: "", stamp: later, over: standing }), blank);
  then("a blank claim over a blank page takes nothing more", claim({ body: " \n" }), blank);
  then("words written after a clearing stand against a save written before them", words,
    then("a claim over a cleared page stands alone, and the page keeps nothing of the clearing", claimed, blank));

  const { state: older } = admission("cleared up to version 16", save({ body: "", stamp: cleared }), rewritten("Account words.")).expect;
  then("a page cleared up to version 16 names nothing, and stands against every save written before it", words, older);
  const olderMoved = then("a clearing over a page cleared up to version 16 keeps that page's stamp", markerMoved, older);
  then("a save written before a page cleared up to version 16 writes nothing after a second clearing either", words, olderMoved);
  then("a save written between the two brings the page back", save({ body: "Words", stamp: content(NOW - 30), over: null }), olderMoved);
  return steps;
}

// A save as version 17 sends it. A shared case's names the page that stands, or none where the day has none.
function namingItsPage({ name, input }) {
  const { state: before, intent } = input;
  if (intent.cmd?.name !== "journal.savePage") return { name, input };
  const { args } = intent.cmd;
  const over = new ServerState(before).row(KEY, "page", args.day)?.f.documentStamp[0] ?? null;
  return { name, input: { ...input, intent: { ...intent, cmd: { ...intent.cmd, args: { over, ...args } } } } };
}

// The same for the saves a device commits here, each on a day it holds no page of.
function committingOverNone({ name, input }) {
  const steps = input.steps.map((step) => {
    const cmd = step.opts?.cmd;
    if (cmd?.name !== "journal.savePage") return step;
    return { ...step, opts: { ...step.opts, cmd: { ...cmd, args: { ...cmd.args, over: null } } } };
  });
  return { name, input: { ...input, steps } };
}

// What version 16 holds or sends in place of a version 17 value, wherever a sample has one: its saves name no page, and its
// pages keep nothing of a clearing.
export function asSixteen(value) {
  if (Array.isArray(value)) return value.map(asSixteen);
  if (value === null || typeof value !== "object") return value;
  const { clearedOver, ...held } = value;
  if (held.name === "journal.savePage") delete (held.args = { ...held.args }).over;
  return Object.fromEntries(Object.entries(held).map(([key, part]) => [key, asSixteen(part)]));
}

// Both versions' digests cover what only one of them holds.
export function withoutDigests(value) {
  if (Array.isArray(value)) return value.map(withoutDigests);
  if (value === null || typeof value !== "object") return value;
  return Object.fromEntries(Object.entries(value).filter(([key]) => key !== "digest").map(([key, part]) => [key, withoutDigests(part)]));
}

// Journal's rails corpus (journal/sync/corpus): every shared case's input answered again under the rails registry, its saves
// naming their page, then its own.
export function railsFiles() {
  const under = (judge, vectors) => vectors.map(({ name, input }) => judge(journalRailsRegistry, name, input));
  const admissions = [...[...admissionVectors(), ...railsAdmissions(), ...railsErasures()].map(namingItsPage), ...railsClearings(), ...railsReturns()];
  return {
    "admit.json": under(admittedUnder, admissions),
    "revisions.json": revisionVectors(),
    "content-clock.json": clockVectors(),
    "client.json": under(clientUnder, clientVectors().map(committingOverNone)),
  };
}
