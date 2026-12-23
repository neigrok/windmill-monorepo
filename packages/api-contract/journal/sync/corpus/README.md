# Journal's sync corpus

The vectors of journal's sync, run against `../journal.registry.json` and journal's product binding (engine.md Appendix A.3).
`../../../sync/reference/generate.mjs` generates them from the JS reference, with the engine's corpus, and they are
never edited by hand: `node reference/generate.mjs` in `packages/api-contract/sync` writes them, and `--check` fails
while they differ from what the reference generates. Their conventions, constants and client-step language are the
engine corpus's ([../../../sync/corpus/README.md](../../../sync/corpus/README.md)).

## The binding

Journal has a keyed `page` and a
nonprimary singleton `journalState`. A blank page remains a stored REST resource and participates
in the feed and digest; visibility and `holdsRecords` depend on body, mood or energy being answered.
A `journalState` alone does not make an account hold journal records. Its four ranked fields default
to `pending`, and `retired` outranks it independently of the envelope stamp.

`journal.savePage` checks a real Gregorian day (years 0001–9999), strict normalized scores and
source, the raw body's 131 072-byte cap and a content stamp `{ms,counter,actor}` with D-1's bounds.
The content stamp is a value, never an envelope stamp. A stored greater or equal content stamp
returns ok with an empty write map and no state change. A winner writes the whole page under one
server envelope stamp. Its internal text replacement always produces an unmerged head at the new
scope seq, even for a scale-only edit whose body is unchanged. A bare page delta is invalid from
either origin. Internal replacement keys (`replace`, `archiveNonempty`, `archive`) are forbidden in
public intent text writes.

The outgoing head is archived when nonempty, including duplicate bodies. Revisions carry
`archivedAt` (the legacy `superseded_at` as epoch ms) and the outgoing `documentStamp` as audit
metadata. After an archive, the archived day's newest ten are kept, then the account's newest 500,
its newest prefix up to 8 388 608 UTF-8 bytes and rows at most 90 days old. Ties order by descending
rev; adopted legacy rev order preserves the frozen account-wide physical order. Empty outgoing
heads neither append a revision nor trigger pruning. These are product rules supplied through the
generic internal replacement and revision-pruning hook; the engine admission core knows no product
name. Canonical revision keys win over any metadata key of the same name.

An admission that leaves a page with no writing is the exception: it erases every revision of its
day, keeps none of the outgoing body and runs no bound.

`journal.claimPage` checks the same normalized payload without an incoming content stamp. Its
stable `claimId` has a persistent receipt: identical replay writes nothing; changed arguments answer
`claim-conflict`. A new claim joins account prose before local prose: whitespace-only account yields
local bytes; whitespace-only local yields account bytes; local containing the trimmed account text
is retained; otherwise trailing account whitespace and leading local whitespace are removed and
joined with two newlines. Null incoming scores preserve the account answers; nonnull incoming
scores, including zero, replace them. The joined page is spoken when the incoming source is spoken
or the account's page is spoken and its body holds text, and typed otherwise, so an account page with
no text, emptied or adopted blank, lends nothing. The raw and joined caps precede the
receipt. Its server content clock observes the current document stamp, including future legacy
values, and carries a full counter; only the bounded server envelope HLC is engine clock state.

## The files

- `admit.json`: the `admit/*.json` shape with journal's binding. It includes strict save
  ordering, internal-marker refusal, duplicate audit capture, clear and blank resources, the erasure
  of a cleared day's revisions and the older and newer edits that follow it, independent
  future content clocks, ranked onboarding, claim joins, receipt replay/conflict and cap rollback.
- `revisions.json`: compact direct pruning vectors. Input revisions are
  `{day,rev,bytes,archivedAt}`; expand each body as `"x".repeat(bytes)`, with `t=page,field=body`.
  `input.days` are the days archived by this admission, `input.emptied` the days it left with no
  writing (never one of `days`), and `serverNow` the pruning instant.
  `expect.kept` is the retained rev list in newest-first order. This tests the 8 MiB boundary without
  repeating megabytes in the corpus.
- `content-clock.json`: `{input:{pair,observed?,now,actor},expect:{stamp}}` for the separate
  product clock. A client persists the pair in its `localOnly` device row `contentClock` through
  `opts.local` in the page's local commit; it never updates `ReplicaMeta.hlc` with a content value.
- `client.json`: the client-step language below with the journal registry and optional
  `input.server`/`serverNow`. Run the steps, returning the full `{returns,device,ended,telemetry,events}`;
  if the last return is a push request, run it against that server and add `server` and `response`
  to the expectation. Cases exercise anonymous full-snapshot supersede, cumulative retirement,
  first kept words with scales pending, a later zero answer retiring scales, claims into both account
  states, bound/numbered refusal and atomic separate content-clock persistence and rollback.
  These are engine-level commit steps; the product adapter's pending record and post-binding
  reconciliation are exercised by claim-edit.json.
- `claim-edit.json`: full sign-in/claim/edit/push/pull transcripts. Input gives initial
  `server`, `replica`, `day`, epoch-ms `now`, frozen `claim` arguments and pending `edit` fields;
  `editAt`, `claimAt`, `saveAt` are offsets from `now`. Queue the anonymous claim and its
  `pendingClaim:<claimId>` localOnly device record at 0, bind at 1 (explicit Add when `occupied`),
  number/send at 2, and durably buffer the edit at `editAt`. Admit the claim at `claimAt`.
  `restart` reloads the device before admission and after confirmation; `pullFirst` applies the
  joined pull before the result and reloads again. A result and pull alone cannot release the
  draft until both are durable, same-epoch, digest-checked and cover the claim seq. Reconcile the
  frozen contribution with latest typing by A.3, queue a full save with a strictly newer content
  stamp at `saveAt`, then push/result/pull it. `failCommit` first attempts this commit with
  `PUSH_MAX_BYTES=1`: refusal keeps the draft/clock, and the ordinary retry commits once.
  `retirements` accumulates first-run state alongside the pending edit; with no page-field edits,
  reconciliation commits just that state delta and removes the record without rewriting the page.
  `epochChange` changes the server and client to ep-2 after the claim entry resolves, reloads the
  device, requeues the exact frozen claim under the same receipt, serves its no-write replay,
  and confirms the new result/pull before saving the retained edit.
  `expect` includes `trace` (each operation's return and durable device snapshot), final `device`
  and `server`, claim/save responses, save request and any remaining pending record.
  `strategy=eager` is the prohibited low-level schedule as a negative control: queue an ordinary
  stamped save at `editAt`, without a pending record, and send it after the delayed claim.
  Both commands answer ok but its empty write map loses post-sign-in words after pull. Consumers
  replay that control to demonstrate why binding alone cannot enable the ordinary save path.
  Positive cases cover occupied/empty accounts, restart, both response orders, failed local
  reconciliation, state-only dismissal, epoch recovery, replacement/null/zero edits, future
  content stamps independent of envelopes, a spoken account page that a typed claim and a touched
  typed source keep spoken, a typed account page that a touched spoken source marks spoken, and a
  contribution emptied before reconciliation, saved as the emptied page over an empty and over a
  spoken account page. Touched fields are kept in document order (body, mood, energy, source),
  whatever order an edit names them in.
