# Roadmap Coach's ability vectors

An ability is a pure function of the roadmaps a device holds and an input, which answers what it read, the writes to
make, or a refusal ([Roadmap Coach](../../../../docs/foundation/roadmap-coach.md) §3). A file here is one ability of
`../catalog.json`, named `<ability>.json`, the setting a turn opens with, `setting.json`
([The setting](#the-setting)), or what a read saw, `seen.json` ([What a read saw](#what-a-read-saw)), and holds an array of
cases, each giving the function both and what it must answer:

```json
{"case": "…", "about": "t_…", "given": {"trees": […], "folders": […], "held": […], "subtasks": […], "ids": […], "stamps": […], "seen": […], "words": […], "proposed": […], "draft": {…}}, "call": {"name": "…", "input": {…}}, "expect": {…}}
```

- `case` says what the case shows.
- `about` is what the conversation is about (D-7): the id of a roadmap the case gives, or null for all of the person's
  roadmaps. A direct write names that roadmap (§6, rule 3).
- `given.trees` is every roadmap the device holds, and so the whole list of the person's: a `treeId` none of them has
  is `unknown-roadmap`. Each is the standing roadmap of D-2 as plain data: a normalized tree as the domain's pure reads
  take it ([../domain/README.md](../domain/README.md), Pure reads), every field spelled.
  - It keeps what only the copy knows: a removed step whose record the device holds, as `present: false`, links to
    steps that are gone, and links from a step to itself.
  - `read: "unread"` is a roadmap the device has not finished bringing (§10), and `own` says whether the person owns it
    (§6, rule 2).
  - For a roadmap the person only reads, `marks` are the owner's, as the room shows them. On a step that owns a subtree
    the device does not hold, a mark says what the server told the room of that subtree: `complete`, or `none` where it
    is not; the step is `unknown` where it carries none.
  - `folder`, which a tree may leave out, is the folder a root is in, one of `given.folders`.
- `given.folders`, which a case may leave out, are the person's folders, as the domain's pure reads take them, every field
  spelled: `{id, present, born, name, guide}`.
- `given.held`, which a case may leave out, lists the steps under a delete the person can still undo, as
  `{tree, step}`. Each is `present: false` in its tree (§6, rule 1).
- `given.subtasks`, which a case may leave out, lists the subtasks of the person's own roadmaps, as `{tree, step, label,
  done}`, each step's in its checklist's order: the person's workspace, which the standing roadmap carries beside the
  trees, since the domain's pure reads take none of it. Every subtask the roadmap holds is listed, a removed step's
  included, as the roadmap's count of subtasks is held to its cap (§6, rule 4).
- `given.ids`, which a case may leave out, are the ids the tool host's random source gives, in the order it draws them:
  for `create_node`, the new step's; for a proposal, the proposal's own and then one for each ref, in the order the
  changes give them (§7).
- `given.stamps`, which a case may leave out, are the stamps of the registers the copy holds, one record each as the
  standing roadmap carries them: `{scope, t, id, life, f}`, the record's scope, type and id (`[from, to]` for a link),
  the stamp of its life, null for a type with none, and of each field it holds, by name. A proposal's case gives those
  of every record its base names that the roadmap holds.
- `given.seen`, which a case may leave out, are the stamps of the registers the turn's reads returned, in
  the same form, as the tool host noted them (§5): what the turn saw. A case that leaves them out saw nothing.
- `given.words`, which a case may leave out, are the steps' words the turn has read, a step each, as `{tree, step,
  description?, links?}`: each field where a read answered it in full. A write replaces no other (§6, rule 9).
- `given.proposed`, which a case may leave out, are the roadmaps the turn has proposed about already, which the tool host
  keeps (§8): a proposal about one of them is refused `one-proposal`, naming the roadmap, before anything else is read.
- `given.draft`, in `draft_step`'s cases alone and there always, is the draft of the New step form the turn was asked from
  (§6.2), whose roadmap is `about`: `{step, label, description, color, requires, opens, links}`, the id its new step
  takes, the name as typed, the description, the hue it wears, the steps it requires and opens in the order chosen, and
  the links it shares as `{url, label}`; or null, for a form that has closed.
- `call` names the file's ability and gives its input. The input stands inside the ability's `input` schema, but in a
  case that expects `invalid-input`. A text of an input may hold U+0000, escaped in the file, where a case shows a direct
  write refusing text the domain cannot store. A lone surrogate is refused the same way, but no case here holds one: a
  case must be one every implementation can run, and Swift's decoder refuses a lone surrogate before any ability sees
  it, so the web's `web/test/products/roadmap/domain/abilities/writes.test.js` holds that case.
- `expect` is one of:
  - `{"result": …}` for a read: its answer, inside the ability's `result` schema, whose canonical text is at most its
    `result.maxBytes`;
  - `{"writes": [{"action", "input"}, …], "result": …}` for a direct write: the room's own actions the tool host
    carries out, in order, and the answer. Each action is one §6 gives the ability, named and shaped as the domain
    corpus's cases in `../domain/*-actions.json` name and shape it, whose vectors pin what it writes. An ability has no
    door of its own (INV-2), so a write is never anything else;
  - `{"result": …, "proposal": {"changes": […], "base": […]}, "folded": …}` for `propose_roadmap_change`: its answer,
    whose `proposalId` is the first of `given.ids`; what the minted record holds, its changes, each ref under its id,
    and its base, `[{t, id, register, stamp}]` (§7); and `folded`, `{kinds: [{id, label, hue, description}], steps:
    [{id, label, color, description, links, prerequisites, state}]}`, the present kinds and steps in the room's order
    once the record's changes have folded over the given roadmap again, which the record alone does not show;
  - `{"draft": …, "result": {"filled": […]}}` for `draft_step`: the draft as the call leaves it, in `given.draft`'s shape,
    and the fields whose value it changed, in the form's order;
  - `{"refused": {"code", "id"?, "at"?}}`: a code of §6.1, the id §6.1 says the refusal names, and, for a proposal,
    `at` as §7 says.

## Canonical text

A page of a read is measured, in bytes, on its canonical text, the same on every device: JCS (RFC 8785), as
`../../sync/reference/core/jcs.js` writes it.

- Members are in key order by UTF-16 code units, with no white space between tokens.
- Numbers are integers, written as decimal digits.
- A string escapes `"` and `\`, writes `\b`, `\f`, `\n`, `\r` and `\t` as those, and every other control character as
  `\u00xx` in lower-case hexadecimal; it writes `/` and every other character as itself, in UTF-8.
- No string holds a lone surrogate: stored text is well formed, and a page cuts text only between Unicode scalars.

How a read fills its pages, splits an object too long for one, and writes `nextCursor` is the spec's §5.2. A later page
is a case of its own, whose `cursor` is the `nextCursor` of the case before.

## What a read saw

`seen.json` holds what the tool host notes of each read, for a proposal's base (§5, §7) and for what a write may replace (§6,
rule 9): a case gives the roadmaps, their stamps and the words the turn had read as an ability's case does, and a read ability
as its `call`. `expect` is `{"seen": […], "words": […]}`:

- `seen` is the copy's stamps the read noted, in the order the case gives them: of each step the read answered, in a line of
  `steps` or as a completion, its record, its mark and each link into it; and of a roadmap whose header it answered, each kind;
- `words` is what the turn has read of the steps' words once it has, in `given.words`' shape, the steps in the order it first
  read of each: a `description` and `links` as answered, and a `summary` that is not cut as the whole description.

A read of no one roadmap, or one refused, notes nothing.

## The setting

`setting.json` holds the setting (D-8, §5): the one line of facts a turn opens with, which only the app can know. A case
gives the roadmaps as an ability's case does, and the conversation in place of a call:

```json
{"case": "…", "about": "t_…", "step": "…", "given": {"trees": […], "held": […]}, "expect": {"setting": {…}}}
```

`about` is what the conversation is about, as above, and `step` the step it started from, or null. `setting` is `{roadmap:
{id, title, yours}, step?: {id, label}}`: `title` null where the device holds none, `yours` whether the person owns the
roadmap, and `step` only while the roadmap shows it, so not one under a delete the person can still undo. About all of the
person's roadmaps it is null.

## The rules a case leans on

A rule the server keeps too is pinned where the server already holds it, and a case here leans on it rather than state it
again: a cap in `../limits.json`; how a step's state follows its prerequisites, what it follows and what it unlocks in
`../domain/graph.json`; which kind owns a hue in `../domain/legend.json`; `find_nodes`' order in `../domain/search.json`,
whose server folds ASCII letters alone where `find_nodes` folds every letter (§5.1);
and what `get_diagnostics` reports in `../domain/diagnostics.json` and `../domain/pointers.json`. The server's read domain
claims those files.

`../check.py` holds every file to this format in the Coach contracts workflow. It checks what can be checked without
running an ability:

- the file names an ability of the catalog, and each case calls it with an input inside its schema, or expects
  `invalid-input`;
- the given trees are spelled whole, `about`, each held step and each subtask's step name what the case gives, and the
  ids minted are as many as the call mints;
- each case expects the form its ability's kind takes, and its answer stands inside the ability's `result` schema;
- a read's page stays inside its `maxBytes`, its `nextCursor` is of §5.2's form and names a position inside the
  read's sequence, an object in parts starts its page, a part before the last takes its page alone, and a later part carries only `id`, `treeId` or `folderId`, `part`, `parts` and long fields;
  a step's label, description, summary, web links and subtasks, whole or as a part's piece, are the given step's;
- `get_tree`'s header stands on its first page alone, with the given roadmap's title and counts that come to its steps, in
  all and of each kind; its guides end with the roadmap's own, at most eight, after the guide of a folder of the person's where one stands first, and on a roadmap the person only reads are its
  own alone, not theirs; and its first page holds every step or none. `get_progress`' completions are newest first, and a row
  of `list_trees` names the first ten titles of its available steps;
- a step `find_nodes` answers of a text holds it, in either case of every letter, and a call of a text alone leaves out no
  step that holds it;
- a write is an action §6 gives the ability, its input of the shape the domain's cases give that action, and
  `create_node`'s answer the id minted;
- a draft's fill keeps the form's step, writes each field the call names as the domain stores it (a list without an id
  named twice, a link's title left out empty) and no other, and answers as `filled` exactly the fields whose value
  changed, in the form's order; a draft that is null is refused `no-draft`, and only it. How the form's link sheet
  writes an address (`typedAddress`) is the executors' to claim;
- a proposal's record is the call's changes with each ref under the id minted for it, in order; its `removes` name the
  steps its changes remove, each as the given roadmap holds it until a change names it; its base holds each register's
  stamp as `given.stamps` holds it, null for a record the roadmap does not hold, and the being there of every step a
  change names, and the turn saw none of them at another stamp; and `folded` holds the given roadmap's present steps,
  less those the changes remove and with those they add, with no two kinds of one hue;
- a refusal's code is one of §6.1, and holds to what the case gives: `unknown-roadmap` for a roadmap not given,
  `roadmap-unavailable` for one unread, `not-owner` for one the person does not own, `out-of-scope` for a write outside
  `about`, `roadmap-not-ready` naming a held step, `roadmap-changed` for a proposal where `seen` and `stamps` differ,
  `takes-every-start` on a `remove_step` of the step it names, `not-read` for a write or a change that replaces words of the step it
  names that stand, are not empty and are not in `words`, and only it, and `over-limit` for a call that passes a cap: a value, measured as
  the domain stores it, or a direct write's count of the roadmap's steps, links or subtasks. An input that passes a cap
  must be refused as `over-limit`, or by a rule §6 checks before the caps, and a direct write that sends a text the
  domain cannot store as `invalid-input`. A direct write's `over-limit` names the step whose value passes, none for a
  new step's text, and the roadmap where its count of steps, links or subtasks is full. A roadmap whose count is full is
  too large to hold as a case: `../check_test.py` builds one to hold the check to that rule, and the web's
  `web/test/products/roadmap/domain/abilities/writes.test.js` holds its executor. `at` is on a proposal's refusal of a
  change alone, and where §7 fixes it, as for the count of changes, the Shape rule's `changes[k]` and the first value
  past a cap, it is that;
- a setting names the conversation's roadmap and the step it started from as the case gives them.

It does not run an ability, so it does not check what only running one shows: the order of a read, a step's state,
prerequisites and unlock count, a cursor's digest or where a page is cut, what a fold leaves, which code a refusal is, or
which guides lie above a roadmap. Those are the executors' to claim. `../check_test.py` holds a broken case for each refusal `check.py` makes. The web's runner,
`web/test/products/roadmap/domain/abilities/corpus.test.js`, and the iPhone's,
`apps/ios/Domain/Tests/RoadmapDomainTests/Coach/AbilitiesCorpusTests.swift`, each claim every file, `setting.json` and
`seen.json` among them; `draft_step.json` through the domain's `DraftStep` and `draftStep`, each case's draft
beside its roadmaps. Each draws new ids from the case's `ids`, folds a minted proposal's record again over the case's
roadmaps for `folded`, and compares each answer whole by canonical text.
