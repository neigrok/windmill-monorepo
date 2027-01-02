# Windmill roadmap service — architecture

Roadmap's backend. Specification:
[roadmap-service.md](../../docs/foundation/roadmap-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule.

## What exists

The workspace and its crates: `binding`, `storage`, `actions`, `mcp`, `rest`, and `server`, the composition root, which
serves the sync doors and, to the agents' gateway, MCP. What roadmap is, its records, rules, plans and reads, is
[`product_roadmap`](../../packages/products/ARCHITECTURE.md#product_roadmap) in `packages/products`, which "the domain"
means here. Its repository ports are what `storage` implements.

### `binding`

Roadmap on the library's rails (roadmap-service.md §6.2), depending on `product_roadmap`, `sync_core` and
`sync_server` alone.

- **Codec** (`codec.rs`): `RecordCodec`, the one place that knows both shapes. It decodes the engine's rows into
  domain records, naming the row and field of a value it cannot read (`CodecError`), and encodes the domain's
  `Changes` into `ServerDelta`s. `RoadmapType` lists the registry's types, each with the fields the codec names,
  checked when it binds by the library's `TypeTable`.
- **Rules** (`rules.rs`): `RoadmapRules`. `declare` names the scopes of reach, of a step's branch and of the
  openers of a dying roadmap; `check` reads the scopes it declared, decodes the stored and joined rows into a
  domain `Held` (`held.rs`) and hands them to the domain's `Consequences`, whose refusals answer by their wire
  code (`WireRefusals`).
- **Discovery** (`discovery.rs`): the owner's trees, branches and openers, read through the `OwnerReads` port.
  `StoredOwnerReads` reads them from the write transaction until the `roadmap` schema keeps them.
- **Commands** (`commands/`): one file per command, `create_roadmap.rs`, `create_subtree.rs`, `recolour_kind.rs`,
  `undo_create_roadmap.rs`, `undo_create_subtree.rs` and `redo_create_subtree.rs`, and `dispatch.rs`, which
  binds each registry name to its command exhaustively.
- **Sources** (`stored_sources.rs`): `StoredSources::find`, the roadmaps a gallery page's forks were copied from,
  each a tree record and meta read from one snapshot by its tree's head, the dead ones left out.
- **Binding** (`binding.rs`): `RoadmapBinding::new()` loads the registry; `into_binding` composes the library's
  `Binding` over the projection it is given, keeping the latest revision of each record, and answers
  `BindError::Binding` for a projection whose codec resolved another registry, naming the part and both
  fingerprints. Each part answers the registry its codec resolved (`ResolvedPart`), the declarations it reads by;
  `RoadmapCommands` and `RoadmapInverses` build their command tables from their codec's registry, so the two cannot
  disagree, and the library's `NothingElsewhere` holds no declaration and answers none. `RoadmapProjection::new`
  takes the codec and the read models' tables, built at the composition root. It decodes each commit into the
  domain's `Commit` (`project`, pure), the agent read from the note its call left (`RecordCodec::call_note`), then reads the gesture's activity rows and the ended forks, and writes the
  commit's `Batch` in the admitting transaction; a purge writes its own, and an erasure reads the account's forks
  and writes its own.
- **Built calls** (`calls/`): the server's calls of several admits (engine.md §6.3), each built under its own
  lock. `built.rs` holds the `BuiltCall` a tool implements, with its `Receipt`, its `Stage` and its own
  `Refusal`, and `BuiltAdmits`, the library's `CallAdmits` over one, given the codec: the opening admit judges
  under its lock and plants, then each stage writes what its scope lacks (`absent`), planned against the receipt
  the opening stored, an intent of at most `PUSH_MAX_BYTES` at a time, until it lacks nothing. Every part stores
  the receipt and the stage it wrote, so whichever part ends the call answers the receipt, and a resend replays
  them and goes on with the first stage no part finished of the list the call makes from the receipt and the
  finished stages. `answer` reads the call's stored answer into its receipt, the call's own refusal
  (`CallRefusal::Own`), the library's about the request, or `CallAnswer::Undecoded`, named by the code it holds.
  `fork.rs` only encodes the domain's `ForkRead`: its opening declines, transient and unstored, where the read
  refused or any tree of the branch moved or turned unreadable since the read, and refuses a copy id the caller
  holds in any state (`id-taken`, naming it); its stages write the plan's deltas, the copies' deaths, and the
  stored `stale` refusal (`{"source": tree}`) a moved source ends a resume with, decoded as `SourceMoved`; a stage
  whose copy the caller deleted is refused `scope-dead` before it builds, decoded as `CopyGone`.
  `planned.rs` holds the calls whose admits one plan fixed before the call, as MCP's edits are: `PlannedCall`
  and its `CallPlan`, the plan's `Writes` mapped whole to `PlannedAdmit`s in landing order (the account, each
  tree, each overlay naming the trees its pointers open), so no write can miss its admit. Every admit pins its own
  scope at the head its plan read (`ReadHeads`, where a scope the read never asked is no head at all); the first
  also pins every other scope the plan read and no kept admit pins as it writes (`PlannedAdmit::pinning`): the trees
  it names, and the caller's own scopes it names to the engine as `Initial::Scope::own`. A plan reads the trees it
  writes and those whose rows its receipt counts (`Planned::counted`, a delete's steps and openers), with the
  caller's overlays of the counted ones, so an answer counts what its call landed on. It declines
  (`TransientCause::Declined`), unstored, where one moved or turned unreadable. It keeps the rest with the
  reply and the heads, and each kept admit refuses `stale`, stored, where a tree it opens no longer stands
  (`{"tree": id}`) or its own scope moved.
  `PlannedAdmits::answer` tells the action a decline from the engine's own failure, and which admits' scopes
  (`AdmitScope`) landed before a refusal and which did not (`LandedAdmits`): counted by the send, the first admit's
  own scope stored in its detail so a resend counts it, or unknown where a request's stored answer is replayed.
  `edit.rs` makes one tree's edit such a call (`EditCall`), the tree and the trees it would open pinned as
  `EditedTree` names them, and the caller's account and overlay read beside them.
- **Stored account** (`stored_account.rs`): `StoredAccount`, the owner's whole account as one read of the store
  holds it, with each tree's `OwnScopeEditedAt` for the copy's exhibits, each tree record's dates for
  `list_trees`, and the `ru` of each mark as its `recorded_at`. It reads his trees and every alive tree's rows and
  marks in one read (`find_owned_rows`), a statement for his scopes and one for each slice of them, however many
  trees he holds, and his folders only where its caller's `AccountRead` takes them: `list_trees` and the owner's
  guided `get_tree` do, the fork and the copy never decode one.
- **Stored neighbourhood** (`stored_neighbourhood.rs`): `StoredNeighbourhood`, the owner's trees around one tree,
  read wave by wave as the domain's `Neighbourhood` asks, each wave in a fixed number of statements: tree records
  by id or every one he keeps, the present trees' roadmaps together (`StoredRoadmap::find_many`), and the trees
  whose pointers open some by `opens` in all his overlays (`find_owned_by_ref`); with the tree's
  `OwnScopeEditedAt`. `ReadTree`, the apps' `ReadProgress` and `ReadActivity`, and the listing worker read through
  it.
- **What MCP reads** (`stored_*.rs`): `StoredRoadmap`, one roadmap decoded from its `RoadmapRows`, with the newest
  `ru` of its scope and of its owner's marks on it, the rows taken from `find_owned_rows`, or with other trees' by
  their scopes (`find_many`, `find_rows_in_scopes`) in a statement for those scopes and one for each 128 trees;
  `StoredTree`, a tree read by its keys, its living head and its meta in two statements whatever the store holds;
  `StoredMarks`, a caller's own marks on a roadmap.

`tests/rails` claims the rails corpus `admit.json` through `sync_conformance` on the memory store, and on
PostgreSQL beside `ROADMAP_TEST_DATABASE_URL`; `neighbourhood.rs` refreshes every tree of one store, `Shown` and
`Counted`, from its neighbourhood and from the whole account, and finds the two `edited_at` and batches the same,
for eighteen planted trees (a seat without its branch, two trees at one seat and a branch naming a tree seated
elsewhere among them) and for proptest's accounts under `TestRunner::deterministic()`.

### `storage`

The product's own tables in the `roadmap` schema (`migrations/`, `0001_roadmap.sql`, `0002_listings_public.sql`,
`0003_activity_agent.sql`, `0004_agents.sql` and `0005_assignments.sql`, migrated by `schema::MIGRATOR` after the engine's own), one repository per
table, each on its own table alone: `PgActivity` (a tree's latest rows after a seq, read newest first and answered oldest
first), `PgAgents` (an account's agents, a new one inserted only while fewer than 50 stand), `PgAssignments` (who took
which step, a row inserted only where the step has none, never updated, and deleted with its agent), `PgForks`,
`PgListings` (the gallery's page in `Listing::rank` order, sought past a `RankCursor` by a row comparison that
bounds `listings_gallery`'s scan at the cursor, so a page reads what it holds whatever its depth, and the count of
public listings read from the partial index `listings_public` alone) and `PgRefreshes`, whose every write draws a version
from one sequence, a stale row keeping the version it turned stale at (`stale_since`) for the claim's order.
`PgBatchWriter` writes a `Batch` or saves a `VersionedBatch` through them, every refresh row of one transaction,
saved, deleted, marked or purged, in tree order, so two transactions never wait on each other's refresh rows in a
circle. The library's `PgHandle` is what they run on: the engine's `PgProductStorage`, a `PgRead` snapshot or a
connection. A repository given no keys runs no statement. `tests/postgres` pins the gallery's order, its plans on 8,000 listings (the first page and a
seek at the 4,000th public listing, custom and generic, before and after `analyze`, and the count once the
visibility map covers the table), and the projection moving and rolling back with
its admission, a refused one included: a gesture's row folding to the later seq, and a fork's birth and death
through the server's door and a replica. It pins the tree order too: a save, a write and a purge, each held between
its two refresh rows by a third session's row lock while a writer of the same rows comes second, finish first, and
the second waits for them, with no deadlock; so do a purge and a save that end the same assignments. And it pins an
agent changed or forgotten only at the version it was loaded at, a step taken once and handed over only from the row
that was read, and the assignments of a replaced agent, a purged roadmap and an erased account gone.

### `actions`

MCP's two read actions, each from one snapshot behind the `Reads` port (`reads.rs`): `ReadTree` reads a tree's
head and meta, refuses a tree closed to its caller at the cost of one that is not, then loads the roadmaps around
it (`StoredNeighbourhood`), or the owner's whole account where he asks for his guides, and the caller's own marks;
`ListTrees` reads the caller's whole account. `tests/postgres` pins a closed tree's refusal, a read around each
tree answering as the whole account does, a read's statements the same over 1 roadmap and 100 with a refusal's the
same whether the tree is closed or absent, the owner's guided read and the list the same over 1 and 100 too, and
the list's order, dates and folders.

The apps' three reads, each from one snapshot for a `Reader`, signed in or not, refusing a tree closed to it as one
that is absent: `ReadProgress` (`read_progress.rs`) loads the roadmaps around the tree (`StoredNeighbourhood`,
`Reach::Tree`) and the owner's marks and
answers the domain's `ShownProgress`; `ReadActivity` (`read_activity.rs`) reads the tree's latest rows past `since`
from `roadmap.activity` and tells each by the roadmap as it stands; `ReadGallery` (`read_gallery.rs`) reads the
count, one page past the cursor's rank, the signed-in asker's forks and the page's sources (1 statement for the
heads, then 2 for each living source: the engine's read port reads rows of one scope at a time). The copy's
verification calls `ReadActivity` and `ReadGallery` inside its own read (`run_in`). `ReadSharedRoadmap`
(`read_shared_roadmap.rs`) is the share page's read, as anyone with the link reads: the tree's head, refusing a
closed one as an absent one after the head alone, then the roadmaps around it, its fork count from `roadmap.forks`
and its source's head and meta, and the domain's `SharedRoadmap`. `tests/postgres/app_reads.rs`
pins progress as owner and as reader with a subtree, a closed tree's refusal in as many statements as an absent
one's, a signed-in stranger shown what anyone is, the feed paged by `since` and `limit` and told by the roadmap now,
and the gallery walked page by page by its cursor, signed in and anonymous, a cursor whose listing moved up or
turned private walking on past its rank.

The fork's two actions: `DescribeFork` (`describe_fork.rs`), the source's title and present steps for the
sign-up mail, from one snapshot; and `ForkTree` (`fork_tree.rs`), which checks the write grant, takes a place under
the library's `CallCeiling` it shares with every other fork (`max(1, workers / 4)` at once; past it, `ForkFailure::Crowded`
before any read or turn) and hands it to each call, reads the source's
account and the heads of its branch and of its owner's overlays, reads the fork in the domain (`ForkRead`) and makes
the `ForkCall` through the `ServerCalls` port (`calls.rs`), whose work holds its `CallPlace`, an `Arc` given back as
the last holder drops it, to its end, even where that read refuses, so a request whose opening
stood ends `source-moved`; a fresh request's opening then declines and the read's refusal is answered, nothing
stored. It reads, plans and calls whole again while the source moves under the call, at most `ATTEMPTS` times. A
stored answer that is no fork outcome comes back as `ForkFailure::Stored`, named by its request and code alone.
`ForkTree::run` takes a `&RequestId`, never an `Option`: a fork of several admits resumes only through its stored
parts, and the copies' ids come from the request alone. The port takes an `Option<&RequestId>`, since a planting is
sent without one as agents send it today.

MCP's edits behind the `Edits` port (`edits.rs`, which `StoreEdits` serves over the store and the engine): `EditTree`
(`edit_tree.rs`) runs any `TreeEdit`, one file each (`update_nodes.rs`, `change_edges.rs`, `create_node.rs`,
`delete_node.rs`, `import_subgraph.rs`, `update_tree.rs`, `delete_tree.rs`, `add_kind.rs`, `update_kind.rs`,
`remove_kind.rs`). Each edit names what it reads around its tree (`EditRead`): the neighbourhood, that and the owner's
folders (`update_tree`), or every tree record and the roots its openers hang from (`delete_tree`). From one snapshot it
reads the tree's head, the roadmaps around the tree and around every tree the edit would open
(`StoredNeighbourhood::find_waves`, `Neighbourhood::with_opening`), a reader's own marks; plans in the domain; reads, in
the same snapshot, the heads of every scope the plan writes; and makes the `EditCall` through the `PlannedCalls` port
(`calls.rs`), planning again where its first admit declines, at most `ATTEMPTS` times (roadmap-service.md §7.3). An edit
refused under a request, by its plan or since its tree is gone, still calls: `EditCall::declined` opens on the caller's
own account, which stands whatever became of the tree, so a reply its request stored answers first and the refusal only
where none is stored. A refusal stored for a tree gone since answers as gone too (`answer_refused`). An edit takes no
`CallPlace`: a message is 1 MiB at most, so its caller's share of the turns bounds it. Its request is optional, and a
send without one that may have landed its tree alone says so. `tests/postgres/edit_tree.rs` pins each tool's landing, a
resend's one write, races on one tree, a dying target, a reader's own marks, a call cut between its admits and finished
by its resend, a kept pointer whose tree died since, a kept admit whose own scope moved, an edit replanned on its
caller's account moved since its read, a reader's mark landing once while the owner writes the tree, the replay of a
stored refusal, a resend once its tree is deleted and one of an edit whose tree died before its call, an answer lost
after its commit, and the three-plan bound.

`EditAccount` (`edit_account.rs`) runs an `AccountEdit` on the caller's own account (`update_folders.rs`): it draws the
call's id seed once, before it reads, reads the whole account with its folders, plans, reads the heads of the account
and of every scope the plan writes, and makes an `AccountCall` whose first admit names the account, planning again on a
decline as `EditTree` does. `CreateTree` (`create_tree.rs`) draws its seed the same way, reads what holds the new id, if
anything does, and the caller's folders, never his roadmaps, plans the `Founding` in the domain, and makes the
`RoadmapCall` through the `ServerCalls` port: one admit of the `roadmap.createRoadmap` command founds the roadmap whole,
its record in the account and its title and legend in its own scope, so a call cut before it lands leaves nothing, and a
plan refused under a request declines as a planting's does. `CreateSubtree` (`create_subtree.rs`) draws its seed the
same way, reads the holder as a tree edit does and plans it in the domain for its refusals and the answer's place, then
makes the `SubtreeCall` through the `ServerCalls` port under a `CallPlace` of its own ceiling: the
`roadmap.createSubtree` command plants the subtree whole, and the sent legend follows in a stage. A planting the command
refuses once the plan passed comes back as `SubtreeRefused`, worded from the step and the depth cap. A plan refused
under a request still calls, opening `SubtreeOpening::Declines`, so a planting its request stored answers first
(`SubtreeCreated::stored`) and the plan's refusal only where none is stored. A send that may have written part of its
call names the parts (`EditPart`) its tool words, each by what its admit writes: the scope, and for the edited tree the
registers of its meta (`AdmitPart`, read from the plan's deltas and stored with the first admit). A send that wrote
nothing, its plan finding nothing left or no thread or connection free for it, says so and asks for the same call again
(`Resend::Same`); under a request that a send before it landed, that answers the stored reply.
`tests/postgres/tree_writes.rs` pins each tool's landing and read-back, a delete of what is gone, a resend's one write,
a tool past its grant, the ids a call without a request spends, a removed kind refused to `update_kind`, two kinds added
to one legend at once, calls cut between their admits and finished or answered after, a founding cut at its commit
leaving an empty account empty, a landed rename's and a landed founding's resends cut with nothing left to write, two
plantings at once, a subtree renamed under a racing holder edit, a delete's counts raced by a phone, and the statements
a delete and a folder's delete cost at 1 and 60 roadmaps.

An agent's request, behind the `Takes` port: `TakeNode` (`take_node.rs`) reads the owner's whole account, agents and
assignments in one snapshot, has the domain decide, and saves under `Store::write(owner)`, whole again for as long as a
save meets another's. `tests/postgres/take_node.rs` pins ten agents that ask at once handed a step each and the same one
again, an agent that turns back to its step as another takes it, a dead agent's step handed to one of nine as its lease
ends, none of ten agents that were silent together for an hour handed another's step, an agent made, changed and renewed
beside another account's, a folder deleted or another's refused, the 51st refused until the longest silent has been so
for a day, two first requests at once under one id and for the last place, and an erased account's agents gone with all
they took.

The listing worker's two actions, each retried whole on an `OptimisticLockingError`: `ClaimListingRefresh`
(`claim_listing_refresh.rs`) claims the longest stale refresh for a lease, and `RefreshListing`
(`refresh_listing.rs`) refreshes one from one snapshot of its tree's neighbourhood (`StoredNeighbourhood`,
`Reach::CountingRoots` where it is `Counted`), never the owner's whole roadmaps, and commits it once: under
`Store::write(owner)`, or under a maintenance write unlisted where the owner is erased and forgotten where the
tree is gone, so none is written once the owner's erasure has closed the account. `tests/postgres` pins a pass-up,
the claim's order, a fork counted while it lives, a root's death, two racing workers, a refresh refused and read
again after a write moved it, a headless tree's refresh forgotten alone and one born between its read and its
write refreshed, a refresh on either side of an erasure's close and racing one, an erased forker's forks, and a
refresh's statements and rows beside 1 roadmap, 100 more and 100 that open it. Its fork tests pin a branch copied
stage by stage in C++'s order under ids from its key, its receipt answered again even once the copy and its source
died, every refusal made before a copy is written (a held copy id alive or dead among them), a subtree's death, a
rename and a root turned private between the read and the lock, a call cut short answering busy until its lease
lapses, refusing a grantless resend and then finished from its stored parts around a step its new owner deleted, a
resume whose source moved since (a kind swapped, a hidden subtree revived, a finished copy's source killed, the
owner's pointer retargeted) killing every copy and answering `source-moved` again, a sleeper waking after a resend
stored those deaths answering the same, a copy deleted before the fork landed answering `copy-gone`, a request
holding no fork outcome failing for good, and a fork at the legal maximum.

### `mcp`

Roadmap's tools behind the shared MCP protocol ([`service_mcp`](../../packages/service/ARCHITECTURE.md)), over the `Reads`,
`Edits` and `Takes` ports, with no HTTP in it (§7). `roadmap_tools.rs`'s `RoadmapTools` implements the protocol's `Tools`: it runs a
call the shared endpoint admitted, whose caller holds the tool's grant and sent only keys its schema declares, and serves
`quickstart.md`, which the crate embeds, as the server's one resource. `catalogue.rs` declares the tools, their grants and
schemas, and which `tools/list` leaves out (`take_node` alone); `arguments.rs` is `RoadmapArguments`, roadmap's own readers (ids, links, kinds, the request) on the shared
`Arguments`; `shapes.rs` shapes the domain's answers (its links by the domain's `AppOrigin`), and `tools/` holds one file
per tool. The listed tools' answers are held to the MCP transcript by the functional tests, which replay it whole.

### `rest`

The REST routes' answers as the web and the iPhone parse them (roadmap-service.md §8.3), one file per route:
`ProgressOut`, `ActivityOut`, `GalleryOut` and `ForkOut`, each built `From` the domain's answer. The server ships them.

### `server`

The binary `windmill-roadmap` (`main.rs` only starts it) and the library it starts (§4, §8, §12). What every product's
service has around its product, the credentials and their cache, the internal doors, the public layer, the settings, the
start and the stop, is [`service_shell`](../../packages/service/ARCHITECTURE.md)'s, which builds every path, variable,
operation and sentence from `ROADMAP` (`product.rs`: the name and the ports 8086 and 8087). The variables and the telemetry
under it are `service_process`'s. This crate is what roadmap adds.

- **Config** (`config.rs`): the environment read once: the shell's `Settings`, and `WINDMILL_WEB_ROOT`.
  The variables are in [RUNBOOK.md](RUNBOOK.md), and what production sets them to in its "Memory".
- **Connections:** the container bounds what the kernel holds of each to 64 KiB each way, so that the service's memory is a
  sum ([RUNBOOK.md](RUNBOOK.md#memory)). That is safe because both ends of each are on one host, Sentry's short reports
  aside: over a longer way a connection carries no more than its buffer at each round trip.
- **Service** (`service.rs`): `Service::start` reads as a list of what roadmap is: its web root, its binding and its
  schema's `MIGRATOR` given to `Host::start`, then the sign-up fork doors, the apps' routes, the pages, the tools
  (`internal/mcp.rs`), `TOOLS_AT_ONCE` (2) of their calls together, and the listing worker, each composed from what the host
  lends and handed to it. `Service::run` starts and serves it; `main` prints the failure it ends by once to stderr and exits
  `1`.
- **The engine's calls** (`engine_calls.rs`): `EngineCalls` admits the forks', the plantings' and the edits' built calls,
  each on a turn of its caller's share of the engine's threads (`AccountTurns`), which the sync doors and the agents' room
  share, so an account holds at most half of them across every door. The call's place, share and turn move into the work the
  threads run, which runs on after a hung-up caller, so all three are held until it ends. That work is the engine's admitting
  of the built call behind the shell's `ToolCalls`, which the engine implements; its unit test holds a gated one on the library's real
  threads, drops the caller mid-work, and sees the place kept until the work ends.
- **The apps' routes** (`public/routes/`): the REST routes the web and the iPhone call (roadmap-service.md §8.3),
  one file per route: `fork_tree.rs` (`POST /v1/trees/{id}/fork`, `ForkTreeIn`: its request id from the body's
  `requestId` or the `Idempotency-Key`, refused when the two differ or neither is sent, its body bounded by
  `ForkTreeIn::BODY_BYTES` and read in the doors' room, answering `201` `{"data": {"id"}}`, sent as JSON),
  `tree_progress.rs` (`GET /v1/trees/{id}/progress`), `tree_activity.rs` (`GET /v1/trees/{id}/activity?since&limit`) and
  `gallery.rs` (`GET /v1/gallery?limit&cursor`). The shell's `AppAdmission` tells whose request it is. A route maps each failure to `ApiError` once (`errors.rs`), a shared
  `Failure` with where the roadmap asked for hangs if it had to be a root, and `AppRoute` answers and logs it once, as
  `roadmap.rest.<route>`, every refusal `{error, code}` as C++ did. The answers' shapes, `ProgressOut`, `ActivityOut`,
  `GalleryOut` and `ForkOut`, live in the `rest` crate.
- **The pages** (`public/pages/`): roadmap-service.md §8.4's pages, whole in one feature module. `routes/` holds one
  file per page: `share.rs` (`GET /t/{id}`), `gallery.rs` (`GET /gallery`) and `og_card.rs` (`GET /og/{id}.png`,
  a `302` to the site's card, reading nothing; a name that is no tree id and `.png` is `404 no-such-card`).
  `PageRoutes` is what they act through: the `WebRoot`, the `AppOrigin` and the reads `ReadSharedRoadmap` and
  `ReadGallery`. A route reads its page's content, one `PageContent` named by its page (`Share` or `Gallery`,
  each holding what goes between the shell's markers, nothing, or the failure of its read), and hands it to
  `Page::html`, which makes the page of it with `WebRoot::page` and answers it as the page it names. A page reads
  no credential: it is what anyone with its link reads, the same for every asker. A page made whole says
  `Cache-Control: no-cache`, since its shell names the hashed assets the next web deploy deletes; a page without
  its content says `no-store`, and so does a failure, its status and sentence in plain text; the card's `302`
  alone says `public, max-age=300`. `Page` logs each answer once by its `Outcome`, as `roadmap.page.<page>`. A
  tree closed to anyone with the link, an absent one and an id that is no tree id are all answered the shell as
  it is, `200`, alike.
  - `shell.rs`: the deployed web and what a page makes of it. `ShellFile`, each shell's file and markers;
    `Shell`, a shell cut once at its markers, refused (`UnmarkedShell`) unless the start one is there and the end one
    follows it, then spliced between them; `WebRoot`, the deployed web mounted read-only at `WINDMILL_WEB_ROOT`,
    read per request, since the web deploys on its own. `WebRoot::new` reads every shell at start and refuses one
    unread or without its markers (`StartError::WebRootUnread`, `StartError::WebRootUnmarked`). `WebRoot::page`
    is the pages' one fallback, `PageText::Fallback`, and takes the shell from the content (`PageContent::file`):
    content whose read failed goes out with the shell's `ShellFile::stand_in`, the gallery's notice that the wall
    didn't load, or as read for the index, whose own meta holds, and its `PageFault::ReadFailed` records which; a
    shell that lost a marker after start goes out as read, its `PageFault` naming the failed read too. A shell that
    cannot be read makes no page (`UnmadePage`, naming a failed read too). `Page::html` answers a fallback
    `no-store` with one `fault` line at error level, `503` and `Retry-After: 60` where the gallery's read failed
    and `200` otherwise, so the front door opens whenever the file can be read; only an unmade page answers `500`.
    The page, its shell and its read's failure all come of the one `PageContent`, so none the service makes names another page's.
    `WebRoot::card_url` is the site's card (`/og-image.png`) on the app's origin, which every share page and
    gallery card shows. `HtmlContext` escapes a value for where it lands: `& < >` in text, and the quotes besides
    in a quoted attribute.
  - `share_meta.rs`: `ShareMeta`, the title, description, address and card a shared roadmap's unfurl reads, as
    C++ `SharePageApi` wrote them; `wall_cards.rs`: `WallCards`, the gallery's first page as `GalleryApi`'s
    cards, each over the site's card. Both are `format!` templates over values escaped where they land.
- **The sign-up fork doors** (`internal/`): the two doors roadmap adds to those every product's internal listener has
  (roadmap-service.md §8.5), `signup_forks_describe.rs` (`POST /internal/signup-forks/describe`) and `signup_forks.rs`
  (`POST /internal/signup-forks`), which the host puts behind the internal secret. They act through `SignupForks`
  (`describe`, `plant`, keyed `signup-<source>`), whose `ActionForks` runs `DescribeFork` and `ForkTree`. Each parses its
  body at the edge and maps its failure once through `SignupError`. The doors' tests answer the port with a fake.
- **Listing worker** (`listing_worker.rs`): `ListingWorker` is the shell's `Worker` over a `ListingPass`: a pass that
  refreshed a listing asks for the next at once, and one that found none stale, or failed and said so in a line, rests for
  the rest it is given (`Service::LISTING_REST`). The shell owns its loop, its panics and its stop. `PgListingPass` is the
  pass `Service::start` gives it: the longest stale listing claimed at its `Clock`'s now, then refreshed.
- **Errors** (`errors.rs`): `StartError`, what of a start is roadmap's own beside the host's; `UnreadShell` (a page's shell
  the web root could not give), `UnmarkedShell` (a shell without its markers in order, by the file and its `MissingMarker`),
  `ContentFault` (the read that fills a page, failed, named by its page), `PageFault` (why a page went out without its
  content) and `UnmadePage` (why none went out); `SentError`, what a request sent that its route takes nothing from;
  `SignupError`, a sign-up fork door's, and `ApiError`, a REST route's, each becoming a shared `Failure` once. A fork's
  failure is classified in one place, `ApiError`'s, which the sign-up plant reads too.

Unit tests pin each decision in its module, the sign-up fork doors' status classes and failure bodies over a fake
`SignupForks` among them; the credentials vectors of
`packages/api-contract/sync/corpus/envelope/credentials.json` are claimed over HTTP on the mounted hello,
against a fake resolve door of the accounts service's (`tests/api/public/sync.rs`), beside a roadmap and its step pushed and pulled
back through the doors. The functional tests in
`tests/api`, laid out as the routes are, start the service as its binary does on a scratch database beside
`ROADMAP_TEST_DATABASE_URL`'s (`roadmap_pg_test_*`, dropped even when a test fails), and are ignored without it.
`tests/api/public` drives each REST route's happy path whole against what the apps parse, on a clock the test sets
(`Service::start` takes the `Clock` every part reads): a fork from the web, its resend from the iPhone and one asking
another copy under the same request, progress as owner and as reader, the feed paged with `since`, the gallery
paged anonymous and signed in; `tests/api/internal/mcp.rs` through `/mcp` a roadmap made, its legend changed, filed in a new
folder, branched, read back and deleted; `tests/api/public/pages` serves each page from a fixture web root
(`tests/api/web/`) and pins it byte for byte: a public roadmap's share page and its published fork's, naming its
source, escaped; a private, an absent and a malformed id answered the shell as it is; the gallery's wall, empty and
walled, then 60 cards of 64 listings once 61 are written straight to `roadmap.listings`; the card's `302` and a
malformed card's `404`; each page's headers. The share page's test asks the gallery's page too, once the listings
are fresh, then both again with the tables they read renamed away, the share page answered its shell as read and the
gallery `503` with its notice; it captures every line the service writes meanwhile, as production keeps them, pins
each page's line, the two faults at error level, and finds the roadmaps' identifying titles in none. Beside them, a
long fork on an engine of two workers holds the one fork place, so a second account's fork is busy, and its caller's
one turn, so his own pushes wait it out, while another account's pushes go on beside it, each in under a quarter of
the fork's time; the second account asks once a push of the forker's stalls on his held turn.
`tests/api/internal` drives each internal door's happy path against a fake resolve door of the accounts service's: a put, a rename and a
late older put that leaves the newer name, an erasure twice that closes the account's live socket and leaves every
table the catalog lists in `sync` and `roadmap`, read by primary key, holding the other account's rows and the
erasure's mark alone, then a fork's death that leaves no refresh of the erased source; two erasures holding the
ceiling's two places, the first held at its mark and running on without its caller, the second waiting its turn, so a
third account's is busy while a hello is answered; and a revocation that closes a live socket before its `204` and has
the token resolved again after it.

## What is to come

In the order of the design: the sign-up fork doors.

## Dependency rule

| Crate | May depend on |
|---|---|
| `binding` | `product_roadmap`, `sync_core`, `sync_server` |
| `storage` | `product_roadmap`, `binding`, `sync_server`, `sync_postgres` |
| `actions` | `product_roadmap`, `binding`, `sync_core`, `sync_server` |
| `mcp` | `product_roadmap`, `actions`, `service_mcp` |
| `rest` | `product_roadmap` |
| `server` | every crate above, `product_roadmap`, `service_process`, `service_shell`, `service_web`, `sync_core`, `sync_server`, `sync_postgres`, `sync_http` |

`check-dependencies.sh` reads `cargo metadata` and fails, naming it, at each normal or build dependency between the
service's crates, the products' rules, the shared service package's and the sync-server library's that is not in the table.

It also runs the library's product rules, `packages/sync/check-product-source.pl`, over each crate in
`PRODUCT_SOURCES`: `crates/binding/src` and `crates/storage/src`, whose code runs on the storage the engine lends.
It fails at the file and line that names a `sync.*` table, an advisory lock or an engine module of `sync_postgres`
(sync-server.md §5.3).

It runs the library's comment rule too, `packages/sync/check-comments.awk`, over every `.rs` file under `crates`,
`tests` and `tools`: it fails at the file and line of a comment that goes past one line, a doc comment (`///` or `//!`)
or a comment that cites a section (`§`), which belongs in a commit message.

Dev-dependencies build tests only and are not counted. Every crate inherits `[workspace.lints]`, which
forbids `unsafe` code.
