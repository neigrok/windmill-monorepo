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

What no call can express stays with the C++ tests (`ToolErrorContractTest.cpp`): rules over the catalogue's
declarations, the quickstart resource, a string that is not UTF-8, which no JSON text carries, and what the tool host
answers only to a caller in its own process.
