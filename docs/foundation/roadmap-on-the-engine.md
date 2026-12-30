# Roadmap on the sync engine

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
definitions (`D-n`), invariants (`INV-n`), engine changes (`E-n`) and rulings (`R-n`) are numbered
so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Approved by the owner on 2026-11-17. In production roadmap syncs through the
[sync engine](engine.md), beside gym and journal: the registry is pinned
(`packages/api-contract/roadmap/sync/roadmap.registry.json`), the
engine's JavaScript reference model server carries its rules ([engine](engine.md) Appendix A.1),
[the roadmap service](roadmap-service.md) binds roadmap and serves its scopes, and the web's room
reads the device's copy (§8.4). Production's roadmaps are in the engine, adopted by §8.1's rules. No change of a
roadmap travels any other way (P-1): of roadmap's own sync the web keeps nothing (§8.2), and its old tables, routes
and socket are gone from the server. The build order lives in the Roadmap on the engine roadmap tree, which the dogfood
tree (`t_9362d9bc883e0a1e`) opens from the node `roadmap-on-the-engine`.

**Scope:** Roadmap's move onto the sync engine and the [domain kit](domain-kit.md): the registry,
the rules every surface shares, what the engine and the kit must gain first, the server's side, the
move of production's roadmaps, the web's move, and what retired.

**Out of scope:** The iPhone's Roadmap room ([Roadmap on iOS](roadmap-ios.md)), which is built on
what this document specifies. [Roadmap Coach](roadmap-coach.md). The Graph's renderer and layout,
which do not change. Android, which carries no roadmap.

**Depends on:** the sync engine and the domain kit as built.

## §1 Principles

- **P-1 One sync.** Roadmap's records are records of the sync engine, and the engine alone carries a
  change between devices and the server: roadmap has no socket, no server room and no synced store of its own.
  (R-1)
- **P-2 The device's copy is the roadmap.** Every surface reads and changes a roadmap in its replica
  and syncs. A roadmap opens from the device's copy, and works with no connection.
- **P-3 One set of rules.** What a gesture writes, what it refuses and what a reader derives are
  pure functions on the domain kit, in JavaScript and in Swift, held together by shared vectors
  (§10). Where the server derives the same thing, the same vectors hold it.
- **P-4 A person's change is never refused for what happened elsewhere.** A change made without
  knowing of another device's change lands. An odd result is the accepted price. (R-2)
- **P-5 The backend is called only for what is the server's by nature:** an account, a link a
  stranger opens, a model call, a mail it sends, a copy made of another person's roadmap, and what
  an outside assistant writes.
- **P-6 Nothing the server holds is lost in the move.** Every roadmap, mark and workspace of an account arrives in the
  engine. (R-5) What only a browser held does not (§8.2).

## §2 Vocabulary

*Scope*, *record*, *intent*, *gesture*, *hold*, *notice*, *command* and *replica* mean what the
[sync engine](engine.md) §1 defines; *entity*, *action*, *rule* and *draft* what the
[domain kit](domain-kit.md) defines. *Step* is the product's word for a `node` record, and *link*
for an `edge` record.

- **D-1 Root, subtree, branch.** A *subtree* is a roadmap a step owns. A *root* is a roadmap no
  step owns. A root's *branch* is the root and every subtree under it.
- **D-2 Pointer.** A step's reference to another roadmap of the same owner, a root or a subtree,
  which the step *opens*. A roadmap has one home, the step that owns it or none (D-1), and its home
  alone decides where it sits, who may read it and when it stands; any number of its owner's steps,
  in one roadmap or several, may open it.
- **D-3 Standing.** A subtree stands while its root stands and every step that owns a roadmap on
  its path is present.
- **D-4 Present, absent.** A step is present while its record is alive and absent otherwise.
- **D-5 Followed.** What a step comes after, as it is read (§5): its links from present steps, and,
  through each absent step it links from, what that step followed.

## §3 What the engine and the kit gain first

Roadmap needs of the engine what gym and journal never did. Each is a change to the engine's own
document, its four implementations and its corpus, made before the registry is bound.

- **E-1 A write into another scope of the same owner.** A type's check, a command and a
  consequence MAY write records of another live scope that the intent's owner owns. Admission locks
  those scopes after the intent's own, in key order, and each takes its own sequence number, digest
  and frames. Every admission door holds the owner's admission gate through publication.
- **E-2 Ids that are not ASCII.** A type MAY declare its ids by a domain, valid UTF-8 without NUL
  up to a stated number of code points, in place of a pattern. Every key built from such an id
  takes the domain with it.
- **E-3 A reader's own overlay.** Subscribing a tree a bound replica can read also subscribes that
  account's overlay of it, so a reader's own marks stay in view once the server has them.
- **E-4 The server's door in a tree.** A server-origin intent MAY be built in a tree scope and an
  overlay scope, reading the scope under its lock, as it can in a product scope today.
- **E-6 The composition.** The server's build, both schema generators, the three model servers and
  the deploy's version check take a third registry, and Android's client leaves roadmap's scopes
  alone.
- **E-7 Predictions and receipts across scopes.** A command MAY predict records in every scope it
  changes. Each prediction remains only until its own scope covers the command's accepted sequence.
  An opted-in command returns the accepted versions of its changed slots and the before/after scope
  and row sequences, without values. These receipts support conditional Undo and survive retries
  unchanged; they describe the caller's own effects, never another reader's private overlay.
- **E-8 Typed references inside values.** A registry MAY declare literal object paths to record
  identities and the scope each names. Dependency tracking and ID remapping use those declarations,
  so a queued descendant's `parent.tree` follows a redirected subtree ID and a command's `step`
  names a node in its declared tree. Unannotated JSON and text stay untouched; references do not
  grant access or authorize effects in another scope.

And of the domain kit:

- **K-1 Entities outside a product scope.** An entity MAY live in a tree scope or an overlay
  scope, taking its scope from the action that writes it.
- **K-2 A gesture over several scopes.** A plan MAY write more than one scope. The runner commits
  one intent a scope, in a stated order, as one act of the person's: one hold and one Undo cover
  all of them.
- **K-3 Undo of an act.** Except for a released roadmap deletion, the kit offers an action that
  writes back each field's earlier value under a new stamp, leaves alone a field written since,
  and says whether anything was taken back (§5).

## §4 The registry

Product `roadmap`, surfaces web and iOS, primary type `tree`. `chars` and `bytes` are the engine's
units (D-9).

| Type | Scope | Identity | Life | Fields | Cap |
|---|---|---|---|---|---|
| `tree` | self/roadmap | minted global `^t_[0-9a-f]{16}$`, governs `tree:<id>` | terminal, keep | `parent` const server `{tree, step}`, null for a root; `tree` names a tree of self/roadmap and `step` a node of `tree/<tree>` (E-8); `folder` lww nullable `ref<folder>`, null for none | — |
| `folder` | self/roadmap | minted in its scope `^f_[0-9a-f]{16}$` | terminal, keep | lww: `name` 1–200 chars, `guide` ≤5,000 chars | 200 |
| `meta` | tree/T | singleton | — | `title` lww ≤200 chars; `guide` lww ≤5,000 chars; `guideInherited` server; `visibility` lww ∈ {private, public}, a root's only; `reach` lww server ∈ {private, public}, which `opens` at {public}; `root` const server `ref<tree>`; `parent` const server `{tree, step}` as `tree.parent`, null for a root; `depth` const server 0–`MAX_DEPTH`; `forkedFrom` const server | — |
| `node` | tree/T | derived, ids by domain (E-2) ≤128 chars, fallback `step` | revivable, keep | lww: `label` ≤200 chars, `icon` ≤64 chars, `color`, `ord`, `status` nullable ∈ {none, complete}, `description` ≤16,000 chars, `links` (at most 32 of {url ≤2,048 chars, label ≤200 chars}); `branch` lww server nullable `ref<tree>` | 10,000 |
| `edge` | tree/T | keyed `[from, to]` (`ref<node>` each) | yes, keep | — | 20,000 |
| `kind` | tree/T | derived, ids by domain ≤128 chars, fallback `kind`; genesis `build`, `learn`, `milestone` | revivable, keep | lww: `hue`, `label` ≤24 chars, `description` ≤80 chars, `ord` | 6 |
| `progress` | self/overlay/T | keyed (`ref<node>`) | none | `mark` lww `{status: complete\|none, outOfOrder: bool}` | — |
| `pointer` | self/overlay/T | keyed (`ref<node>`) | yes, keep | `opens` lww `ref<tree>` | — |
| `subtask` | self/overlay/T | minted | yes | `step` const `ref<node>`; lww: `label` ≤200 chars, `done`, `ord` | 20,000 |
| `stepLink` | self/overlay/T | minted | yes | `step` const `ref<node>`; lww: `url` ≤2,048 chars, `title` ≤200 chars, `ord` | 20,000 |
| `stepNote` | self/overlay/T | keyed (`ref<node>`) | none | `text` text ≤16,000 chars | — |

Roadmap Coach's records join this registry as [Roadmap Coach](roadmap-coach.md) §9 lists them.

- **Ids.** A step or kind that exists keeps its id, so no address changes. A device mints a new
  step's or kind's id at random, so two devices that add the same title with no connection never
  collide. The server derives an id from a label (D-26) only for what it builds itself.
- **Order.** `ord` is a fractional key. The product compares it among the steps of one trunk
  parent, and among a roadmap's kinds, and places a moved step by the sibling above it; it is the
  product's order, not one of the engine's order lists. Every create of a step or a kind writes its
  `ord`, so a first move has an earlier value for Undo to write back.
- **A pointer and the workspace are the owner's.** `pointer`, `subtask`, `stepLink` and `stepNote`
  are admitted only in the overlay of the roadmap's owner; in any other overlay the binding refuses
  them `forbidden`. A reader therefore never receives a pointer, and has no workspace; a reader's
  overlay holds their marks alone. (R-3)
- **A subtree is said in the roadmap that holds its step:** `node.branch` names it, so a reader can
  go in. Its `meta` says where it sits, so a reader can come back: `root`, `parent` and `depth`. A
  root's `root` is unset and reads as its own id. A subtree's name is its owning step's label; its
  own `title` is not read.
- **A root's visibility is the owner's field,** written under the gesture's stamp like any field, so
  of two devices' choices the newer stands whenever it arrives, and an older "public" never undoes a
  newer "private". A visibility written on a subtree is refused `not-a-root`.
- **`reach` decides who may read.** It is the root's `visibility` while the subtree stands (D-3),
  and `private` otherwise. A root's `reach` is its `visibility`, and `private` while the root is
  closed, as one that a report named may be ([roadmap-service.md](roadmap-service.md) §8.5).
- **A kind's hue** is checked where a kind is made or changed. Where two present kinds still wear
  one hue, because two devices chose it at once, the one born first is that hue's kind, and
  diagnostics report the other.
- `guideInherited` is cleared by the server when the owner writes the guide.
- The list of a person's roadmaps is their own `tree` records. A.1's `track` is not built.
- What folders read as, and which names are one, is [roadmap-service.md](roadmap-service.md) §5.5, on every device as on
  the service.
- The registry is roadmap's own (`packages/api-contract/roadmap/sync/roadmap.registry.json`), which its service serves
  ([roadmap-service.md](roadmap-service.md) §6.1).

**Commands**

- `roadmap.createSubtree {tree, root, step, subtree}` in `self/roadmap`; `tree`, `root` and `step`
  are typed references and `subtree` a proposed id (E-8). It creates the `tree` record with its
  `parent`, the subtree's `meta` and its genesis kinds, and writes `node.branch` (E-1), reviving
  the step when it was deleted elsewhere (INV-1). A retry, or another device's subtree on the same
  step, answers the subtree the step already owns. It refuses a step that opens a roadmap, and a
  depth past `MAX_DEPTH`. A device predicts it, so a subtree is made with no connection.
- `roadmap.recolourKind {kind, hue}` in `tree/<T>`. It writes the kind's hue and the colour of
  every step that wears it, present or not. It revives the kind when it was deleted elsewhere, and
  no step.

Each scope kind has the engine's capture command and restore command (K-3), and Undo runs these
product inverses, each all or nothing on the evidence the engine builds from the act's receipts:

- `roadmap.undoCreateRoadmap {input: {tree}}` kills a root while its record, its tree scope and
  its owner's overlay of it are as the creation left them, and no step its death would delete
  points at it.
- `roadmap.undoCreateSubtree {input: {tree, step, subtree}}` and `roadmap.redoCreateSubtree
  {input: {tree, root, step, subtree}}` (R-8, §5).

**Consequences** (E-1)

- A change of a root's `visibility`, by the owner or by an Undo, writes its `reach` and the
  `reach` of every subtree of its branch: the visibility where it stands, `private` elsewhere.
- A step's death that ends a subtree's standing writes `reach` `private` on every subtree under it,
  and the step's revival writes it back.
- A roadmap's death, a root's or a subtree's, kills every subtree under it, and the Roadmap Coach
  conversations and proposals about each ([Roadmap Coach](roadmap-coach.md) §9). It also deletes each
  present step of the owner's roadmaps that stay alive, standing or hidden, whose pointer opened one
  of those that die, except a step that owns a subtree, whose subtree is read before its pointer. A step
  inside the dying branch dies with it. Only a person's delete and the server door's kill delete
  such steps: an Undo of a creation waits while one points into what it would kill (§5).

## §5 Gestures and reading

Every gesture is an action on the domain kit, the same in each language.

- **Create a roadmap** commits the `tree` record, then one intent in its tree scope with the title,
  its kinds and the first steps: the genesis kinds, or a legend of its own (a pasted plan's or a
  quest's) in which no two kinds wear one hue. The second is dropped if the first is refused.
- **Create a step** writes the step and one link from each prerequisite, in one intent. A
  prerequisite deleted elsewhere is linked all the same.
- **Any change to a step or a kind** carries the record's life as alive, under the gesture's stamp,
  so it is admitted whether or not the record was deleted elsewhere. Where the record is still dead
  once it has joined, the server revives it. So a step a person changed is present, whichever of
  the change and the delete was made first. (P-4) A device knows a step or kind as deleted by its
  record, dead while its own delete has not settled, or, once a delete has reached it, by the
  record's spent id alone: the engine keeps nothing else of it (engine §7.5). A change to a record
  the device knows only so revives it with the fields the change names, and the server's revival
  keeps the others. Making a subtree on a step and recolouring a kind the device knows as deleted
  revive it by an ordinary revive in the same act, ahead of the command; the command itself
  revives one deleted where the device did not know. A step or kind the device never knew is
  refused as gone.
- **Delete a step** is held, and writes the step's death and nothing else. Its links stay, unread
  while it is absent, and return with it. Undo, before release or after, is the step's revival.
- **What a step follows is read through absent steps** (D-5). So a step that followed a deleted
  step follows what that step followed, with nothing written, on every device and on the server
  alike. Removing a followed link that is read through an absent step retires the link from that
  step.
- **Delete a roadmap** is held, and writes the `tree` record's death and the death of each Coach
  conversation and proposal about it or a subtree under it. The server does the rest (§4): the
  subtrees under it, and each step elsewhere whose pointer opens one of them. Undo cancels it only
  during its 9-second hold; after the hold ends the deletion is permanent.
- **Make, rename and re-guide a folder** write the folder's record; a new folder may take one root in the same act, and a
  new roadmap may be born in a folder. With twins, a name is written on each of them, so they stay one folder, and a
  guide on the eldest, the one read. A device refuses a name another alive folder holds (`folder.name.taken`), its own
  twins left out. Undo is the engine's restore: of a new folder its death while nothing has changed it since, of a name
  or a guide the field's earlier value on each record written.
- **File a roadmap** writes its root's `folder`, or null to take it out of the one it is in. A subtree is refused
  (`not-a-root`), and so is a folder the device knows as deleted or never knew, as gone. The `tree` record governs its
  roadmap, so no restore writes its `folder` back: the gesture answers the folder the roadmap was read in, and its Undo
  files it back there.
- **Delete a folder** is held, in one act with exactly the roadmaps the list shows in it: the folder's death with its
  twins' and, for each of those roots, exactly what deleting that roadmap writes. A root the list does not show there
  stays and reads as in no folder. **Ungroup a folder** is held the same way and writes only the deaths of the folder and
  its twins. Undo cancels either only during its 9-second hold.
- **Settle twins** is one act over every group of twins: it files into the eldest each root filed in a younger twin,
  gives the eldest the guide of the first-born younger twin that has one where its own is empty, and writes each younger
  twin's death. Two devices that settle at once write the same values. A folder's death is held, and the kit holds a
  whole act with any held part, so the filings wait the same 9 seconds; the act opts into no Undo. A device runs it as it
  lists the person's roadmaps, once it has read the whole list.
- **Complete and Reset** write the step's `progress` mark. A step that owns a subtree, or whose
  pointer opens a standing roadmap, a root or a subtree, is complete exactly when that roadmap is,
  so the roadmap blocks every step that follows any step that opens it: a mark on it is kept and not
  read. A step whose pointer opens nothing standing reads the mark it holds. On a device
  neither takes a new one: the domain refuses to mark or reset a step that owns a subtree or holds
  a pointer, whatever the pointer opens, and no room offers it. The server's REST and MCP doors
  still let the owner mark a step whose pointer opens nothing standing, which only a race with the
  roadmap's removal leaves standing, and `get_diagnostics` lists it in `danglingPointers`.
- **Import and paste** commit intents of at most `IMPORT_CHUNK` records and half the engine's push
  limit each, prerequisites before what follows them. One Undo takes back every chunk.
- **Limits are checked where the gesture is made:** the caps and bounds of §4, a cycle among what
  steps follow, a hue another kind wears. A gesture that would break one is refused there, before
  anything is written. The server refuses none of the three for structure: a loop two devices
  close between them lands, is read without harm, and is reported by diagnostics, as today.
- **Undo** of an act is the kit's (K-3). A surface keeps its own stack of acts for its keyboard's
  Undo and Redo. A roadmap deletion leaves that stack when its hold ends and cannot be restored.
  What a client writes, the engine's restore commands write back; what the server writes, a
  product inverse does (§4). Undo of a visibility change is the restore of that field, and the
  server writes the branch's reach back. Undo creating a roadmap deletes it while nothing has
  changed in it since and no step elsewhere points at it: an Undo never deletes a step elsewhere,
  so while one does it changes nothing. A product inverse draws nothing on the device until the server answers it:
  with no connection, such an Undo waits, and the roadmap or subtree stays as it is until then.
  Undo of a kind's delete, or of a present kind's recolour, brings the kind back onto a hue, so it is checked where it is
  asked as a kind made or changed is: while another present kind wears that hue it is refused before anything is
  written, as is the Undo of its Redo. The server refuses no such Undo.
- **Undo creating a subtree** conditionally clears its step's `branch` and deletes the created
  subtree together, only while both the connection and subtree contents remain unchanged since
  creation, the owner's marks and workspace in it included, and no step points at the subtree, its
  own step included, whose pointer would be read once its `branch` clears. Otherwise it changes
  neither. Redo
  creates a new subtree under a fresh id and connects it while the step's `branch` is still the
  one Undo cleared; it never revives the deleted subtree. (R-8)
- **Hidden.** A subtree that does not stand is hidden on every device, the owner's included: it is
  in no list, no count and no address.
- **A reader** subscribes a readable roadmap when a person opens its link, signed in or not, and a
  subtree as the person goes in, and drops both on leaving. A signed-in reader's marks are their
  own overlay (E-3). A browser that keeps nothing is not supported ([the web as a device](web-device-parity.md)
  §7).
- **Dates.** The date a completion shows is the time the server received the mark. A mark the
  server has not received shows the device's time.
- **Signed out**, a roadmap a person makes lives in the device's `anon` replica. At sign-in the
  engine's lineage rule decides: added without asking to an account that holds no roadmaps, and
  otherwise by the person's Add or Discard. At sign-out it asks Keep or Discard for what is unsent.
  Nothing is adopted or wiped without asking. A Discard covers exactly the
  work its question names or counts (engine §7.10). Where the work holds no conversation, the sign-in
  question names every roadmap the signed-out work changes: the browser's own by name, and another's
  by its changes ("{roadmap} · N changes"), each by the name the browser showed it signed out and
  never by one another account's replica holds. Where the work holds [Roadmap
  Coach](roadmap-coach.md)'s conversations, it names none: it counts, in one sentence, the device's own
  roadmaps, its conversations that still stand and, on the web, the changes to another's roadmaps, and
  its Discard asks again in the same count (Roadmap Coach 10.4 on the web, Roadmap · iOS 10.7 on the
  iPhone). Either way its Discard takes all of the work.
  Conversations and proposals are records of that work, so one answer takes them with the roadmaps
  they name, which keep their ids. A roadmap or a conversation made
  and deleted signed out stays deleted either way and goes uncounted, and work that changes no roadmap
  of the browser's own is added without asking, its conversations with it.
  The sign-out question names the roadmaps the replica's unsent changes are to, each with its changes. Work a question
  did not name is never discarded.

Other gestures are one intent per record.

## §6 Landing

What a device tells a person when a change of theirs met one made elsewhere.

- **A step that follows something else than the person linked.** When a device's own new step or
  new link turns out to follow through a step deleted before the link landed, the person is told
  once, where the step is listed and on its page. The device notes its own new steps and links in a
  device row when it makes them, with the name of each step it links from, since it keeps nothing
  of a step once another device's delete has reached it, and clears from the note what it has said.
  A line is said of a link the device noted, alone or into a new step it noted, only when the
  server took the delete of the step the link comes from before it took the link: the `seq` of
  that step's spent id (engine §2.5) is below the `seq` of the link's row as the device pulled it.
  A delete the server took after the link met nothing of the person's, and is never said, whether
  the note is written before the delete reaches the device or after; nor is a delete the device
  knows no `seq` of, its own among them until the server sends it back. A link whose write has not
  landed, its row as pulled not yet holding every write of the device's own, says nothing until it
  lands. Each write of the note lets go of every entry whose write has landed and that says
  nothing, with the name its link kept: once a write has landed the device holds every delete the
  server took before it, so such an entry could never say more. A roadmap's note goes when the
  roadmap is deleted, an Undo within the hold leaving it gone, and when the device finds the
  roadmap gone from the person's list; signing out, Keep or Discard, takes every note. A line whose
  removed step the note holds no name of is not said.
- **A step that came back.** When a device's own change found the step absent on the device and
  so revived it, the person is told once; the device notes it as it notes a new step. A revival
  the device never saw, of a step it still held present when the change was made, is not told.
- **What still cannot land:** a change to a roadmap deleted on another device; one that would pass
  a cap another device filled first; one made after write access ended; a note whose two versions,
  merged, pass its bound. The engine keeps each as a notice with its content. The product lists
  them in one place with the reason, and the person may copy what they hold or discard them.
  Nothing else is ever shown as refused. (R-2)

- **INV-1.** No gesture of a person's on a step is refused because the step, or a step it links,
  was deleted on another device.
- **INV-2.** What a step follows is a pure function of the records, the same on every device and
  on the server.
- **INV-3.** No screen offers Retry or Discard for a change, except in the one list §6 names.

## §7 The server

- **The binding.** The roadmap service (`services/roadmap/crates/binding`) binds the registry's types, commands and
  consequences to roadmap's tables, with the bounds and caps of §4.
- **The door.** Every server write for a person goes through one door that admits server-origin
  intents (E-4): MCP's write tools, the fork of a roadmap, and the fork at sign-up. Each MCP write tool takes an optional `requestId`, so
  a retried call writes once.
- **MCP keeps its meanings.** `delete_node` deletes a step, with `prune`, the `branches` it must
  confirm and the caller's own marks cleared, as today. `import_subgraph` and `change_edges` land a
  loop and name it in their answer, as today. `expectedSeq` is the tree scope's sequence number,
  which continues from the roadmap's present one (§8.1). Reads derive what a step follows by D-5.
- **Fork is the server's.** It copies the branch of a readable roadmap into the caller's account
  under new ids and new stamps, so a step's created time is when it joined the copy. `status` is
  cleared, the guide is marked inherited when it was another person's, and pointers are copied only
  into the owner's own fork: one at a roadmap of the forked branch opens that roadmap's copy, any other
  opens what it opened. A device forks with a connection and receives the copy by sync. A fork sent with a
  request key is one fork however often it is sent: its copies take ids derived from the caller, the key and the
  source, and a resend completes the writes the first left undone and answers the same copy. The fork at sign-up
  takes its key from the sign-up. A root stands only once its tree scope holds its `meta`, which a fork writes last: a
  fork cut short — like a creation cut short — is listed, counted and opened nowhere until its resend finishes it.
- **The activity feed** keeps `tree_ops`. The binding writes one row for each gesture that leaves a
  deed, with who made it.
- **Other read models** are fed from the typed tables: the gallery and the share page; the owner's
  progress shown to readers, which also answers what each subtree has come to. None answers admission.
- **Account emptiness and erasure** are asked of the service, which answers for all it holds.
- **The public demo** is owned by a house account and never rewritten by a deploy.
- **No presence and no remote cursors.** (R-6)

**Routes**

| Route | After the move |
|---|---|
| `/v1/sync` | every read of a roadmap's records and every change a device makes |
| `POST /v1/trees/{id}/fork` | stays, through the door |
| `GET /v1/trees/{id}/activity`, `GET /v1/trees/{id}/progress` | stay as reads |
| The share page, the gallery | stay |
| `GET /v1/trees`, `GET /v1/trees/{id}`, `GET /v1/trees/{id}/guides`, `GET /v1/trees/{id}/diagnostics` | gone: a device computes each from its copy |
| `POST /v1/trees`, `PATCH /v1/trees/{id}`, `DELETE /v1/trees/{id}`, `PUT /v1/trees/{tree}/steps/{step}/subtree` | gone; MCP reaches the same acts through the door |
| `/v1/socket` | gone |

## §8 The move

### §8.1 Production's roadmaps

Production's roadmaps moved in one planned cutover with a verified backup (R-5). The rules below turn roadmap's own
tables into the engine's records. [The adoption](https://github.com/neigrok/windmill-monorepo/blob/1780c92501de2a3894fee2aed021d0cc191c5d23/backend/products/roadmap/adoption/README.md) that did it is gone from the
server; the records reach the service by [its copy](roadmap-service.md#9-the-copy).

- Roadmap's tables take the engine's envelope: scope, `seq`, `rc`, `ru`, `born`, life and a stamp
  for each field.
- **Stamps.** A stamp roadmap holds is kept where it is a stamp as the engine writes one: D-1, and no
  more than `MAX_SKEW_MS` past the move's start. Any other, malformed or later, takes the lowest
  server stamp, `0:0:srv`, so nothing made later loses to it.
- An unset register stays unset while it holds its field's default. One holding another value, as
  the title every roadmap was created with, takes the lowest server stamp; so do a root's
  `visibility` and a true `guideInherited`, which the old tables hold with no stamp, every register the move
  computes (`reach`, `root`, `parent`, `depth`, `forkedFrom`, `branch`), and each `tree` record's
  born and life.
- **Life.** A step, link or kind is alive when its add stamp is set and not older than its remove
  stamp, and dead when the remove stamp is the newer, decided on the two as the old server read
  them, a future one included, so each keeps the life the old server read; only then is a stamp
  replaced. Its life's stamp is the greater of the two as kept or replaced, and it is born at its add
  stamp, or at the lowest server stamp where only the remove stamp is set. Every life stamp is
  counted by what became of it. A row with neither set is not adopted.
- **Sequence.** Each tree scope's `seq` continues above the roadmap's present head and its activity's
  last `seq`, so the activity feed's cursor and MCP's `expectedSeq` stay in order.
  `tree_ops` is kept as it is.
- **Times.** A mark's `rc` and `ru` are its recorded time. A step's, link's and kind's `rc` is its
  add stamp's time, and `ru` its newest stamp's; a pointer's are both its stamp's. Each is kept
  between the roadmap's own creation and last change.
- An empty or malformed `ord` becomes a key in its place in the old server's order, `(ord, created, id)` over
  the whole roadmap. A kind's `rank` becomes an `ord`, `a0`, `a1`, … by `(rank, id)`, under the
  rank's stamp, or the lowest server stamp where the rank holds none.
- A step's `status` keeps `none` and `complete`; `active` and `inProgress` become `none`, as the old
  server read them, and so does a mark's. Every other value is counted and stops the move.
- Every value is stored as the old server read it: a colour or hue it does not know as terracotta,
  a link as its lenient reading of it. Each such value is counted. The adoption reads an old root's
  visibility `unlisted` as private, as the old server did; production holds no `unlisted` roadmap.
- A pointer moves from its step to a `pointer` record in its owner's overlay; a cleared one becomes
  none. A subtree's place becomes `tree.parent`, `meta.root`, `meta.parent`, `meta.depth` and
  `node.branch`, and every `reach` is computed.
- A roadmap stored only as a whole document is unfolded into rows first, by the old server's reading of it
  (`PgAdoption`), each stamp's text kept for the rules above; the time each roadmap last changed is kept as it was
  before the move. A step or kind in it repeating an id stops the move.
- Marks move to their owners' overlays, a row each, a cleared `none` among them.
- **What is not adopted,** each counted: a step, link, kind or mark of a roadmap no row
  holds; a mark whose owner is no account; a link to or from an id no adopted step holds, and a link
  from a step to itself; the rows of a deleted roadmap and of every roadmap under it, whose `tree`
  record is adopted dead and without fields, so its id is spent, its tree scope dead since the
  deletion. A roadmap with no owner goes to the house account, and the move stops on any other it was
  not told to expect.
- **The move also stops,** writing nothing, on any value it would write outside its field's domain, as
  admission holds a write (past a bound, or a reference outside its type's pattern), counted by field;
  on a roadmap id outside `tree`'s pattern, a
  step, kind or marked step id outside its domain, a subtree whose place does not follow from its
  parent's (no parent row, a loop, another root, depth or owner, past `MAX_DEPTH`, no owning step
  row), a root that names another root or a depth, a visibility outside the three, a whole document
  the old server's reading refuses, and a scope the engine already holds for a roadmap the move would
  create. The demo seeder prints each stop as a count (`stop.*`).

### §8.2 What a browser holds

Nothing an earlier bundle kept is carried over. The web's store of roadmap starts empty and pulls the account's roadmaps
([roadmap-service.md](roadmap-service.md) §10); a change a browser never sent, and a roadmap made signed out and never added
to an account, are lost (§11 there). As a page starts it deletes what earlier bundles left: the `windmill-sync` database with roadmap's own
sync, the store all products shared (`wm-sync`), and the device index, workspaces, marks and notes roadmap kept in
`localStorage` (`web/src/shell/oldStores.js`). The last place, the view, the legend and the ledgers of what the person saw
stay, since the room reads them still.

### §8.3 Old bundles

- An old bundle's roadmap room, from the release production served before the cutover on, knows what a retired build
  is told: it saves what it holds and reloads.
- No server answers `/v1/socket` or the routes §7's table retires: each is a `404`, as any path no one serves.
- A tab older than that release stays offline and keeps what it writes in the old store, which the
  next load of the new bundle deletes unread (§8.2).

### §8.4 The web

- The roadmap room reads through views of the replica and writes through the domain's actions. The
  Graph, the Board, the step page, the layout and the scene keep their own code.
- A roadmap opens from the device's copy; the network is not waited on. The line that says Saving,
  Saved and Offline stays, read from the engine.
- Export reads the replica.
- The web holds no roadmap sync of its own, and reads none of the old sync's stores (§8.2).
- The room draws no presence, none of flow 43's refused-change states and no Restore offer for a hidden link; what it
  draws in their place is built from §9's boards.

## §9 What a person sees

What changes is built only from boards marked ✅ Ready for dev:

- the quiet line for a step that came back and for one that follows something else;
- the one place that lists what could not land;
- sign-in's Add or Discard and sign-out's Keep or Discard for roadmaps;
- a roadmap's delete held with Undo;
- the activity feed with one line an act;
- the web without presence, and without the refused-change states of flow 43.

## §10 Testing

- **Vectors.** `packages/api-contract/roadmap/domain/` holds the rules, the actions of §5, what a
  device tells by §6, and the reads: what a step follows through absent steps, its state, what it
  owes and unlocks, what an opened roadmap comes to, standing, the guides above a roadmap, the
  Board's groups and order, what a delete, a Reset, an attach or a new link would do, the legend and a hue two kinds wear,
  search, sort and filter, folders and their twins, and diagnostics. JavaScript and Swift run every file, the server runs the reads it shares, and a rule lands as a
  vector first.
- **The engine's corpus** gains E-1 to E-4 on its test product, and roadmap's commands and
  consequences. All four implementations run it.
- **Size.** Before the registry is fixed, the engine is measured on the server and on each client:
  one roadmap of 10,000 steps and 20,000 links; an account of several hundred roadmaps and
  subtrees; and a signed-out roadmap held wholly as unsent entries. For each: first pull, opening
  from the device's copy, one gesture, and sign-in. A budget it misses is fixed in the engine first.

## §11 Observability

- The server logs one line a write on every door, as it does for gym, and reports unexpected
  failures to Sentry under static names.
- Clients emit an event when a change of theirs landed by §6's rules and when one cannot land, with
  the rule or the refusal's code and no text of the person's.
- The browser reports an old store it could not delete.

## §12 What retired

- The backend's rooms, the roadmap socket, presence and the routes §7's table retires, which answer 410 (§8.3). The
  lattice stays as the domain the door plans an edit in (`TreeRoom`, built from a tree scope's rows); the old tables
  and their land-sequence columns stay, served by nothing, read by the demo seeder and cleared by an account's erasure.
- The web's roadmap sync and its stores (§8.2).
- The graph sync document and `backend/test/golden`.

## §13 Values

| Name | Value | Whose |
|---|---|---|
| Caps and bounds | as §4 states them, which are today's | the registry's |
| `MAX_DEPTH` | 8 subtrees deep, as today | the registry's |
| `IMPORT_CHUNK` | 500 records an intent | the domain's |
| Hold on a delete | 9 s, as today | the product's |

## §14 Rulings

| | Question | Ruling |
|---|---|---|
| R-1 | Roadmap's sync | Roadmap moves onto the shared sync engine, on the web and the backend, and the iPhone's room is built on it. This replaces the iPhone design's ruling of a Swift client for roadmap's own sync. (2026-11-17) |
| R-2 | A change that meets a change made elsewhere | It is never refused, on any surface: a changed step comes back, and a step follows past a deleted one. Limits are checked on the device before a change is made. (2026-11-17) |
| R-3 | A step's workspace | It syncs across the owner's devices as private records. (2026-11-17) |
| R-4 | Nested roadmaps and guides on the iPhone | Full parity with the web in the first version. (2026-11-17) |
| R-5 | How the data moves | One planned cutover with a short maintenance window and a verified backup. What browsers hold is carried over at their next load. (2026-11-17) That last part was replaced on 2026-12-23: a browser's store starts empty ([roadmap-service.md](roadmap-service.md) §10) |
| R-6 | Presence and remote cursors | They end with the move. (2026-11-17) |
| R-7 | Undo after a roadmap's delete window | A roadmap deletion is permanent once its 9-second hold ends. Undo is available only during that hold. (2026-11-17) |
| R-8 | Undo creating a subtree | The connection is reversible: `node.branch` is nullable server LWW. Undo clears it and deletes the created subtree together only while the connection and subtree contents remain unchanged and no step of another roadmap opens the subtree or a subtree under it. Redo creates a fresh subtree. Approved by the owner on 2026-11-17. |
