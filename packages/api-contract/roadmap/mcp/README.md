# Roadmap's MCP transcript

`transcript.jsonl` is roadmap's MCP contract as data ([roadmap-service.md](../../../../docs/foundation/roadmap-service.md)
§7.4): one session of calls through the server, and the exact bytes the server answers each. The role that replays it
is the server. The C++ backend replays it in `backend/test/products/roadmap/adapters/mcp/WireCorpusTest.cpp`, and the
Rust roadmap service replays it through its own endpoint in `services/roadmap/tests/api/public/mcp_transcript/`.
`service-answers.jsonl` holds the steps the Rust service answers differently on purpose.

## Lines

The file is JSON Lines: one JSON object per line, in order.

- **Line 1, the fixture:** `{"fixture": {...}}`, the world the session starts from (below).
- **Every other line, a step:** `{"step", "caller", "method", "params", "answer"}`, in that order.
  - `step`: the step's position, counted from 0.
  - `caller`: `{"account", "scope"}`. `account` is the id of a fixture account. `scope` is the grant its credential
    carries, as the OAuth scope string: space-separated `<product>:<level>` tokens, the levels `read`, `write` and
    `delete`, none implying another.
  - `method`: `tools/call`, or `tools/list` where a step pins the catalogue a grant lists.
  - `params`: the JSON-RPC params. For a call, `{"name", "arguments"}`, `name` being the public tool name
    `roadmap_<tool>`. For a listing, `{}`.
  - `answer`: the JSON-RPC `result` the server sends, as one JSON string. A replay compares its bytes.

Parsed, an answer to a call is `{"content", "isError", "structuredContent"?}`. `content[0].text` is the tool's JSON
answer when it succeeds and the refusal's sentence when it fails. `structuredContent` is there only for a tool that
declares an `outputSchema`. An answer to a listing is `{"tools": [...]}`.

The answers are written as the server writes JSON: compact, each object's keys in byte order, every character past
ASCII escaped as `\uXXXX` in lowercase hexadecimal (a surrogate pair past U+FFFF), `/` left as it is. No answer
carries a fractional number, because two toolchains may format one differently. A step's `params` may carry one,
such as the `limit` of `0.1` that a refusal quotes back as text.

## The fixture

- `accounts`: each account's `id`, which a step's `caller` names, and its `name`.
- `roadmaps`: the roadmaps that stand before the first step, each created as `create_tree` creates one, with the
  default kinds, by its `owner` (an account id), under its `id` and `title`, at `createdAt`. Each default kind was
  then removed by `remove_kind`, one write each: `removedKinds` names them, and their records stay, removed. `seq` is
  the roadmap's sequence number those writes leave, from which every later receipt counts. A roadmap holds nothing
  else: no steps, no guide.
- `clock`: the server's clock, in milliseconds. It stands still while a step runs and moves between steps: step `n`
  runs at `nowMs + n * stepMs`, however often the server reads its clock. `roadmap_list_trees` answers those instants
  as `createdAt` and `updatedAt`.
- `nextRoadmapId`: the id the next roadmap is minted with. Each later one counts up by one in hexadecimal, as 16
  digits after `t_`. A `create_tree` call draws the next id once its arguments pass, and a `create_subtree` call once
  its step is found, whether or not a roadmap is made with it: a `create_subtree` refused, or answered
  `created: false`, spends one. A call sent with a `requestId` draws none: its roadmap's id is `t_` and the first 16
  hexadecimal digits of the SHA-256 of `<account>\n<requestId>`.
- `appOrigin`: the origin of the app every link an answer carries is built on.

## Replaying

A replay sets up the fixture's world and plays every step in order, as its caller, through the endpoint a client
reaches: roadmap's tools alone, under their public names, behind the gate that refuses a level the grant does not
carry and a key a tool's schema does not declare. The steps are one session, so each step meets the state the steps
before it left. Two replays must answer alike, and every answer must be the transcript's, byte for byte.

The session runs in this order:
1. the catalogue for each grant: every level, read and write, read, and another product's levels alone;
2. an authoring session that builds a roadmap with a kind, imported steps and a subtree, reads it back, and ends in
   five refusals;
3. the refusals that need no more than that session, one step for each rule a refusal states;
4. the writes some refusals need first, each beside them: a label and a kind label of wide characters, nulls sent as
   no argument, a deleted step, the legend filled to its six kinds, a second roadmap's titles, and someone else's
   roadmap;
5. two reads that pin the state the refusals leave, so a refusal that wrote would show;
6. what the steps before leave unsent, most of it on a roadmap built for it: each tool, argument and listed value in a
   call that succeeds; a `requestId` sent, sent again with the same arguments and with others, and sent again once its
   roadmap is deleted; pages by their cursor, and a cursor whose step is gone; more edges than one reply lists; and
   what a refusal and a dry run leave under a `requestId`;
7. two reads that pin the state the session leaves.

The Rust replay holds the session to the service's catalogue, the line of step 0 in `service-answers.jsonl`: it fails
when a tool listed there, an argument its schema declares, or a value its schema lists (a boolean's two among them) is
sent by no step that succeeds. Folders alone are let through, each path by its name, since the C++ server has none.

Three answers stay out of the session, and the service's own tests pin them:
- `pageBytes`, on a page past 4 MiB: its line would be ten times the whole file;
- the refusal of a `roadmap_get_nodes` answer past 262144 bytes: 40 KB of arguments for one sentence;
- what a reader is answered on someone else's shared roadmap: no tool shares one, and the fixture holds none.

## Regenerating

```sh
WM_REGEN_WIRE_CORPUS=1 ./build/windmill_mcp_tests
```

The run replays the file through the C++ server and writes the replay over it, then fails on purpose: a regeneration
is never a green run. It writes the fixture, each step's number and each answer, and keeps every byte the author wrote
of each step's `caller`, `method` and `params`. To add a step, write a line holding those three where the session's
state gives it its input, and regenerate. Then read the difference and run again without the variable.

A change to an answer is a reviewed change to this file. The review reads the difference, and the landing that
changes an answer says why. While the C++ server serves the contract, the transcript holds its answers and does not
change for the Rust service: that service's own answers are data beside it.

## The service's answers

`service-answers.jsonl` holds one line for each step the Rust service answers differently on purpose, in the steps'
order: `{"step", "changes", "answer"}`.

- `step`: the transcript step's number.
- `changes`: the ids of the intended changes (below) that make the difference, each one of them.
- `answer`: the `result` the service sends, as the transcript writes its own.

A step without a line answers the transcript's bytes. The Rust replay plays the whole session twice over its real
edits and reads, and fails when:
- a step without a line answers anything but the transcript's bytes;
- a step with a line answers the transcript's bytes after all, so the line is stale;
- a step with a line answers neither;
- a line names no change, or one the list below does not hold, or a step the transcript does not.

```sh
cd services/roadmap && WM_REGEN_SERVICE_ANSWERS=1 cargo test -p server --test api mcp_transcript
```

The run writes the service's answers over the lines and fails on purpose, as the transcript's regeneration does. It
keeps each line's `changes`, drops a stale line, and prints two lists.

- **The lines that moved**, each with the place where its old answer and the service's part. Read every one against its
  `changes`: the run cannot tell which change makes a difference, so an unintended one is by now written under the
  old ids. Where the ids explain the whole difference, the line stands. Where they do not, it is a defect to fix, or a
  change to decide and name.
- **The steps that depart with no change named.** It writes no line for these. Each is a defect to fix, or a change to
  decide.

Once a change is decided, give it its bullet and id below, name the id in the step's line (a new line starts with an
empty `answer`), and regenerate.

When the C++ server is retired, each line's answer takes its step's place in `transcript.jsonl`, and
`service-answers.jsonl` and the list below go. The session then gains the steps that send what the replay lets
through until then: `roadmap_update_folders`, and the `folder` arguments.

## Intended changes

The Rust service answers these differently from the transcript on purpose. Each bullet opens with the change's id,
which a line of `service-answers.jsonl` names; the replay reads the ids from this list. A change marked *not played*
meets no step of the session, so it has no line, and the service's own tests pin it.

- `public-names`: **A refusal opens with the tool's public name**, reads and writes alike: `roadmap_get_tree: no such
  tree …`, `roadmap_update_nodes: …`, not `get_tree: …`. An agent calls `roadmap_<tool>`, so the sentence names what
  it called.
- `write-output-schemas`: **The write tools declare an `outputSchema`** and answer `structuredContent`:
  `roadmap_update_nodes`, `roadmap_change_edges`, `roadmap_create_node`, `roadmap_delete_node`,
  `roadmap_import_subgraph`, `roadmap_create_tree`, `roadmap_create_subtree`, `roadmap_delete_tree`,
  `roadmap_update_tree`, `roadmap_update_folders`, `roadmap_add_kind`, `roadmap_remove_kind` and
  `roadmap_update_kind`.
- `read-output-schemas`: **The read tools declare an `outputSchema`** and answer `structuredContent` too:
  `roadmap_list_trees`, `roadmap_get_tree`, `roadmap_get_diagnostics`, `roadmap_get_progress` and
  `roadmap_find_nodes`. `roadmap_get_nodes`, which declared one, now declares each field a node may carry.
- `masked-work`: **`roadmap_get_diagnostics` answers no `maskedWork`**, a list the tool always answered empty.
- `old-statuses`: **`active` and `inProgress` are refused** (not played), as any status but `complete` and `none` is:
  `roadmap_update_nodes: updates[1].status "active" is not one of {complete, none}`. The C++ door takes both for
  `none`, in a mark's `status` and in a node's `seedStatus`.
- `nul-character`: **A NUL character is refused in one wording** (not played), `<field> cannot contain a NUL
  character`, standing where an overlong text's `<field> would be … over the … cap` stands. The C++ door says `node
  "<id>": <field> cannot contain a NUL character` in `update_nodes`, and `<field> contains a NUL character` elsewhere.
- `read-arguments-first`: **A read judges its arguments before the tree they name** (not played), as a write does.
  `roadmap_get_nodes` sent `nodeIds: []` for a tree that does not exist answers `nodeIds must contain 1 to 200 unique
  node ids`, where the C++ door answers `no such tree "t_…"`. A `treeId` no tree can have is `no such tree` first in
  both.
- `unconfirmed-uncounted`: **A refusal for an unconfirmed subtree names its step and subtree without counting them**:
  `step "s" owns the subtree "t_…"` where the C++ door adds `, holding 1 step`, or `, holding 3 steps across it and
  the 1 subtree under it`. A write reads the tree it writes and the trees its pointers open, not every subtree under a
  branch it would hide, so it names only what it read.
- `out-of-order-by-step`: **`outOfOrder` without `"complete"` is named by its step** (not played):
  `roadmap_update_nodes: "s": outOfOrder acknowledges completing a node before its prerequisites, so it rides status
  "complete" only`, where the C++ door names the argument's path.
- `whole-resends`: **A resend under the same `requestId` answers the first send's reply whole**, byte for byte, with
  no `resumed` field. A resend of `roadmap_create_subtree` whose roadmap is gone answers `no such tree`, as the C++ door
  does.
- `request-conflict-sentence`: **A `requestId` sent again with other arguments is refused in a sentence that names it
  and the next move**: `<tool>: this requestId was sent before with other arguments; nothing was written. Send a new
  requestId for a new call.`, where the C++ door answers `the roadmap refused this write (request-conflict); nothing
  was written.`
- `unkept-replies`: **A dry run keeps no reply under its `requestId`, nor does a refused plan**, so the same call sent
  for real, or put right, runs under the id it was tried with. The C++ door keeps a dry run's reply, and the refusal of
  a tree that is gone, and answers the call sent next under that id `request-conflict`. Nor does a dry run look its
  `requestId` up: sent under one another call has spent, it answers its preview, where the C++ door answers
  `request-conflict` (this half is not played). A refusal the engine made of a call it ran stays kept
  (`parts-in-turn`).
- `busy-sentences`: **Busy has five sentences, each naming the caller's next move** (new, not played). A call writes
  in parts, one after another, and each tool names its parts in its own terms: a graph edit writes `the tree`, then
  `your own marks or pointers`; `roadmap_create_subtree` writes `the subtree on its step`, then `the subtree's
  legend`; `roadmap_update_tree` writes `its folder`, `its title on the step that holds it` and its own page, named by
  what that page's part writes: `its title and guide`, `its title`, or `its guide` (a subtree's title is its holding
  step's label, so a subtree's page writes its guide alone). `roadmap_create_tree` writes in one part. Where the
  caller reads what a call left, written `<reread>` below, is the tool's too: `Read the tree with get_tree before
  sending it again.`, and `Read your roadmaps and folders with list_trees before sending it again.` for
  `roadmap_create_tree`, `roadmap_update_folders` and `roadmap_delete_tree`.
  - this send wrote nothing: `<tool>: the roadmap is busy just now and this send wrote nothing. Send the same call
    again in a moment.` It answers a call no thread and no connection to the database was free for, a read among them,
    and a call whose tree moved under each of its three plans. An earlier send of its `requestId` may have written; sent
    again, the call answers what that one did.
  - a part may have landed, sent with a `requestId`: `<tool>: the roadmap is busy just now, and this call may have
    written <parts>, and perhaps <its last part>. Send the same call again with the same requestId in a moment and it
    finishes what began.` The last part's commit may have landed with its answer lost.
  - the same, sent without one: `<tool>: the roadmap is busy just now, and this call, sent without a requestId, may
    have written <parts>, and perhaps <its last part>. <reread> Send it with a requestId, and a resend finishes what
    began.`
  - another send of the same `requestId` still holds it: `<tool>: another send of this requestId is still running,
    and it may have written. Send the same call again with the same requestId in a moment and it answers what that
    send wrote.`
  - a call of one step whose answer was lost, a connection dropped after its commit among them: `<tool>: the roadmap
    failed while writing this call, so it may have been written. <reread>`
- `message-bytes`: **A message is at most 1 MiB, and a batch at most 4 messages** (not played), where the C++ door takes
  8 MiB and 16. A longer message answers `413` with a null-id error that names the bound and what to do: `a message is at
  most 1048576 bytes, and this one is longer: send the work in several calls, a long import a part at a time`. So does
  one that holds more than 200000 of the marks `{ [ , :` outside its strings, which names that bound. One
  `roadmap_import_subgraph` carries at most 786432 bytes of description text, where the C++ door takes 6291456. An
  account has 4 requests in hand at once; the next answers `503` with `Retry-After: 1`.
- `page-bytes`: **A page ends past 4 MiB of nodes whatever fields it shows**, with `nextCursor` and `pageBytes`, and the
  descriptions of `roadmap_get_tree` and `roadmap_find_nodes` say so. The C++ door ends a page so only where it shows
  descriptions; without them a page of many edges can pass 100 MiB. The listings alone play it.
- `answer-bytes`: **An answer is at most 16 MiB** (not played): one longer is a tool error, `<tool>: the answer is longer
  than 16777216 bytes, the most one call is answered with: ask for fewer fields or a smaller limit.` A tool that writes
  has written by then, and says so: `<tool>: the call is done and what it changed is kept, but its answer is longer than
  16777216 bytes, the most one call is answered with, so it is not sent. Read what changed with get_tree.`, or
  `list_trees` for the three tools that say so when busy. The C++ door sends an answer of any length.
- `unread-answers`: **An answer is held until its client has read it** (not played), at most 32 MiB of one account's
  beside each other. One that finds no room answers `503` with `Retry-After: 1` and says that what was called has run:
  sent again with the same `requestId` and body, a write answers what it left. A batch whose answers can never fit
  together answers `400` and says to send fewer.
- `parts-in-turn`: **A write lands its parts one after another, not together** (not played; the C++ door wrote them
  together, or not at all). Between two, a reader may see the first without the rest: a graph edit's tree without the
  caller's marks or pointers, or a subtree on its step without its legend. Each path that stops between them says so:
  - the roadmap refused a later part: `<tool>: the roadmap wrote <parts>, then refused <parts> (<code>): that part
    was not written. <reread>`, `those parts were` where it refused more than one.
  - a tree the call's pointers open was deleted between the two: `<tool>: the tree "<id>" this call opens was deleted
    before its pointers were written: the call wrote the tree, and none of your own marks or pointers. Read the tree
    with get_tree before sending them again.`
  - a later part was cut off: the busy sentences above that say a part may have been written.
  - a later part's own scope moved since the call read it (the caller's marks or pointers changed elsewhere): the
    refusal above, with code `stale`.
  - a resend under a `requestId` already answered with a refusal, which cannot tell how far that send got: `<tool>:
    this requestId was answered before: the roadmap refused that send (<code>), which may have written part of it,
    and each send under it answers so. <reread>` A deleted opened tree still answers its own sentence, and a call
    whose own tree is gone since answers `no such tree "<id>"`.

  `roadmap_create_tree` lands whole or not at all: one admit of `roadmap.createRoadmap`, a command only the server
  sends, writes the roadmap's entry in the caller's account, its title and its legend together. A call cut before it
  lands leaves nothing, so an account that held nothing still holds nothing.
- `dry-run-opens`: **A dry run's `opensError` says it applied nothing**: `Some steps own a subtree, which
  each opens whatever its opens holds: their opens would be left as it is — those ids are listed in opensRefused. This
  dry run applied nothing. To open another roadmap from this tree, set opens on a step that owns no subtree.` A landed
  call answers the C++ door's sentence.
- `folders`: **Folders are new**: `roadmap_update_folders` (write; a `delete` or `ungroup` row also needs
  `roadmap:delete`) makes, renames, re-guides, fills, deletes and ungroups folders in rows applied in order, `{rows:
  [{op, …}], requestId?}`, and answers `{applied: true, rows}`, one answer per row. `roadmap_create_tree` takes
  `folder` (a folder's id) and `roadmap_update_tree` takes `folder` (`""` files the roadmap out); its description
  names it, "file it in a folder with `folder`, or any of them" where the transcript's reads "or both".
  `roadmap_list_trees` takes `folder` to list one folder's roadmaps. A filed roadmap's row there carries `folder: {id,
  name}`, and its folder's guide stands in `roadmap_get_tree`'s `guides` as `{folderId, title, text, yours}`, with no
  `treeId` (neither is played). An unknown argument's sentence lists `folder` among what `update_tree` takes; nothing
  to set reads `nothing to set — pass at least one of "title", "guide", "folder".`
- `spent-ids`: **A call without a `requestId` spends one id per call, whatever it answers** (not played).
  `roadmap_create_tree`, `roadmap_create_subtree` and `roadmap_update_folders` draw their seed once, when the call
  starts, after its arguments pass; every plan the call makes again reuses it. The C++ door drew it only once the
  subtree's step was found, so a `roadmap_create_subtree` refused before that (no such tree, not yours, step gone, a
  missing grant) now spends one id where it spent none. A call refused by its arguments draws nothing, and a call with
  a `requestId` none: its ids come from the request.
- `planned-subtree-refusals`: **`roadmap_create_subtree`'s step refusals are worded from the plan** (not played),
  before any write: a step that opens a tree, sits too deep or is gone answers the transcript's sentences, and the
  same sentences when the engine refuses the planting because the step changed between the read and the call.
- `delete-tree-answer`: **`roadmap_delete_tree` answers `{deleted, id, branch: {subtrees, steps}, removed}`** (not
  played), without `resumed`: a resend under its `requestId` answers the first reply whole, and a call without one
  that lands after a cut answers `no such tree`, as a delete of a deleted roadmap does.

Kept as the C++ door has it, though it reads like a defect:

- **`roadmap_create_subtree`'s legend is the whole legend.** Sent with `kinds`, the call plants the subtree, then
  writes each sent kind whole (its hue, label, description and order, a text left out written empty) and kills every
  other kind the subtree holds, one a phone added between the planting and the legend among them. The legend the
  caller sent is the legend the subtree is born with.

What no call can express stays with the C++ tests (`ToolErrorContractTest.cpp`): rules over the catalogue's
declarations, the quickstart resource, a string that is not UTF-8, which no JSON text carries, and what the tool host
answers only to a caller in its own process.

## Dead sentences

Four refusals of the C++ tool host reach no client, because the server's gate refuses the call first: it knows every
tool's name and every key a tool's schema declares. The Rust service does not have them; the gate's own sentence is the
contract.

- `create_node` sent `nodeId`: `"nodeId" names a node that already exists — the id you propose for a NEW node is "id",
  and is minted from the label when you omit it.` The gate answers `unknown argument "nodeId"` (step 118).
- `add_kind` sent `kindId`: `"kindId" names a kind that already exists — the id you propose for a NEW kind is "id".`
  The gate answers `unknown argument "kindId"` (step 119).
- `import_subgraph` sent a node's `status`: `nodes[0].status is your own mark on this surface, not the document's — the
  authored baseline every reader sees is "seedStatus", and your own progress goes in "progress": [{nodeId, status}].`
  The gate answers `unknown argument "nodes[0].status"` (step 120).
- a name no tool has: `no such roadmap tool — call tools/list for the surface this connection may use.` The gate answers
  `no such tool on this server` (step 112).
