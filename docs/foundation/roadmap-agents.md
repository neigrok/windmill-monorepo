# Agents on the tree

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Designed, not built. The owner has not approved it yet: §12 lists what needs their word. The work is in
the tree *Agents on the tree* (`t_ddf7bb59673e8e4c`), and each of its nodes lands as one pull request.

**Scope:** An agent serves a folder of roadmaps by itself. It takes the steps of its kinds that are ready, one at a
time, asks the owner before it guesses, and goes on when it is answered. Many agents run at once. This document
settles:
- what a step's state means to an agent (§3), and which steps are ready to take (§4);
- what the roadmap service adds: two tables, three tools and one limit on the caller (§5 to §8);
- what the runner beside each agent does (§9);
- what an agent can still do that the owner may not expect (§11).

**What it changes elsewhere:** [roadmap-service.md](roadmap-service.md) gains the tables (§4), the tools (§7.2) and a
grant in the resolve door's answer (§8.5). [sync-server.md](sync-server.md) gains one value a call carries to the
projection (§10 here). The node that builds each part updates the document it changes.

A *step* is what MCP calls a node.

## §1 Principles

- **P-1 The tree is the protocol.** An agent changes the tree with the roadmap tools everyone uses. What it asks,
  hands over or finishes, it writes in the tree, where the owner reads it as they read anything else.
- **P-2 The service keeps only what the tree cannot say:** who the agents are, and which of them holds which step.
  It stores no status of the work, so none can disagree with the tree.
- **P-3 The service never reaches an agent.** The runner asks, so an agent works from any machine.
- **P-4 The limit sits on the caller, not in each tool.** Every tool gets the roadmap it works on from one place, and
  that place knows the agent's folder.
- **P-5 What is not registered opens nothing.** A mistake with a key or a row leaves an agent with less, never more.

## §2 Vocabulary

- **Agent:** a worker the owner registered: a name, one folder, the kinds it serves and the MCP key it signs in with.
- **Assignment:** the record that an agent holds a step.
- **Lease:** the time until which an agent counts as running. It is the agent's, one for all it holds.
- **Runner:** the program beside an agent that asks for work and starts a session on it.
- **Session:** one Claude Code conversation, working one step.
- **Question:** a step of the kind named Owner that an agent puts in front of its own. Where a legend has no such
  kind, the agent adds it.

## §3 What a step's state means

`StepStanding::new(&Account, &Agent, tree, step)` is one pure function in the service's `domain`. It answers the first
line that holds:

| Standing | The tree says | For the agent that holds it |
|---|---|---|
| `Gone` | the step or its roadmap is not there, or its root is not in the agent's folder | its hold is over |
| `Complete` | it is complete | done, its hold is over |
| `Split` | it opens a roadmap | its work is in that roadmap, its hold is over |
| `OtherKind` | its kind is none of the agent's | handed over, its hold is over |
| `Locked` | it, or a step above it, waits on a prerequisite | waiting, still its own |
| `Workable` | none of the above | to be worked now |

- **A step above it** is the step that holds its roadmap, the step that holds that one, and so on up to the root.
  Today a step in a subtree reads available while the step that opens the subtree is locked. To an agent it is
  `Locked`. What `get_tree` answers does not change.
- **Only a subtree's holder counts, never a pointer.** A pointer opens a root roadmap, and a root is never locked from
  outside: several steps may point at it, some locked and some not, and some in folders the agent cannot read (R-3).
- **Opening counts in any status**, a dangling pointer included: what the step meant to open is the owner's to say.
- **Kinds match by name**, trimmed and with ASCII case folded, as folder names are. They never match by id: in the
  Windmill roadmap the kind `backend` is labelled Owner. A step whose hue no kind wears, or whose kind has no label,
  matches nobody.
- **The folder is compared as folders read** (`Folders::read_as`), since two folders of one name read as the first.

So everything an agent says about its step, it says in the tree:

| The agent wants to | It |
|---|---|
| ask the owner | adds a question and makes it a prerequisite of its step |
| have its work approved | does the same with an approval |
| split its step | creates a subtree on it, with the kinds of the roadmap it is in |
| hand it to another role | gives it that role's kind |
| finish | writes the evidence on it and marks it complete |

The owner takes a step back the same way: by changing its kind, moving its roadmap out of the folder or completing it.

**There is no tool to give a step back.** The nodes `write-the-design` and `take-a-node` ask for one, and this
document rules against it (R-4). The table above covers each reason an agent has to stop. A step given back for no
reason the tree shows would only be handed out again, often to the same agent.

## §4 Which steps are ready, and in what order

A step is **ready** for an agent when it is `Workable` and nobody holds it. It counts as held while its assignment's
agent is active, that agent's lease runs, and the step's standing for that agent is `Workable` or `Locked`.

`ReadySteps` answers them in one order:
1. the folder's root roadmaps, the oldest first, then by id. The action hands them over in that order, since the
   account model holds no dates (`TreeDates`);
2. inside a roadmap, its steps in authored order (`ord`, birth, id);
3. a step that holds a subtree is replaced, at its place, by the subtree's steps.

The list of roadmaps is sorted by last edit. An agent's own edits would reorder that, so it is not used. Oldest first
finishes what was started. If folders ever get an order of their own, it replaces line 1.

## §5 What the service stores

Two tables in the `roadmap` schema, read and written through the domain's ports. Each row carries a version and is
saved at the one it was loaded at, as `roadmap.refreshes` is.

**`roadmap.agents`**, primary key `(owner, id)`:

| Column | Holds |
|---|---|
| `owner`, `id` | the account, and an id minted for the agent |
| `key` | the platform's id of the agent's MCP key, never the token; unique for each owner, and looked up with the owner |
| `name` | 1 to 60 characters, unique among the owner's active agents as folder names are, by a partial index |
| `folder` | the folder it serves |
| `kinds` | 1 to 6 kind names |
| `may_delete` | whether it has the delete grant (§8) |
| `state` | `active` or `retired` |
| `lease_ends_at` | when it stops counting as running |
| `version` | moved by every save |

**`roadmap.assignments`**, primary key `(tree, step)`: the `owner` and the `agent` that holds the step, `taken_at` and
`version`.

- **An agent is retired, never deleted**, so what it did keeps its name (§10). Its assignments go in the same save.
- **Purges.** A purged roadmap's assignments go with it (`scopes_purged`). An erased account's agents and assignments
  go with it (`account_erased`).
- **Every save an action makes goes through the account's own write** (`Store::write`), which holds the account's lock
  until it commits and refuses an erased account. The listing worker's `Store::maintain` does neither, so it is not
  the precedent here. Every admission of the owner's holds the same lock. So a take, a takeover and an agent's edit
  never overlap, and rows saved in different orders cannot deadlock. The engine's purges run in transactions of their
  own, so a take that meets one may be refused or lose a deadlock. It then runs again.

## §6 `take_node`

`roadmap_take_node` takes no arguments. Only an agent's key is shown it and may call it. It is one action, `TakeNode`,
that reads and decides in a snapshot and saves in one transaction at its end:

1. Load the agent by its key, and renew its lease: `Agent::LEASE`, 15 minutes.
2. Read the owner's roadmaps, agents and assignments.
3. End each of the agent's holds whose step is neither `Workable` nor `Locked`.
4. If a step it holds is `Workable`, answer it: the first taken, where there are several.
5. Otherwise take the first ready step (§4): insert its assignment, or take over the one there.
6. Save all of it in one batch, at the versions read.

**Two agents never get one step.** The primary key lets one insert win, and a takeover is a save of the version read.
**A takeover also saves the agent it takes from**, unchanged, at its version. Renewing a lease saves that same row. So
when an agent comes back at the moment its step is taken over, one of the two saves is refused and reads again.
Without this, both would believe they hold the step. Every change of a hold moves the holder's row in this way, which
also covers an assignment that was deleted and inserted again between a read and its save.

**A refused save runs the whole action again**, from step 1, and so does a transient fault. No number of tries is set: each refusal means that
another agent's save landed, so agents that ask together all finish within as many rounds as there are agents.

**A lapsed lease takes nothing away by itself.** It only lets another agent take over. An agent that comes back first
renews the lease and holds what it held.

**The first taken, not the last unlocked.** `take-a-node` asks for the one that has just unlocked. The tree does not
record when a step unlocked, and either order works off the same steps before a new one is handed out.

**The answer:**

```json
{
  "agent": "dev-1",
  "leaseMillis": 900000,
  "node": {"treeId": "t_0123456789abcdef", "nodeId": "big-task"},
  "holds": [
    {"treeId": "t_0123456789abcdef", "nodeId": "big-task", "standing": "workable"},
    {"treeId": "t_0123456789abcdef", "nodeId": "small-task", "standing": "locked"}
  ]
}
```

- `node` is the step to work on next, or `null` when there is nothing yet. A runner whose session is under way does
  not switch to it (§9). The session reads the step, and the guides above it, with the tools it has.
- `holds` is every step the agent holds after this request. A step that left it is no longer the agent's, whatever
  the reason. Only the service can tell the runner this, since `get_tree` does not show a lock from above.
- `leaseMillis` is a length, not a time, so two machines' clocks are never compared.
- Asking again is safe. While a step the agent holds is `Workable`, no answer hands it a new one. A lost answer is
  asked for again, so the tool takes no `requestId`.
- The answer is as old as its snapshot. A step completed or locked just after it is judged again at the next request.

**Refusals:** a retired agent, a folder that is gone, and a key no active agent has. Each says what to do next.

**Instructions.** An agent's connection is given instructions of its own at `initialize`, about working a step. The
ones there today, about planning a person's goals, stay for everyone else.

**Cost:** one read of the whole account for each round, as `list_trees` makes. Ten agents that ask every 30 seconds
make 20 a minute. Ten that start at the same instant make up to 55, on a pool of 4 connections. Runners SHOULD spread
their requests.

## §7 Registering an agent

**The key.** An agent's MCP key has one scope, `roadmap:agent` (R-5). It is not a level of access. It says that what the
key opens is written in the service:
- **At the agents' own address, `/roadmap/mcp`,** it opens what its agent's row says (§8). With no active row it opens
  nothing. The roadmap service answers there on its public listener, and to agents' keys alone: a person's key or
  connection opens nothing there, so it never becomes a second way in for them. The address has been closed since every
  person's tools moved to `/mcp`, and this build opens it again.
- **At the main `/mcp`** it opens nothing, gym's tools included. The gateway there passes a bearer on to the services
  ([agents-gateway.md](agents-gateway.md) D-7), so it is they who refuse a credential that carries `roadmap:agent`,
  whatever else it names. The platform's `parseToolScope` gives nothing for a level it does not know, so this holds
  today.

This is how agents stay off the main endpoint, as the owner ruled on 2026-12-22 and again on 2026-12-24, and how no
endpoint that does not apply the folder's limit can accept an agent's key.

The platform's part, in `make-a-roadmap-only-key`:
- **A key can be made with a scope.** Today every key is account-wide, since `McpKeyService::mint` stores none. Two
  scopes are needed: `roadmap:agent`, and roadmap's own levels for the pilot, which runs at `/mcp` (§9).
- **The resolve door names `roadmap:agent` among a credential's `grants`**, and only where the key was made with it. An
  account-wide key allows everything, so it must not be read as an agent's.
- **OAuth never grants it.** The consent page stores the scope a client sends, so it has to refuse this one.

A credential that carries `roadmap:agent` opens only what its row says, whatever else it names.

**`roadmap_update_agents`** takes rows. A row registers an agent (name, folder, kinds, key, and `mayDelete`, off unless
sent), changes one, gives it a new key, or retires it. A change keeps what it does not send. It needs the read and
write grants, and a row that leaves `may_delete` on needs the delete grant too, so nobody hands out more than they
have. Any agent's key is refused.

**`roadmap_list_agents`** answers the owner's agents, each with its folder, its kinds, when its lease ends and the
steps it holds with their standing. It needs the read grant. Any agent's key is refused.

- **Naming the key.** A row carries the key's id, never its token. `GET /v1/mcp-keys` answers the id, and no screen
  shows it today; the screen that makes an agent's key has to.
- **A wrong id does no harm.** The service cannot check an id, since the platform owns keys. But it looks for a row
  only for a credential that carries `roadmap:agent`. So a row naming the owner's own connection does not touch it,
  and an agent whose row names the wrong key opens nothing.
- **A leaked key** is revoked on the platform, and the row is given a new one. The agent keeps what it holds.
- **Changing the folder or the kinds** ends the holds that no longer fit, at the agent's next request.

## §8 What an agent may do

The credential builds the `Caller` (`McpCredential::caller`). For an agent, the MCP route then loads the agent's row and
adds it. The `Caller` carries the ids its folder reads as, so the check needs only the root's own record.

The folder is applied in one place, `Caller::readable_roadmap`. Two things change so that no tool gets round it:
- `Caller::owned_tree`, which `delete_tree` uses, skips it today when the caller owns the account;
- an edit compares `expectedSeq` before it plans, and that refusal would show that a roadmap outside the folder exists.

Some reads never pass through it, and apply the folder themselves: `list_trees`, the guides above a roadmap, the loops
`get_diagnostics` lists, what a step's `opens` shows, and the check that a step may open a roadmap.

- **Reads.** A roadmap whose root is not in the folder answers as one that does not exist, someone else's public one
  included. The guides are the folder's and those of its roadmaps.
  - One thing is shown from outside: whether a roadmap a step opens is complete. Its title and its counts are not.
    Without this, `get_tree` would call a step locked that `take_node` calls workable.
- **Writes.** The same limit, judged when the edit is planned. The first admit pins the account's head
  (roadmap-service.md §7.3), so an edit planned before the owner moves the roadmap out is declined and planned again.
  Each admit reads the agent's row in its own transaction, and an edit of an agent that was retired or moved to
  another folder meanwhile is refused.
  - `create_subtree` pins no head today. For an agent it pins the account's and the step's roadmap's, or its subtree
    could land after the owner moved the roadmap away or locked the step.
- **Folders.** `create_tree` files the new roadmap in the agent's folder and refuses any other. `update_folders`, and
  the `folder` argument of `update_tree`, are refused, or an agent could widen its own reach.
- **Completing.** Three things decide whether a step is complete: its mark, the roadmap it points at, and its subtree.
  An agent may write any of them only on a step it holds that is `Workable`.
  - So it cannot mark the owner's approval, point it at a finished roadmap, or put a subtree on it. Nor can it
    complete its own step while a question stands in front of it.
  - A step the same call creates may open a roadmap at once.
  - It only ever sets complete. It never clears a mark, on its own step either: a correction is a new step.
  - The plan judges the standing, on the whole account as `take_node` does. An edit reads only the roadmaps near its
    own today, and a finished one it did not read would count as open.
  - The admit that writes reads the assignment again, in the same transaction and under the account's lock. So an
    agent whose step was taken over cannot complete it late, and one whose lease lapsed, but whose step nobody took,
    still can.
  - The refusal names the agent that holds the step, or says that nobody does.
- **Deleting.** `delete_node`, `delete_tree`, `remove_kind` and the `tombstone` of `import_subgraph` need the delete
  grant, which an agent has only where its row says `may_delete`. A `delete_tree` is refused while a step outside the
  folder opens the roadmap, since that step would go with it.
- **The tools it is shown.** `tools/list` leaves out what the caller can never call.

## §9 The runner

One runner serves one agent: a small Rust program in `tools/agent-runner`. It does the waiting, so Claude Code runs
only while there is work.

**The loop:** ask for a step; start a session on it, or resume the one it has; when the session ends, ask again. It
keeps the session's id and its git worktree beside the step's id on disk, and lets go of both when the step leaves
`holds`.

| The session ended, and the next answer | The runner |
|---|---|
| no longer holds the step | is finished with it |
| holds it as `locked` | keeps the session, and resumes it once the step is answered as `node` |
| still holds it as `workable` | resumes the session once and tells it so; the second time, it puts a question in front of the step with the session's last message |

- **While a session works**, the runner goes on asking every 30 seconds, which renews the lease. Another step in `node`
  waits its turn.
- **When the step leaves `holds`**, its session gets five minutes to end by itself, and is then stopped. Most often the
  session has just completed, split or handed over the step and is finishing. If the owner took the step back, it can
  no longer complete it (§8).
- **No silent stops.** A session that writes no output for a set time is stopped and handled as one that ended.
  A session stopped by the subscription's usage limit is resumed when the limit resets, and does not count.
- **Where steps come from is a trait.** The pilot's source reads one roadmap through the main `/mcp`: available steps
  of one kind that open nothing. With one agent, nobody else can take them. The second source is `take_node`.
- **Billing.** Sessions use the owner's Claude subscription. The runner refuses to start while an API key is set in
  its environment, and stops a session that reports one.
- **Permissions.** A session gets a written list of what it may do, and the agent's MCP server alone, never the
  owner's own. Permission checks are never switched off.

### §9.1 A session past its lease

An agent cut off from the service has to stop before another may start on its step. The runner alone cannot promise
that: it may crash, and a Mac that wakes from sleep runs the session on before the runner has asked again. So the check
sits in the session:
- The runner writes down when the lease ends, counted from the moment it sent the request that was answered.
- Before each tool call, a hook compares that time with the clock, and refuses the call once it has passed. The hook
  is set to block when it fails (`onFailure: "block"`), since Claude Code lets the call through otherwise. A session
  never runs with `--bare`, which skips hooks.
- A session whose lease ran out, or that an earlier run of the runner left behind, is stopped before the runner asks
  again. Asking first would renew the lease and let the old session go on, perhaps on a step another agent now has. If
  the step is still held, the session is resumed.

What is left is a call already under way when the lease ends, a push or a merge among them. It cannot complete a step
that another agent has taken (§8).

### §9.2 A question

A question holds one decision. It says what the agent found, gives the choices and names the one it recommends. The
agent links it in front of its step and ends its turn. The owner's answer is written on the question before it is
completed, and the resumed session reads it there.

### §9.3 A pull request

A developer agent names the step's id in the title of its pull request, and an agent that did not write the change
reviews it. Two agents that hold two steps may still change the same code: that is for git and the review to catch,
not for the service.

## §10 Who did what

An agent works in the owner's account, so `roadmap.activity` names the owner for its edits. The row gains a nullable
`agent`, the agent's id. Its name is read when the feed is, so a renamed agent reads by its new name and a retired one
keeps its own. Only the owner sees it. Anyone else who can read the roadmap sees the owner, as today.

- **How the agent gets there.** The engine hands a projection the caller's account, the origin and the gesture
  (`Committed`), and no credential. A call therefore carries one value of the product's own, which `Committed` hands
  back unread.
- **What the feed leaves out today.** It tells of a step's label and colour, of links and of kinds. It tells nothing of
  a step's description, or of a roadmap's title or guide. Those are how an agent could change what the owner asked for
  or what other agents are told, so the same node adds a deed for each.

Holds are never synced. They live in the service's tables, so a reader or a fork of a public roadmap never sees them.

## §11 Invariants, and what they leave open

- **INV-1** Two agents never hold one step.
- **INV-2** An agent writes only on a step it holds what makes that step complete: its mark, its pointer or its
  subtree.
- **INV-3** Through the roadmap service, an agent reads and writes only its folder, judged at the first admit of each
  call. The one exception is whether a roadmap opened from the folder is complete.
- **INV-4** While a step an agent holds is `Workable`, it is handed no other.
- **INV-5** No agent registers, changes or retires an agent, itself included.
- **INV-6** An agent's key opens nothing at any endpoint that does not apply its agent's row.

Otherwise an agent may reshape its folder's roadmaps, because that is how it works. It cannot split a step it does not
hold, one it has just made included, so it splits one level at a time. It can still:
- complete a step nobody holds by finishing the last open step of its subtree or, with the delete grant, by deleting
  that one;
- cut the link to a question, which unlocks its own step without an answer;
- reword the owner's step;
- give the owner's step its own kind, and then be handed it and complete it;
- rename a legend's kinds, or rewrite a roadmap's guide, which other agents then follow.

These are not refused. Each shows in the roadmap's activity under the agent's name once §10 is built.

What the service cannot see:
- **Two runners with one key.** Both are the same agent to the service, and both are handed the same step. A runner
  locks its folder on disk, which covers one machine only.
- **The machine.** A session can do there whatever its list of permissions allows, and what it does on GitHub is
  GitHub's to limit.
- **The pilot.** It runs before any of this is built, on a key that opens roadmap alone, with none of §8's limits. Its
  agent could complete its own approval. Only its rules, and its list of permissions, hold it back.

## §12 For the owner to approve

The design is drawn on these defaults. Each can change without changing the rest.

1. **While an agent waits on the owner, it takes another step.** The waiting one stays its own and comes back first.
2. **In the pilot, an agent merges only after the owner completes an approval** in front of its step, since a merge
   can deploy to production.
3. **A step is complete when its work is live**, not when it is merged, and the agent marks it. This replaces the
   ruling of 2026-12-12 that the merge closes it. A design is live once the owner has completed its approval, which
   stands in front of the designer's step; the agent then completes its own.
4. **A question completed with no answer written on it means the recommended choice.**
5. **An agent's key has a scope of its own, `roadmap:agent`** (§7), in place of a key with roadmap's read and write.
   `register-an-agent` and `make-a-roadmap-only-key` are reworded to this once it is approved.

## §13 Rulings

The owner's, by date, are on the node `decide-how-agents-run`. These are the design's own:

- **R-1 One new tool to work with, `take_node`.** `complete_node` and `ask_question` would repeat what the tree already
  says. The other two new tools are the owner's.
- **R-2 Claims by constraint and version, never skip-locked.** Whether a step is ready is computed from the tree, so
  there is no stored queue to select from.
- **R-3 A pointer's lock does not count.** Its steps may disagree, and may sit where the agent cannot read.
- **R-4 No tool to give a step back.** The tree already says each reason to stop.
- **R-5 An agent's key is marked as one, and opens only what its row says.** A plain roadmap key would reach the whole
  account whenever its row was missing or named another key, and the service could not tell it from an account-wide
  one: both answer the same three grants.
- **R-6 One lease for each agent, not for each step.** A step that waits days on the owner stays with its agent for as
  long as the runner lives.
