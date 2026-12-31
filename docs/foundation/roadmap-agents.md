# Agents on the tree

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** The runner is built and works one roadmap (§9). The service hands out steps: §3 to §6 and §10 are built, and
nothing calls `take_node` yet. The owner cannot see the agents (§7). §8 is put off until the owner asks for it. §12
says what was settled, when and by whom. The work is in the tree *Agents on the tree* (`t_ddf7bb59673e8e4c`), and each
of its nodes lands as one pull request.

**Scope:** An agent serves a folder of roadmaps by itself. It takes the steps of its kinds that are ready, one at a
time, asks the owner before it guesses, and goes on when it is answered. Many agents run at once. This document
settles:
- what a step's state means to an agent (§3), and which steps are ready to take (§4);
- what the roadmap service adds: two tables and one tool (§5 to §7);
- what a key of the agent's own would add later (§8);
- what the service relies on in the runner beside each agent (§9);
- what an agent can still do that the owner may not expect (§11).

**What it changes elsewhere:** [roadmap-service.md](roadmap-service.md) has the two tables (§6.3), the tool (§7.2) and how
it is tested where the replay does not reach (§7.4). [sync-server.md](sync-server.md) gains one value a call carries to
the projection (§10 here). The node that builds each part updates the document it changes.

A *step* is what MCP calls a node.

## §1 Principles

- **P-1 The tree is the protocol.** An agent changes the tree with the roadmap tools everyone uses. What it asks,
  hands over or finishes, it writes in the tree, where the owner reads it as they read anything else.
- **P-2 The service keeps only what the tree cannot say:** who the agents are, and which of them holds which step.
  It stores no status of the work, so none can disagree with the tree.
- **P-3 The service never reaches an agent.** The runner asks, so an agent works from any machine.
- **P-4 The runner is a wrap.** It hands steps over and changes nothing else: not the roadmap, and not how the agent
  works.

## §2 Vocabulary

- **Runner:** the program an agent is started in, [windmill-runner](https://github.com/neigrok/windmill-runner). It asks
  for steps and types them into the agent.
- **Agent:** a coding agent in a runner, such as Claude Code or OpenCode. To the service it is an id, a name, one folder
  and the kinds it serves, as its runner sent them.
- **Assignment:** the record that an agent holds a step.
- **Lease:** the time until which an agent counts as running. It is the agent's, one for all it holds.
- **Question:** a step of the kind named Owner that an agent puts in front of its own. Where a legend has no such
  kind, the agent adds it.

## §3 What a step's state means

`StepStandings::new(&Account)` in the service's `domain` reads each standing roadmap of the owner's once, and
`standing(&ServedKinds, step)` answers what one step is to an agent that serves those kinds in that folder. It is pure,
and answers the first line that holds:

| Standing | The tree says | For the agent that holds it |
|---|---|---|
| `Gone` | the step or its roadmap is not there, or its root is not in the agent's folder | its hold is over |
| `Complete` | it is complete | done, its hold is over |
| `Split` | it opens a roadmap | its work is in that roadmap, its hold is over |
| `OtherKind` | its kind is none of the agent's | handed over, its hold is over |
| `Locked` | it waits on a prerequisite, or a step above it is not available | waiting, still its own |
| `Workable` | none of the above | to be worked now |

- **A step above it** is the step that holds its roadmap, the step that holds that one, and so on up to the root.
  Today a step in a subtree reads available while the step that opens the subtree is locked. To an agent it is
  `Locked`. What `get_tree` answers does not change.
- **A subtree hangs from the step it is seated at,** as its path and title do, even where that step's own branch does not
  name it. The service writes both together, so only damaged data tells them apart. There `get_tree` shows the step
  without a subtree, and an agent is told `Split`, so that no work is lost from sight.
- **A step above has to be available, not only free of prerequisites.** So one that is complete shuts what is still open
  below it. That too takes damaged data, since a step that opens a roadmap is complete only when the roadmap is.
- **Only a subtree's holder counts, never a pointer.** Several steps may point at one roadmap, some locked and some not,
  and some in other folders (R-3).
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

**There is no tool to give a step back** (R-4). The table above covers each reason an agent has to stop. A step given
back for no reason the tree shows would only be handed out again, often to the same agent.

## §4 Which steps are ready, and in what order

A step is **ready** for an agent when it is `Workable` and no other agent holds it. Another agent's assignment counts as
a hold while the step's standing for that agent is `Workable` or `Locked`, and either
- that agent's lease runs, or
- the agent that asks has not run for `Agent::SETTLED_MILLIS` yet, 5 minutes (§9.1).

`StepStandings::workable` answers the workable ones in one order, and the action takes the first that nobody else holds:
1. the folder's root roadmaps, the oldest first, then by id. The account model holds no dates, so the action hands over
   those the store reads with the roadmaps (`TreeDates`), as `list_trees` does;
2. inside a roadmap, its steps in authored order (`ord`, birth, id);
3. a step that holds a subtree is replaced, at its place, by the subtree's steps.

The list of roadmaps is sorted by last edit. An agent's own edits would reorder that, so it is not used. Oldest first
finishes what was started. If folders ever get an order of their own, it replaces line 1.

**A folder may hold work of more than one repository.** The service does not know which checkout an agent was started
in, and a subtree's steps come with the roadmap above it. So where a roadmap is worked in another repository, its kinds
MUST carry names of their own, such as `Runner developer`, and the agent started in that checkout serves that name.
Windmill's folder needs this before an agent serves it: the runner's own roadmap is a subtree there, and its kind is
`Developer` today.

## §5 What the service stores

Two tables in the `roadmap` schema, read and written through the domain's ports. Each row carries a version and is
saved at the one it was loaded at, as `roadmap.refreshes` is.

**`roadmap.agents`**, primary key `(owner, id)`:

| Column | Holds |
|---|---|
| `owner`, `id` | the account, and the id the runner sent |
| `name` | what the owner reads, 1 to 60 characters; two agents may share one |
| `folder` | the folder it serves |
| `kinds` | 1 to 6 kind names, each at most 24 characters, as a kind's label is. Of two that match (§3) one is kept |
| `running_since` | since when it has asked with no silence of `Agent::SILENCE_MILLIS`, 2 minutes, or longer |
| `lease_ends_at` | when it stops counting as running |
| `version` | moved by every save |

**`roadmap.assignments`**, primary key `(owner, tree, step)`: the `agent` that took the step, `taken_at` and `version`.
A row never changes. A step that goes from one agent to another has its row deleted, at the version read, and another
inserted in the same save. The key begins with the owner, so what refuses an insert is always a row the owner's next
read shows. A foreign key ties each row to its agent's, and deletes it with that.

- **An account has 50 agents at most.** One more takes the place of the one that has been silent longest, if that is a
  day or more, and that one's assignments go with it. Otherwise it is refused. So nobody has to clean up, and ids that a
  faulty client makes up do not pile up. The insert of a new agent counts the account's rows under its lock, and is
  refused for a version where 50 stand: two that ask for the last place at once cannot both take it.
- **Purges.** A purged roadmap's assignments go with it (`scopes_purged`). An erased account's agents and assignments
  go with it (`account_erased`). A purge locks its rows in the key's order, as a take deletes its own.
- **Every save an action makes goes through the account's own write** (`Store::write`), which holds the account's lock
  until it commits and refuses an erased account. The listing worker's `Store::maintain` does neither, so it is not
  the precedent here. Every admission of the owner's holds the same lock. So a take, a takeover and an edit never
  overlap, and rows saved in different orders cannot deadlock. The engine's purges run in transactions of their own, so
  a take that meets one may be refused for a version, and runs again. A replaced agent's rows and an erased account's go in
  no set order, so a purge at that moment may end in a deadlock, which one of the two loses: a take then answers `busy`
  (§6), an erasure is called again, and a purge is tried again by the next sweep.

## §6 `take_node`

The runner calls `roadmap_take_node` with:

| Argument | Is |
|---|---|
| `agent` | the agent's id, which the runner made and keeps (§9): 1 to 64 letters, digits, `-` and `_` |
| `name` | what the owner reads. The runner makes it of its checkout's folder and the kind, `windmill · Developer`, and cuts it to 60 characters |
| `folder` | the id of the folder the owner chose in the runner's menu |
| `kinds` | the names of the kinds chosen there |
| `ready` | whether the agent is ready for a new step |

It is one action, `TakeNode`, that reads and decides in a snapshot and saves in one transaction at its end:

1. Load the agent by its id, or make it. Give it the name, folder and kinds that were sent, and renew its lease:
   `Agent::LEASE_MILLIS`, 15 minutes. Where it is new, or its last request (the lease's end less 15 minutes) is 2
   minutes ago or more, it runs since now.
2. Read the owner's roadmaps, agents and assignments.
3. If a step it holds is `Workable`, answer it: the first taken, where there are several.
4. Otherwise, if the agent is ready, take the first ready step (§4): insert its assignment, and delete the one of another
   agent's that stands there. Where it took one, delete its assignments whose step is neither `Workable` nor `Locked`.
5. Save all of it in one batch, at the versions read.

**An agent that is not ready is given nothing new.** It may be at work, waiting for a permission or talking to a person.
Its runner still asks, which renews the lease.

**A hold that is over is deleted only when its agent takes another step.** Until then the assignment stays and counts
for nothing (§4). So where the owner renames a kind or moves a roadmap, and undoes it a minute later, the step is still
with the agent that is at work on it, unless another has taken it meanwhile.

**Two agents never get one step.** The primary key lets one insert win, and a takeover deletes the row it read, at its
version. **A takeover also saves the agent it takes from**, unchanged, at its version. Renewing a lease saves that same
row. So when an agent comes back at the moment its step is taken over, one of the two saves is refused and reads again.
Without this, both would believe they hold the step. Every change of a hold moves the holder's row in this way, which
also covers an assignment that was deleted and inserted again between a read and its save.

**A save refused for a version runs the whole action again**, from step 1. No number of tries is set: each such refusal
means that another agent's save landed, so agents that ask together all finish within as many rounds as there are
agents. A transient fault is not tried again. It answers `busy`, as every tool's does, and gives its place back.

**A lapsed lease takes nothing away by itself.** It only lets another agent take over. An agent that comes back first
renews the lease and holds what it held.

**The first taken, not the last unlocked.** The tree does not record when a step unlocked, and either order works off
the same steps before a new one is handed out.

**The answer:**

```json
{
  "node": {"treeId": "t_0123456789abcdef", "nodeId": "big-task"},
  "holds": [
    {"treeId": "t_0123456789abcdef", "nodeId": "big-task", "standing": "workable"},
    {"treeId": "t_0123456789abcdef", "nodeId": "small-task", "standing": "locked"}
  ]
}
```

- `node` is the step to work on next, or `null` when there is none. A runner whose agent is at work does not switch to
  it.
- `holds` is every step the agent holds after this request that is `workable` or `locked`. A step that left it is no
  longer the agent's. Only the service can tell the runner this, since `get_tree` does not show a lock from above.
- Asking again is safe. While a step the agent holds is `Workable`, no answer hands it a new one. A lost answer is
  asked for again, so the tool takes no `requestId`.
- The answer is as old as its snapshot. A step completed or locked just after it is judged again at the next request.

**Refusals:** a folder that is gone, for an agent the service knows too, whose lease is then not renewed; and an account
with 50 agents of which none has been silent for a day. Each says what to do next. A request that meets
the erasure of its account fails and leaves no agent.

**It needs the read grant.** A hold is a row of the service's own and changes no roadmap, so the runner's sign-in stays
as it is, `roadmap:read`.

**`tools/list` leaves it out.** The list goes by grants alone, so every connection that reads roadmaps would be offered
the tool: a person's, and the wrapped agent's own. An agent that called it would hold a step under an id nobody runs.
`DeclaredTool::with_listed(false)` (packages/service, `crates/mcp`) marks a tool that answers and is not listed. The gateway
sends a call on by the first word of the tool's name, so an unlisted tool is reached at `/mcp` like any other. This
keeps an agent from finding it. It does not forbid it (§11).

**Cost:** one read of the whole account for each request, as `list_trees` makes, and one save. Of agents that take a step
at the same instant one wins, and each of the others reads the account again. Ten agents that ask every 30 seconds make
20 requests a minute. All runners and agents of the owner's share what the service allows one account and all accounts:
4 requests in hand for each account, and 2 tool calls at once in the whole service (roadmap-service.md §7.3). So runners
MUST spread their requests, and MUST take `503` and `busy` as "ask again next time". None of this has been measured.

## §7 Who the agents are

**An agent is registered by its first request.** The owner chooses the folder and the kind in the runner's menu, and
that is how they configure which kinds have agents. There is no tool to register, change or retire one:
- a request with another folder or other kinds changes the agent, and the holds that no longer fit are over;
- an agent that no longer runs loses its steps to the next one, once its lease has ended.

**An id is not a secret.** Whoever may read the owner's roadmaps may ask under any id. All it opens is a hold.

**Showing them** is a read for the web, with the owner's session: each agent, whether it runs, and the steps it holds
with their standing. The node `show-who-holds-a-node` builds it. Holds are never synced. They live in the service's
tables, so a reader or a fork of a public roadmap never sees them.

## §8 Put off: a key of the agent's own

This section MUST NOT be built before the owner asks for it (§12). It keeps what was worked out, checked against the
code on 2026-12-30.

The owner ruled that an agent touches nothing outside its folder (2026-12-12), and that agents have an address of their
own and open nothing at the main one (2026-12-22 and 2026-12-24). §3 to §7 do neither: the agent goes on editing as the
owner, through the owner's connection at `/mcp`. What follows would do both. The owner sets the connection up in each
agent, since the runner does not touch an agent's settings.

### §8.1 The key

An agent's MCP key has one scope, `roadmap:agent` (R-5). It is not a level of access. It says that what the key opens is
written in the agent's row, which gains the key's id (never the token) and `may_delete`.
- **At the agents' own address, `/roadmap/mcp`,** it opens what its agent's row says. With no row it opens nothing. The
  roadmap service answers there on its public listener, and to agents' keys alone. The address is closed today
  ([agents-gateway.md](agents-gateway.md) §7).
- **At the main `/mcp`** it opens nothing, gym's tools included. The gateway passes a bearer on unread (agents-gateway.md
  D-7), so the roadmap service refuses there a credential that carries `roadmap:agent`, whatever else it names. Gym is
  told of gym's grants alone, and such a key has none.
- **Its row is the owner's to write.** With the key, the row is a boundary. So `take_node` no longer changes the folder,
  the kinds or `may_delete` of an agent that has a key: a tool of the owner's does. It asks for the write
  grant, which the runner's sign-in does not have, and for the delete grant too where `may_delete` is set, and it refuses
  an agent's key.
- **The owner names the key by its id,** which `GET /v1/mcp-keys` answers and no screen shows today. A leaked key is
  revoked, the row is given a new one, and the agent keeps what it holds.
- **Its connection is told how to work a step** at `initialize`, in place of how to plan a person's goals. `tools/list`
  leaves out what it can never call.

In the accounts service (`services/accounts/crates/domain`):
- `AgentKey::new` gives every key `ToolScope::every()`, and `POST /v1/mcp-keys` takes a name alone. It has to take a
  scope.
- `ToolScope` knows a product with `read`, `write` or `delete`, and drops any other word. It has to learn
  `roadmap:agent`, and keep it out of `every()` and out of what a consent may grant.
- The resolve door names it among a credential's `grants` (roadmap-service.md §8.5), and only where the key was made
  with it.

### §8.2 What the key's agent may do

Roadmap's own `Caller` (`plans/planned.rs`) holds an account and its grants, and `RoadmapTools::call` makes it. For an
agent it would hold the agent's row too, with the ids its folder reads as, so the check needs only the root's own record.

The folder is applied in one place, `Reader::readable_roadmap`, which `Caller::readable_roadmap` goes through. Two things
change so that no tool gets round it:
- `Caller::owned_tree`, which `delete_tree` uses, skips it when the caller owns the account;
- an edit compares `expectedSeq` before it plans, and that refusal would show that a roadmap outside the folder exists.

Some reads never pass through it, and apply the folder themselves: `list_trees`, the guides above a roadmap, the loops
`get_diagnostics` lists, what a step's `opens` shows, and the check that a step may open a roadmap.

- **Reads.** A roadmap whose root is not in the folder answers as one that does not exist, someone else's public one
  included. The guides are the folder's and those of its roadmaps.
  - One thing is shown from outside: whether a roadmap a step opens is complete. Its title and its counts are not.
    Without this, `get_tree` would call a step locked that `take_node` calls workable.
- **Writes.** The same limit, judged when the edit is planned. The first admit pins the account's head
  (roadmap-service.md §7.3), so an edit planned before the owner moves the roadmap out is declined and planned again.
  Each admit reads the agent's row in its own transaction, and an edit of an agent whose folder changed meanwhile is
  refused.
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

## §9 The runner

The runner has a repository and a README of its own. The owner starts it in a checkout, chooses in its menu, and starts
Claude Code, OpenCode or another agent inside it. The agent's permissions, model, settings, branches and worktrees are
between the agent and the owner.

**Today** it reads one roadmap every 30 seconds through the main `/mcp`, signed in as the owner with `roadmap:read`. It
types the first available step of the chosen kind, with the guides above it, into the agent once the agent reports that
it is ready. A step whose question is answered comes back before a new one. Nothing holds a step for it, so two runners
MUST NOT serve one roadmap and kind.

**With `take_node`** (the node `subscribe-to-a-tree`) it asks the service instead, and the menu offers folders. The
service relies on this:
- **One running agent for each id.** The runner makes the id, keeps it beside the choices it remembers for the checkout,
  and holds a lock on it while it runs. A second runner in the same checkout takes another id. The id cannot come from
  the sign-in: all runners on one Mac share one, under one client name. A runner started again asks under the same id,
  and gets back what it held.
- **It asks every 30 seconds** for as long as the agent runs, which renews the lease, and at once when the agent gets
  ready.
- **It stops asking for an agent that did not start.** A step typed in three times with no answer means that the agent
  is signed out, or its provider refused it, though it says that it is ready. The lease then frees all it holds, the
  steps that wait on the owner too. The runner asks again once the agent begins to work.
- **`ready` is the agent's own word**, from its status reports. An agent that sends none is never ready.
- **It reads the step itself** with `get_nodes`, its prerequisites too, and the guides with `get_tree`. `take_node`
  answers ids alone.
- **It never switches an agent that is at work.** While the step it handed over is `workable` and has the prerequisites
  it had then, it types nothing. Other prerequisites mean that the agent asked something. If the step is workable again,
  the answer is there, however fast it came, and the runner tells the agent.

The one exception is the reminder. An agent that stops with its step open is reminded once, after 10 minutes in which no
person pressed a key, and is then left alone. This was settled on `catch-a-silent-stop`, and `runner-remind-once` in the
runner's own roadmap builds it.

### §9.1 An agent whose lease has ended

The service cannot stop an agent. What happens depends on why the runner stopped asking:

- **The runner ended.** The agent runs in the runner's terminal and ends with it. Claude Code 2.1.358 and OpenCode did
  when a stand-in for the runner was killed, on 2026-12-30. A program the agent started with `nohup` goes on.
- **All runners stood still together:** a Mac that slept, a network or a service that was down. The leases end, and the
  agents go on. The first runner to ask would find the others' steps free and take them from agents that are at work. So
  an agent takes over nothing until it has asked for 5 minutes, and any silence of 2 minutes starts that count again
  (§4, §5). The count goes by the silence and not by the lease, since leases end some seconds apart and the last of them
  may still run. In 5 minutes awake each runner asks at least four times, even where each request waits out its 30
  seconds. The silence is the shorter of the two, so that a second, short sleep starts the count again. A sleep that
  leaves less than 2 minutes between two requests does not. So several of those right after a long one can use up the 5
  minutes, and a ready agent may then take the step of another whose requests all failed meanwhile. That is rare, and a
  longer count would make every takeover after a wake wait for it.
- **One machine of several was cut off** for longer than the lease, or its runners' sign-in ended. An agent elsewhere
  may then take a step from it, rightly.
- **The agent did not start on its step,** so its runner fell silent (§9). The step's text is typed in all the same, and
  the agent may begin on it after another has taken it.

In the last two cases **nothing stops the first agent**: it can push, merge and complete the step. The same is true
where the owner takes a step back (§3). Once its runner is answered again, a step it handed over is missing from `holds`. The
runner then reads the step. If it is complete, opens a roadmap, is of another kind or is gone, there is nothing left to
do on it, whoever saw to that, and the runner says nothing. Otherwise another agent has it, or its roadmap left the
folder. The runner then says in its status line that the step is no longer the agent's, and tells the agent as soon as
it is ready. §9.3 lowers the harm. Only §8 would refuse the completion.

### §9.2 A question

A question holds one decision. It says what the agent found, gives the choices and names the one it recommends. The
agent links it in front of its step and ends its turn. The owner's answer is written on the question before it is
completed, and the agent reads it there.

**Completed with no answer on it, a question means the recommended choice.** Three limits:
- its last line says so, so the owner sees what completing it means;
- one that names no recommendation is asked again;
- what needs the owner's express yes, such as deleting data, spending money or publishing in their name, needs it in
  writing, and the question says that too. Nobody can tell an empty completion of the owner's from an agent's (§11).

### §9.3 A pull request

A developer agent names the step's id in the title of its pull request, and an agent that did not write the change
reviews it. It then merges the pull request itself, and completes the step once the change is on main, and live where
main is deployed.

Before it starts on a step, and again before it merges, it SHOULD look for another pull request that names the step's
id. That is how it finds what an agent before it left, and an agent that took the step over.

Two agents that hold two steps may still change the same code: that is for git and the review to catch, not for the
service.

## §10 Who did what

An agent works in the owner's account, so a row of `roadmap.activity` names the owner as its actor. Beside the actor it
keeps the name of the connection the edit came through, such as Claude Code's, and none for an edit made in an app. So
the owner can tell an agent's edits from their own. It does not tell two agents of one name apart, and one whose
connection has no name reads *An agent*. Only the owner sees it: anyone else who can read the roadmap reads the row as
one the owner made.

- **How the name gets there.** The `Caller` of packages/service's `crates/mcp` carries it, and roadmap's own `Caller`
  takes it from there. The engine hands a projection the caller's account, the origin and the gesture (`Committed`), and
  no credential. So a call carries a note of the product's own (`CallAdmits::note`), which `Committed` hands back unread.
- **Who is shown it.** `ActivityEvent` decides, by the reader the row is told to. The route never holds a name it must
  not send.
- **What an agent could change unseen.** A step's description and a roadmap's title and guide say what the owner asked
  for and what other agents are told. The feed tells of a change of each, whatever else its row did: a row tells
  every change it holds, or how many there were. So a step added and described again later under one `requestId` tells both.
- **One row, one hand.** The edits of one gesture share a row, and a call's gesture is the `requestId` its agent chose,
  which outlives the receipt that keeps it from being used twice. So an edit joins a row only of the same agent, or of
  the person as the person. Any other stands in a row of its own.
- **What it leaves out.** A mark and a pointer are the person's own, in their overlay, and no deed tells of them. So the
  feed never shows who completed a step. It tells nothing of a step's web links either, nor of a folder and its guide,
  which belongs to no roadmap although agents read it before a roadmap's own.
- **Rows from before.** An edit an agent made before the column was there carries no name, and reads as the owner's.

## §11 Invariants, and what they leave open

- **INV-1** Two agents never hold one step.
- **INV-2** While a step an agent holds is `Workable`, it is handed no other.
- **INV-3** An agent that is not ready is handed nothing new.
- **INV-4** An agent takes no step that another still holds while the other's lease runs, nor before it has asked for 5
  minutes itself, unless it takes the other's place among the 50 (§5). A hold that is over (§3) is none.

They are about who is handed what. **Until §8 is built, no invariant limits what an agent may edit.** It has whatever the
owner's connection opens, and only its rules hold it back. It can:
- read and change every roadmap of the owner's, in any folder, and delete one;
- complete any step, the owner's question and approval among them, and nothing shows that it was not the owner;
- complete a step that another agent holds by now;
- cut the link to a question, which unlocks its own step without an answer;
- reword a step, rename a legend's kinds, or rewrite a roadmap's guide, which other agents then follow, though the feed
  tells the owner that it did (§10);
- rewrite a folder's guide or a step's web links, which no feed tells of;
- call `take_node` itself, if it learns of it. With 50 ids of its own making it keeps new agents out for a day.

With §8, a key's agent would write only in its folder, and only on a step it holds what makes that step complete. It
could still cut a link, reword a step, or give the owner's step its own kind and be handed it.

What the service cannot see:
- **An agent that stands still.** One that waits for a permission, or stopped with its step open, keeps the step for as
  long as its runner lives. The Board shows who holds it (§7).
- **Two runners with one id.** Both are the same agent to the service, and both are handed the same step. The lock of
  §9 covers one machine, and an id is not copied to another.
- **The machine.** What an agent does there, and on GitHub, is for its own permissions and GitHub's to limit.

## §12 What was settled

By the owner:
- **An agent merges its own pull request** (2026-12-30). No approval stands in front of a developer's step.
- **A step is done when its code is on main, and live where main is deployed** (2026-12-30), and the agent marks it.
- **A design closes on the owner's approval** (2026-12-12). The approval stands in front of the designer's step
  (2026-12-22), and once it is complete the agent completes its own.

By how the runner was built, 2026-12-30:
- **While an agent waits on the owner, it takes another step.** The waiting one stays its own and comes back first.

By an agent for the owner, on the node `approve-the-design`, 2026-12-30. The owner has not ruled on these and can change
them:
- **The service knows an agent by its runner** (§5 to §7). A key of the agent's own (§8) is put off, not dropped, since
  only the owner can take back the rulings it serves. It is time for it when an agent does what §11 lists, when somebody
  else's agent is to work here, or when the owner asks.
- **A question completed with no answer means the recommended choice**, with the limits of §9.2.

## §13 Rulings

The owner's stand in three places: those of 2026-12-12 and 2026-12-22 on the nodes `decide-how-agents-run` and
`scope-an-agent-to-a-folder`, that of 2026-12-24 in [agents-gateway.md](agents-gateway.md) §7, and those of 2026-12-30 in
the tree's guide. These are the design's own:

- **R-1 One new tool, `take_node`.** `complete_node` and `ask_question` would repeat what the tree already says, and a
  tool to register an agent what its runner's request says.
- **R-2 Claims by constraint and version, never skip-locked.** Whether a step is ready is computed from the tree, so
  there is no stored queue to select from.
- **R-3 A pointer's lock does not count.** Its steps may disagree, and may sit in folders the agent does not serve.
- **R-4 No tool to give a step back.** The tree already says each reason to stop.
- **R-5 An agent's key is marked as one, and opens only what its row says** (§8). A plain roadmap key would reach the
  whole account whenever its row was missing or named another key, and the service could not tell it from an
  account-wide one: both answer the same three grants.
- **R-6 One lease for each agent, not for each step.** A step that waits days on the owner stays with its agent for as
  long as the runner lives.
- **R-7 Five minutes before a takeover.** Without it, a Mac that wakes from sleep would let its own runners take each
  other's steps. A longer lease would not help, since a sleep may last longer than any lease.
- **R-8 `take_node` answers ids, and the runner reads the rest.** The tree has one way to be read, and an answer that
  repeated it could disagree with it.
