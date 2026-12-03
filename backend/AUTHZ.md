# Authz — enforcing the session on the data plane

`AUTH.md` gives identity (a session behind a cookie or bearer). This is enforcement: how that
session gates the tree, sync and MCP surfaces.

## The model

Visibility-gated read, owner-only write, per-user progress. The two predicates are `canRead` and
`canWrite` in `products/roadmap/domain/Access.h`, and every surface calls those and no parallel copy. A roadmap's
records live in the sync engine; the engine's own gates admit a device's reads and writes on them
(`docs/foundation/engine.md`), and what follows is the server's own doors: MCP through roadmap's door, tending through
it, and the read routes beside sync.

- **Reads** (MCP `get_tree`, `get_nodes`, `find_nodes`, `get_progress`, `get_diagnostics`; `GET …/progress` and
  `…/activity`; the share page, its card and video; the gallery) gate on `canRead`: a `private` tree is its owner's
  alone, a `public` one is readable by anyone holding the id. A denial is byte-identical to an absent tree, so no id
  can be probed for existence (`TreeApiTest`, `ToolErrorContractTest`). `GET …/progress` serves the **owner's**
  marks to every reader under the same gate: the stored marks to a caller `canWrite` admits, and to every other reader
  the owner's derived completion (`application/EngineReadModels`).
- **The tree a step opens** goes only to a caller `canWrite` admits, because the tree it opens may be private: MCP's
  reads answer a step's `opens` to that caller alone, and to every other reader only the subtree a step owns, which
  whoever reads the tree may read. `get_diagnostics` answers `treeLoops` and `danglingPointers` to that caller alone,
  every other reader the graph's diagnostics alone; `get_tree`'s `guides` are that caller's own trees above the tree,
  and every other reader is answered the tree's own guide alone. An MCP write that sets a pointer is refused unless
  it names a standing root of the caller's, in the same words (`opens-not-yours`) for an absent tree, a hidden one and
  someone else's, so the refusal confirms no id; a subtree of the caller's is told as one (`opens-a-subtree`). A
  pointer sent a step that owns a subtree is refused `owns-a-subtree` only past the write gate, and names the step and
  nothing of its subtree.
- **A tend** runs as the owner on labels that may be someone else's words, so `ScopedToolHost` offers it no `opens`
  argument or field, no `includePointers` and no `includeGuides`, and sends the last two as `false` on every call:
  it reads the tended tree's own guide and no other tree's (`ScopedToolHostTest`).
- **Document writes** (MCP's structural tools) require a caller and gate on `canWrite`, which is ownership and nothing
  else. A roadmap is born owned: it is created in its owner's account. **An unowned tree is nobody's to write**: the
  house account owns every roadmap nobody owned before the move, the public demo among them, and nobody signs in as
  it. Every write path reads first, so a refusal never confirms that a private id names something
  (`ToolErrorContractTest`, every write tool on a private tree and an absent one alike); a readable tree the caller
  does not own is refused `not-yours`.
- **Forks** require read access to the source and create new trees owned by the recipient — the root
  and its standing branch — and do not require write access to the source. A subtree is never forked
  alone (`DoorForksTest`, `DoorToolsTest`).
- **Progress marks** (an MCP `status` row) are not document writes and are not owner-gated. They gate on `canRead`
  alone, and each caller writes only their own overlay. Any reader may mark any tree they can read, and nobody's
  marks are visible in anyone else's overlay but as the owner's marks above. A mark on a step that opens a tree of
  the writer's, or owns a subtree, is refused `opens-a-tree` with the call's other marks recorded, in a sentence
  that names the step and no tree (`ScopedToolHostTest`).

A roadmap's owner is the account whose product scope holds its `tree` record (`RoadmapRecords::ownerOf`). No write
moves a record between accounts, and the house account, which owns every roadmap nobody owned before roadmap's move onto
the engine, is signed in by nobody, so what it owns is written by nobody.

**A subtree's access is its root's** (`SPEC.md`, Model, Subtrees, and Authorization): the root's owner and
visibility, and absent while the root is deleted or an owning step on the way down from it is, to its owner and every
reader alike. So whoever may read a tree may read every standing subtree under it and every tree above it, which is why
a step's `subtree` goes to a tree's readers with the subtree's id and the owner's counts, and why MCP `get_tree`
answers its readers the `path` down from its root. A tend is answered no `path`, `parent`, `root` or `depth`
(`ScopedToolHost` drops them), it is not offered `create_subtree`, and it is not offered `branches`: a step's subtree
is removed by its owner, never by a tend (`ScopedToolHostTest`). Creating a subtree is a write of the parent: MCP
`create_subtree` judges its arguments and its `kinds` first, which answer the same for an absent id as for a tree the
caller cannot read; then it answers a tree the caller may not read as an absent one, `no-such-tree`, and one they may
read and do not own `not-yours`. A fork aimed at a subtree is refused `not-a-root`, after the read gate, so it tells only
someone who may read the subtree where it hangs. A deletion of an owning step names its subtree (`branches`) or is
refused `branch-unconfirmed` after the write gate.

## Per surface

`SentCaller` (`platform/adapters/http/Caller.h`) reads a request's caller by the one credential rule
(`AUTH.md`, Native surface notes) and `AuthService::revalidate` resolves each session's digest to its
account and rolls the session. The REST routes and the live sync socket reuse them, and no surface trusts a
client-supplied user or actor id.

### REST

The caller is resolved per request through `SentCaller`. A read serves a lapsed credential as
anonymous and answers other credentials the rule refuses `401 unauthenticated`. The share page
(`/t/{id}`), its card and its video serve every credential that serves no account as anonymous. Only
an answer for a roadmap anyone with its address may read carries `Cache-Control: public, max-age=300`;
the answer for a private one, its owner's included, and for an absent or unreadable id is
`private, no-store`, so no cache hands one caller's answer to another and the two read alike.

Reads gate on `canRead` and answer a denial as a `404` byte-identical to absence. Writes require an
authenticated caller (`401` for anonymous) and then gate on `canWrite`. The fixed `dev` actor survives only as
`main.cpp`'s MCP fallback.

### MCP-HTTP (`/mcp`)

`McpHttpEndpoint::handlePost` refuses a request whose `Origin` is not allow-listed before anything
else runs. `McpHttpEndpoint::resolveCaller` then takes the `Bearer` and tries, in order: an OAuth 2.1
access token bound to this resource, a personal MCP API key (`mcp_keys`, digest at rest), then the
shared `WINDMILL_MCP_TOKEN`. Each credential answers with its own grant, so a read-only token stays
read-only for the rest of the request. No match is a `401` carrying the
`WWW-Authenticate: Bearer resource_metadata=…` challenge the MCP Authorization spec requires. With
no auth wired at all (local, tests) the default caller is used.

Tool gating is the same predicate as REST: `RoadmapDoorTools` runs `canRead` on every read tool and
`canRead` then `canWrite` on every mutating one.

The rate limiter sits in front of all of it. It is a `registerSyncAdvice`, not a Drogon filter,
because a pre-routing advice that returns a response binds to the observer overload and is silently
dropped. The sync join point runs ahead of routing, so the order is rate-limit → authenticate →
authorize → handler.

`WINDMILL_MCP_TOKEN` is an optional shared bearer fallback. The production composition root always
wires OAuth and personal MCP keys, so an empty shared token still requires one of those credentials.

## Still open

- **Rolling-session write amplification.** `AuthService::revalidate` calls `refreshSession` — a DB
  write — on every authenticated call, with no TTL throttle. That is a write per read. Roll only when
  a session is near its expiry.
- **No CI guard against a published port.** Nothing in `.github/workflows/` fails if `db`, `server` or
  `embedder` gains a `ports:` mapping or `network_mode: host`. Only `caddy` publishes ports
  (`deploy/docker-compose.yml`), and only convention keeps it that way.
- **The tenancy model.** Per-user only, or orgs + roles? `orgs`, `org_members` and `trees.org_id`
  exist in `db/schema.sql` as a reservation and no code reads or writes any of them. The answer
  decides whether the check stays `caller == owner_id` or becomes a membership lookup.

## Rules that do not expire

- Never read the acting user or actor from the request body or a client field — always from the
  server-resolved session.
- The `wm_session` cookie is `SameSite=Lax`, which blocks cross-site POST. Don't loosen it to `None`
  without CSRF tokens.
