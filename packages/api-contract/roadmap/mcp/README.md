# Roadmap's MCP transcript

`transcript.jsonl` is roadmap's MCP contract as data ([roadmap-service.md](../../../../docs/foundation/roadmap-service.md)
§7.4): one session of calls through the server, and the exact bytes the server answers each. The role that replays it
is the server. The C++ backend replays it in `backend/test/products/roadmap/adapters/mcp/WireCorpusTest.cpp`, and the
Rust roadmap service's MCP endpoint (`services/roadmap`) is held to the same file when it is built.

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
  default kinds, by its `owner` (an account id), under its `id` and `title`. Each default kind was then removed by
  `remove_kind`, one write each: `removedKinds` names them, and their records stay, removed. `seq` is the roadmap's
  sequence number those writes leave, from which every later receipt counts. A roadmap holds nothing else: no steps,
  no guide.
- `clock`: the server's clock. Its first reading in the session is `nowMs`, and each one after it is `stepMs` later.
  No answer carries an instant: the clock only orders the edits.
- `nextRoadmapId`: the id the next roadmap is minted with. Each later one counts up by one in hexadecimal, as 16
  digits after `t_`. A `create_tree` call draws the next id once its arguments pass, and a `create_subtree` call once
  its step is found, whether or not a roadmap is made with it: a `create_subtree` refused, or answered
  `created: false`, spends one. No step sends a `requestId`, from which a call derives its id instead.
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
5. two reads that pin the state the session leaves, so a refusal that wrote would show.

## Regenerating

```sh
WM_REGEN_WIRE_CORPUS=1 ./build/windmill_mcp_tests
```

The run replays the file through the C++ server and writes the replay over it, then fails on purpose: a regeneration
is never a green run. It writes the fixture, each step's number and each answer, and keeps every byte the author wrote
of each step's `caller`, `method` and `params`. To add a step, write a line holding those three where the session's
state gives it its input, and regenerate. Then read the difference and run again without the variable.

A change to an answer is a reviewed change to this file. The review reads the difference, and the landing that
changes an answer says why. Where the Rust service changes an answer on purpose, the transcript changes in the same
landing.

## Intended changes

The Rust service answers these differently from the transcript on purpose. Its replay
(`services/roadmap/crates/mcp/src/protocol.rs`) names each one, and the transcript moves to them when the C++ server
is retired.

- **A refusal opens with the tool's public name**, reads and writes alike: `roadmap_get_tree: no such tree …`,
  `roadmap_update_nodes: …`, not `get_tree: …`. An agent calls `roadmap_<tool>`, so the sentence names what it called.
- **The write tools declare an `outputSchema`** and answer `structuredContent`: `roadmap_update_nodes`,
  `roadmap_change_edges`, `roadmap_create_node`, `roadmap_delete_node` and `roadmap_import_subgraph`.
- **A refusal for an unconfirmed subtree names its step and subtree without counting them**: `step "s" owns the
  subtree "t_…"` where the transcript adds `, holding 3 steps across it and the 1 subtree under it`. A write reads
  the tree it writes and the trees its pointers open, not every subtree under a branch it would hide, so it names only
  what it read.
- **`outOfOrder` without `"complete"` is named by its step**: `roadmap_update_nodes: "s": outOfOrder acknowledges
  completing a node before its prerequisites, so it rides status "complete" only`, where the transcript names the
  argument's path.
- **A resend under the same `requestId` answers the first send's reply whole**, byte for byte, with no `resumed`
  field.
- **Busy has five sentences, each naming the caller's next move** (new; the transcript has no busy step):
  - nothing was written: `<tool>: the roadmap is busy just now and nothing was written. Send the same call again in a
    moment.` It also answers a call whose tree moved under each of its three plans.
  - the tree may have landed without the caller's marks or pointers, sent with a `requestId`: `<tool>: the roadmap is
    busy just now, and this call may have written the tree but not your own marks or pointers. Send the same call
    again with the same requestId in a moment and it finishes what began.`
  - the same, sent without one: `<tool>: the roadmap is busy just now, and this call, sent without a requestId, may
    have written the tree but not your own marks or pointers. Read it with get_tree before sending the call again, or
    send it with a requestId so a resend finishes it.`
  - another send of the same `requestId` still holds it: `<tool>: another send of this requestId is still running,
    and it may have written. Send the same call again with the same requestId in a moment and it answers what that
    send wrote.`
  - a call of one step whose answer was lost, a connection dropped after its commit among them: `<tool>: the roadmap
    failed while writing this call, so it may have been written. Read the tree with get_tree before sending it
    again.`
- **A write lands its tree and the caller's own marks and pointers in two steps, not together** (the C++ door wrote
  them together, or not at all). Between the two, a reader may see the tree's edit without the caller's marks or
  pointers; nothing reads the marks or pointers without the tree. Each path that stops between them says so:
  - the roadmap refused the second step: `<tool>: the roadmap wrote this call's tree, then refused your own marks or
    pointers (<code>); they were not written. Read the tree with get_tree before sending them again.`
  - a tree the call's pointers open was deleted between the two: `<tool>: the tree "<id>" this call opens was deleted
    before its pointers were written: the call wrote the tree, and none of your own marks or pointers. Read the tree
    with get_tree before sending them again.`
  - the second step was cut off: the busy sentences above that say the tree may have been written.
  - the second step's own scope moved since the call read it (the caller's marks or pointers changed elsewhere): the
    refusal above, with code `stale`.
  - a resend under a `requestId` already answered with a refusal, which cannot tell how far that send got: `<tool>:
    this requestId was answered before: the roadmap refused that send (<code>), which may have written the tree.
    Read the tree with get_tree before sending any new edit.` A deleted opened tree still answers its own sentence.
- **A dry run's `opensError` says it applied nothing**: `Some steps own a subtree, which each opens whatever its
  opens holds: their opens would be left as it is — those ids are listed in opensRefused. This dry run applied
  nothing. To open another roadmap from this tree, set opens on a step that owns no subtree.` A landed call answers
  the transcript's sentence.

What no call can express stays with the C++ tests (`ToolErrorContractTest.cpp`): rules over the catalogue's
declarations, the quickstart resource, a string that is not UTF-8, which no JSON text carries, and what the tool host
answers only to a caller in its own process.
