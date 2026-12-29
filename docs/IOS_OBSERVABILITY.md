# iOS observability

The Journal/Gym app uses Sentry Cocoa 9.29.0 through SPM for technical failures. Product events go to
the first-party `POST /v1/events` intake, which stores them in Postgres and forwards them to Amplitude.
The app contains no Amplitude API key. `SyncEngine.Telemetry` is injected into the app, account coordinator, journal, gym and roadmap models,
authentication, HTTP transport, engine, Keychain and protected storage. Tests default to `NoopTelemetry`.

Gym load validation accepts finite normalized values; a load a write enters past ±2,000 kg is a domain refusal
(`set.loadBound`, `routine.loadBound`) with its bounded `refused` outcome, never a technical failure, and a load stored
past it stands until a write changes it. Explicit zero remains distinct from an absent target. An unrepresentable derived metric is unavailable data, rendered in
existing unavailable slots, and creates no technical failure or event. Existing set, target, fix and
import actions retain their bounded outcome events and storage/transport failure reporters. Fresh
sender hellos, and the hellos that ask an unreachable server again, use the existing sync diagnostics. Loads, numeric buffers, metric values and raw
refusal text never enter telemetry properties.

## Configuration

Release builds require a valid HTTPS `IOS_SENTRY_DSN` for the dedicated iOS Sentry project. The
repository secret is embedded at build time; installed builds keep their original destination.
The backend's `SENTRY_DSN` is independent. CI uses `https://nonproduction@example.invalid/1`.
Debug telemetry is disabled unless `WM_DEBUG_TELEMETRY=YES` is set. Simulator-only launch arguments
`-telemetry -sentry-dsn http://ios@127.0.0.1:8091/42` enable local verification with environment `test`.
These switches and the authentication fixtures are absent from Release builds.

Every event carries `platform=ios`, `version`, `build`, release `ios-<version>-<source revision>` and
`environment`. A Sentry event also carries `app_language`, the language code of the language the app speaks
(`Locale.app`: `en`, `de`, `es`, `fr`, `pt`, `ru`, `bn` or `id`), so a report says which language's screens it came from. Sentry uses the same release, environment and build as its distribution. Revision
comes from `WM_SOURCE_REVISION`, `GITHUB_SHA`, or the local Git HEAD. Release defaults to `production`,
Debug to `development`. The default API base is `https://windmill.works`; local verification overrides
`WM_SERVER_BASE_URL` or uses `-server http://127.0.0.1:8089`, one server for the account and every product's service.

`Tools/prepare_build.py` validates and embeds configuration before compilation. CI and the manual
release workflow use `Tools/generate_project.py` to configure the app target before XcodeGen;
compiler settings and SPM signing identities are not overridden on the command line.

The backend needs its own `AMPLITUDE_API_KEY` and regional `AMPLITUDE_HOST` for forwarding. A successful
first-party intake proves storage, not asynchronous Amplitude receipt.

## Error coverage and privacy

Sentry starts before session or SQLite storage reads. The SDK captures native crashes and App Hangs: a main thread
unresponsive for 2 seconds or more (`appHangTimeoutInterval`), fully or partly blocked, as an error event with its stack
traces and no other content. Handled
reports cover HTTP/transport and successful-body decoding, journal and gym storage, Journal Echoes REST, Journal Talk's microphone capture, its check and its driver's saves, reads and sends, the Windmill One subscription read, Gym deletes, Gym REST, SQLite
reads/writes, protected-storage preparation, fork-guard I/O, Keychain reads/writes/deletions and
enumeration, session restoration, code authentication, Apple ticket creation/linking, sign-in-method
reads, Apple removal, adoption and sign-out. The sync engine
reports unexpected admission results, digest resets and doubts that reach the backoff ceiling,
once per doubt episode, and as `sync_joined` pull_fault, with the scope kind, once per release transaction: a joined scope
pulled alone whose pulls the server answered 5xx for `JOINED_PULL_FAULT_MS` while it answered other requests (engine §7.7). It
reports `sync_refusal` as orphan_origin_gone, with no content, once per orphan refused while the replica holds its origin's
notice in no form: no notice an orphan names is ever deleted, so a bug or lost storage; the orphan's work goes to a notice of
its own, and an origin held but undecodable is the reads' count instead (engine §7.7 step 3). A product's push-result hooks cannot throw in Swift. An open whose reindex leaves stored records it cannot decode (an outbox entry or a journaled act,
in any replica) opens anyway and reports `storage_read` as decode with `reads_failed`, the count alone, once per open. A hello that stops a store, a
`200` naming another registry or none (engine §2.4 One registry a product), reports `sync_registry` with failure_kind
registry-missing or registry-mismatch and, for a mismatch, `served`, the registry the server named (a registry's name
alone, at most 64 characters, as the web bounds it), once as the stop begins, however many hellos keep it, until one that
names the registry clears it; the status shows the stop meanwhile. A product that has not ended within 5 seconds what cannot
outlive its seat fails the account change, and reports `sync_seat_change` with failure_kind overrun. The phone keeps one store a product, and every event and
failure of a store, from its engine, transport and storage alike, carries `product`: roadmap, gym or journal. The one
session's Keychain reads and writes belong to no product and carry none. An updated phone deletes the store an earlier build
kept for every product, unread; a deletion that fails reports `storage_delete` as storage, and the next launch tries again. A
notices view that finds stored notices it cannot decode lists the rest and reports `storage_read` as decode with `reads_failed`,
their count alone (at most 1,000), once that count changes to a new non-zero value (engine §7.6). Only a notices view's read
reports it: notices no view reads report nothing. The report stands as sent once queued; one the bounded queue drops at
capacity is not tried again until the count changes. A records view whose read fails (a stored row that is not JSON reads
as decode, the store's own failures as sqlite, storage or unloaded, anything else as unexpected) starts a run of failures,
which reports `storage_read` once, however many of the engine's views fail in it and however many of its retries meet them,
until a read of a records view lands; a view with nothing loaded shows itself failed meanwhile. A push answer to an opted entry that exceeds its byte bound reports `sync_push`
as decode and changes nothing. A push result whose restamp cannot read a later entry at its receipt's records, or
patch it in place, fails its transaction whole, as any engine write that throws, and reports `storage_write`. A stored
entry that is not JSON, or does not decode, is corrupt wherever the store reads it (a load of the replica's entries, a
push result's restamp, numbering), so it reports as storage, never sqlite or unexpected. A planner that reads or writes a part of a replica its transaction's load left out (rows, spent ids, outbox entries,
notices or the journal: a loader bug) fails that transaction, which writes nothing, and reports `storage_write` as
unloaded, or `storage_read` from a read, neither naming the part; a pull's page chunk, a live frame or a settling slice
reports as below. The app keeps running over the store as it was. Gym, Roadmap and Journal writes report a commit's failure only where the engine did not: a store
failure it reported as `storage_write` (sqlite, storage, unloaded) reaches the product as a `CommitFailure` that says so,
and the product files nothing more. An `ok` whose scoped receipt (engine E-7) or inverse outcomes (K-3) do
not decode still acknowledges its entry with no receipt, ending its predictions until the pull brings
the rows, and reports `sync_admission` as malformed, as a 400 answer does; a receipt's ids never leave
the phone. A pull's page chunk, a live frame's own transaction or a settling slice after either (engine §7.5) that fails
reports `sync_pull` and no `storage_write`, with failure_kind sqlite, storage, unloaded or unexpected (any failure not of
storage) and `pull_step`, which transaction it was: page_chunk, frame or settle; an unloaded one adds `unloaded_part`:
rows, spent_ids, entries, notices, device_rows or journal. Pages that fail a shared transaction and then each land alone report
`sync_pull` once a process with `pull_step` page_pack and the shared transaction's failure kind: a failure of the pack's
own, an engine bug. A transaction stuck failing reports once per stuck run: a failure like the
one last reported for that transaction of that scope reports nothing until the transaction lands, and a different failure
reports again. A page chunk or a settling slice is tried again each backoff round and reports once however many rounds
fail. Pages that share a transaction (engine §7.5 step 2) and fail it report nothing then: each goes again in a transaction
of its own, so the pages ahead of the failing one land and the failing page reports as a page alone does, with no
page_pack beside it. A page lands only whole: while one of its chunks keeps failing, chunks of it that commit before that one end
nothing. A failed frame is not tried again; its scope is pulled instead, so a page of the scope landing whole ends the
frame's run as well as a later frame landing does. A settling slice's run ends when the scope's settling finishes. A
change of the active replica (a sign-in, a sign-out, a re-identify) ends every run. A `sync_pull` the bounded queue drops
at capacity is not sent again while its run lasts. The pull's `sync_pull_outcome` carries failure_kind http (with
status) for a failed answer; decode for a 200 the engine cannot read; offline, timeout, tls or transport for a request that
got none; the
`sync_pull` kind (sqlite, storage, unloaded, unexpected) where a page chunk or a settling slice of the answer failed;
and, for any other step of the round that fails, sqlite, storage or unloaded in storage and unexpected_admission
otherwise. The status reads apart whether a replica a sign-out kept still holds work (`keptWork`): where a kept
replica cannot be read, the status keeps the kept work it showed while the rest of it moves on, and reports
`sync_kept_work` once until a read of it lands again, with failure_kind sqlite, storage, unloaded (a read of what
its load left out, which fails the kept-work read alone), decode (a stored value that does not parse) or unexpected. Engine and app runtime adapters enqueue static diagnostics through
`BoundedTelemetry`: a serial utility worker invokes the sink outside engine/writer/publisher locks.
At most 128 records wait behind one in flight; overflow silently drops new diagnostics. A blocked
sink cannot delay commits/subscriptions or enter adaptive writer timing.
HTTP owns transport reports; the engine's deadline uses the same invocation
diagnostics to avoid a second report and retains the failure kind in pull/push outcome metrics.

HTTP failures carry method, coarse route family (`/v1/ai`, `/v1/allowance`, `/v1/auth`, `/v1/calls`, `/v1/events`, `/gym/v1`, `/journal/v1`, `/v1/mcp-keys`, `/v1/me`, `/v1/oauth`, `/v1/subscription`, `/v1/sync`, whichever product's, or `/v1/trees`), a static
operation, `failure_kind`, optional numeric status label and `duration_ms`. Duration uses a monotonic
clock through response consumption and decoding. Sync outcomes also cover application of the reply
to the local store. Expected statuses 400, 401, 403, 404, 409, 410, 422, 426 and 429 are product/API metrics,
not Sentry Issues, and so is a sync push's 413, which the engine halves or refuses too-large, the server's own 503
`unavailable` in the sync envelope, and any 503 at the upgrade of sync's live socket, whose body is not read; a bare or foreign
503 (an edge, a maintenance page) is reportable. A deployment without Coach
has no pass door, so a gym Coach send meets a 404 at `POST /v1/ai/passes`: the turn is withdrawn with code `not-found`,
`gym_ask_outcome` carries `absent`, and the room states the unavailable stance with no composer and no retry. Gym
Coach's rounds report through the Coach engine's ports (Coach engine libraries, below).
Gym's REST doors and the AI installation door also take a 503 carrying an allowance refusal code
(`AiAllowance.refusalCodes`) as an expected refusal, and Gym's take one carrying `busy`, the gym service's own for a moment
it cannot serve; any other 503 there remains reportable. Requests through the AI
client keep its rules instead (`AiDiagnostics`, below): a timeout is a lost connection, a metric, and an answer the
client cannot read is filed; the Plan screen's allowance read also files an outage of either door (its row below says
exactly what it tells). The typed allowance state retains partial creation receipts and the editable draft without
an automatic retry. Amounts, reset timestamps and request IDs never enter telemetry.
Offline/DNS/connect failures are metrics, and so is a live socket the server or the network drops with no close
frame, and one the server closes with 1008 once its session ends (`failure_kind` refused); cancellation is quiet. Timeouts, TLS, unexpected HTTP responses and decoding failures are reportable. Sync
files each once per outage: a retry that fails as the one before it did is a metric alone until its operation
succeeds or fails another way. No URL, dynamic identifier, query string, authorization header or response body
enters telemetry.

The promise is **Only you.** Never send journal text, text length, mood or energy values, email
addresses, Apple subjects/tickets/identity tokens, session tokens or response bodies. Apple tickets
live in memory only and are cleared on dismissal, expiry or completion. Product properties pass a finite allowlist of labels;
unknown event names, property names and label values are discarded. Duration, a Coach turn's counts
(`ability_calls`, `refusals`, `answer_bytes`), `sync_inverse`'s (`applied`, `skipped`, `waiting`, `age_ms`, `given_up`) and
`journal_talk_ended`'s (`turns`, `commits`, `bridges`, `reads_failed`) and `journal_talk_recovered`'s (`sessions`, `answered`,
`gone`, `written`) are the only numeric product properties; duration is
clamped to 0–86,400,000 ms and a count to 0–10,000,000, at the filter and again as the queue keeps an event, so each reaches
the intake as a number. Version/build/release metadata is bounded.

The final Sentry send hook removes messages, requests, extras, breadcrumbs, user identity, transaction
and server names, arbitrary tags and custom contexts. It strips exception messages and mechanism
details while retaining compiled exception types, stack traces, release and technical operation tags.
Only bounded technical fields of app/device/OS/runtime contexts and a reconstructed numeric `telemetry.duration_ms` survive.
Device-app hashes, view names and locale are removed. Memory introspection, screenshots, view hierarchy, replay, logs, metrics, tracing, profiling and
MetricKit are disabled. Technical reports contain no product navigation history.

## Product events

The allowlist below covers the app's screens and actions. Property labels accept only fixed values;
status and duration use the bounded numeric rules above. Every row also carries the common
platform/version/build/release/environment properties. The journal asks no mood or energy question on iOS, so no
scale event exists. Journal ink emits `first_run_screen_viewed` with screen `ink_notes` for its automatic first-open
presentation, one note, and `first_run_choice` with action `dismiss_ink` once when writing, a tap, a sheet or a press of
Talk that begins a take lifts it; no ink replay action
is allowlisted. A placeholder that cannot retire at the first keystroke or such a press reports `journal_choice` (kind
unexpected, outside the store's own reports) and shows no line. Write in the bottom bar, a tap on the canvas while today is on the screen and *Write tonight* each open the keyboard with
`first_run_choice` screen journal, action `write`; Done in the keyboard's bar ends it with action `done_writing`, and
*Try again* under a page not saved records action `retry`. A save the phone refuses before it leaves, or the log's
rules refuse, records `journal_save_refused` with its reason alone.

| Area | Events | Properties, as each emitter sends them |
| --- | --- | --- |
| Application | `app_started`, `app_foregrounded`, `app_backgrounded` | common metadata |
| Authentication | `auth_restore` | outcome: anonymous, signed_in, paused, failed |
| Email code | `auth_code_requested`, `auth_code_sent` | method: email; outcome: ok, failed (on `auth_code_sent` only) |
| Sign-in | `auth_sign_in_started`, `auth_signed_in` | method: email, apple; outcome: ok, linked, failed, cancelled (on `auth_signed_in` only, linked following a code link or signed-in attach) |
| Sign-out | `auth_signed_out` | outcome: ok, refused (a sign-out that could not begin, or an answer it could not carry out; the account stays signed in and the reason is the Sign out footer) |
| Introduction | `onboarding_screen_viewed`, `onboarding_skipped`, `onboarding_finished` | page: windmill, roadmap, journal, gym; presentation: first_launch, replay |
| Introduction closed by a door | `onboarding_interrupted` | page: windmill, roadmap, journal, gym (the page it was on); presentation: first_launch |
| Introduction replay | `onboarding_replayed` | presentation: replay |
| First-run screens | `first_run_screen_viewed` | screen: welcome, journal, ink_notes, gym, routines, log, coach, workout, keep, address, code, you, account (the page behind the name in You), adoption, discard_adoption, 23a, 23b, 23c, 24c, 24d, apple_no_account, apple_expired, auth_pending, room_sign_in (the sign-in door a room's own verb opens, Talk's signed-out press among them, or You's *Sign in again*) |
| Choices | `first_run_choice` | screen; action: open_journal, open_gym, open_roadmap (the Roadmap window on Where to start?), dismiss_ink, write, done_writing, keep, close, email, back, change_email, resend, add, discard, cancel, sign_in, sign_out, use_account, create_account, remove_apple, retry. *Sign in again* on a paused account is sign_in on screen you, and closing its step is close on the step's screen. Sign out and the answer to its alert (keep, discard, cancel) are screen you |
| Rooms | `room_switched` | room: journal, gym, roadmap; duration_ms, from the tap to the first frame that shows the new room, at which it is emitted. A switch left before that frame, for another room or as the app leaves the screen, is emitted then with no duration_ms |
| Roadmap Coach, opened | `roadmap_coach_opened` | entry: foot (*Ask Coach*, or Coach's circle beside a step selected, at the foot of the Board or the Graph), step (*Ask Coach* at the foot of a step's page), row (*Ask Coach* in a Board row's long-press menu); finds: ask (a chat to be typed in), turn (the chat of the turn that runs), ready, failed (the chat of a turn that ended out of sight, with an answer or with none). Roadmap Coach §13 |
| Roadmap Coach, a question not asked | `roadmap_coach_ask_refused` | reason: offline (Send with no connection, the question kept in the field), or the access state a turn was withdrawn by before the service admitted it: allowanceUsed, capacityUsed, busy, signIn, update, switchedOff, didNotAnswer. Roadmap Coach §13 |
| Roadmap Coach, a turn | `roadmap_coach_turn` | the engine's turn outcome: state (completed, declined, failed, stopped, interrupted), seat (anon, bound), truncated (true, false: the turn's own, false where it reached no end), code (bounded: the engine's codes and §6.1's, `unknown` past them), ability_calls, refusals and answer_bytes as bounded counts, duration_ms. Never the question, the answer or a result. Roadmap Coach §13 |
| Roadmap Coach, an ability | `roadmap_coach_ability` | name (catalog roadmap/1's ability, `unoffered` for any other), outcome (ok, or the gate's or §6.1's refusal code), one for each call the engine runs, a direct write's one product event. Roadmap Coach §13 |
| Roadmap Coach, Stop | `roadmap_coach_stopped` | common metadata alone, as Stop is pressed on a running turn. Roadmap Coach §13 |
| Roadmap Coach, a photo | `roadmap_coach_picture_added` | source: library, camera, file; emitted once a photo chosen in the composer's attach menu is prepared into the draft. Never the photo, its id, its size or its type. Roadmap Coach §13 |
| Roadmap Coach, a photo not taken | `roadmap_coach_picture_failed` | source: library, camera, file; reason: unloaded (the library, the file or the camera could not hand it over; the composer says the photo could not be loaded), unsupported (it is no photo the phone reads; the composer asks for a supported one). Never the photo or the error's words. Roadmap Coach §13 |
| Roadmap Coach, a photo removed | `roadmap_coach_picture_removed` | common metadata alone, as the photo is taken out of the draft. Roadmap Coach §13 |
| Roadmap Coach, a review | `roadmap_proposal_review_opened`, `roadmap_proposal_words_copied` | the first as Review is pressed on a pending card, with nothing beside the common metadata, or as an applied card opens its record, with decision: applied; the second, with common metadata alone, as *Copy* takes the words a change replaced from the record. Roadmap Coach §13 |
| Roadmap Coach, a proposal decided | `roadmap_proposal_decided` | decision: applied, rejected, stale (Apply, or the review's opening, found its changes out of date), replaced; door: card, review. An Apply that writes nothing tells door and code: roadmap-unavailable (the roadmap still arriving), gone (the roadmap deleted), already-decided (another device decided the proposal first). Roadmap Coach §13 |
| Roadmap room | `roadmap_room_opened` | common metadata alone; emitted each time the room comes to the front, from its window on Where to start?, the room menu or a launch that reopens it. No title, step text, count or id of a roadmap or a step is sent |
| Roadmap Board, completing | `roadmap_board_complete` | door: ring (the ring that leads an Up next row), swipe (the row's leading action), menu (the long-press menu); emitted once the mark is written on the phone. The web's event, with the ring's door added |
| Roadmap step page, opening | `roadmap_board_step_open` | surface: document (a step's page, in the web's word); column: upNext, locked, done, the group the step stands in as its page opens; door: card (a Board row), step (a step's row on another step's page), graph (the selected step's row at the Graph's foot), activity (a row of the roadmap's Activity), link (a link to the person's own roadmap that names the step), band (*Show* beside a line the foot tells once, F.10). Emitted once as the page is pushed, and not when Back returns to it. The web's event |
| Roadmap step page, acts | `roadmap_board_step_action` | surface: document; action: complete (*Complete* at the page's foot) and reset (*Reset* in Complete's place just after, or in the … menu), each emitted once the mark is written on the phone, delete (*Delete Step* in the … menu, as its question opens), openInGraph (*Open in Graph* in the … menu) and copyLink (*Copy Link* there, on a step other people can see); and surface: board with action openInGraph for *Open in Graph* in a Board row's long-press menu, and reset for *Reset* there or a second tap on a ring just filled, which takes the mark back. The web's event, with the Board's surface added |
| Roadmap step page, the workspace | `roadmap_board_workspace` | action: subtaskAdd and linkAdd (Return or the check added a line of the person's own; a link the step shares is `roadmap_board_edit` with links: true), subtaskRename and linkRename (a line renamed where it stands), subtaskToggle (a tap checked or unchecked one), subtaskDelete and linkDelete (*Delete* on a line of the person's own), noteSave (the check saved the note) and noteDelete (*Delete Note* answered), each emitted once the act is written on the phone. The web's event and its actions but its undo, with the renames and noteDelete the iPhone's own. No subtask's words, note's text, link's title or address, count or id is sent |
| Roadmap room, deleting | `roadmap_board_delete` | step: confirm (the delete question answered *Delete Step*, or *Delete N Steps* for several), cancel (the question closed unanswered), delete (the step's delete is written and final, with door: swipe, menu on the Board, page on a step's page and bulk for the steps chosen on the Board, deleted as one gesture); view: board on every row. On the Board the question's opening emits nothing; on a step's page it is `roadmap_board_step_action` with action delete. The web's event, whose held is this one's delete, with the page's door added |
| Roadmap room, its roadmaps | `roadmap_sheet` | step: switch (a roadmap chosen became the open one, with door: menu for the title menu, list for All Roadmaps, folder for a folder's page; choosing the open one emits nothing), open (All Roadmaps pushed on the stack), search (the first search of All Roadmaps in one visit), new (the New Roadmap sheet opened, with door: list, folder for + on a folder's page, or empty for the room that holds no roadmap), details (Roadmap Details raised from the title menu), rename (a name committed in Details and written; a name left as it was, or emptied, emits nothing). The web's event of its roadmap sheet and switcher, with the iPhone's doors |
| Roadmap room, a roadmap made | `birth` | door: blank (a name alone), import (a plan pasted through *A Copied Plan*), file (a plan read from *A File*); count: 0, 1, 2-5, 6-20, 21+, the steps it was planted with as a bucket; emitted once the roadmap and its steps are written on the phone, before a plan's done marks. The web's event, its door for its `import` and its bucket under `count` for its `steps`, without its `local`: the iPhone's does not say whether the phone was signed in |
| Roadmap room, New Roadmap's plan and its leaving | `roadmap_board_create` | step: read (a plan read back, with door: import or file), clear (*Clear* back to *Start from*, with the plan's door), unread (door: file, a chosen file the phone could not open, or with reason: too_large one past the 2,000,000 bytes it reads, or an importer that handed back none, each said in the footer, a file by its name, which no event carries), cancel (the sheet's *Cancel*, or the sheet sent away, with door: blank, or the door of the plan read back). The web's event and its words for a start; the web's own page tells no read, clear or unread |
| Roadmap Board, Paste Steps | `roadmap_board_create` | door: paste; step: open (the read-back raised over the open roadmap, from the held + or from Roadmap Details, with view: board or graph), saved (*Add* wrote the steps, with view and count: 0, 1, 2-5, 6-20, 21+, the steps as a bucket), refused (*Add* the domain refused, with refusal: its kind, the read-back staying open and saying why), cancel (the read-back closed with nothing written), unread (nothing read back, with reason: empty for a clipboard that holds no text or a text that lands no step, denied for a paste the person did not allow), settings (*Settings* beside the foot's line of a paste not allowed). The web's event and its door for a paste; unread and settings are the iPhone's own. No text of the paste is sent |
| Roadmap New Step | `roadmap_board_create` | step: open (New Step opened, with door: foot for the + at the room's foot, empty for *New Step* on a roadmap with no step, find for *New Step “…”* where Find matched nothing, and menu and page for *Add Next Step* in a Board row's long-press menu and in a step page's … menu, and view: board, or graph for the + under the Graph; a roadmap at the registry's cap opens nothing, says so on the control tapped and emits `roadmap_write_refused` instead), resume (it opened on words the phone kept, with its door), saved (*Create* wrote the step with what it requires and opens, with column: upNext or locked, the group it landed in), cancel (closed with no description typed, with its door) and discard (*Discard Step* answered, with its door). A sheet put away with its words kept, by a followed link or another account, emits none of these. The web's event and its steps; foot, menu and page are the iPhone's doors, and resume its own, and a step's doors are never blank, which names a roadmap's start |
| Roadmap step page, editing in place | `roadmap_step_edit` | step: start (a field of the page took the keyboard), resume (the page opened on words the phone kept, or took them once a read that had failed answered), cancel (the cross, or Back, let go of what was typed without a question), discard (*Discard Changes* answered); door: page, or menu for a step's Details raised from a Board row. The web's event of its editor, without its field, with resume the iPhone's own |
| Roadmap step's Details | `roadmap_step_edit` | step: open (*Edit Details* in the page's … menu, door: page, or *Edit* in a Board row's long-press menu, door: menu, raised them) and close (their check, or sent away) |
| Roadmap step, an edit saved | `roadmap_board_edit` | step: saved; name, description, kind, prerequisites, opens and links: true or false, whether that part of the step changed (prerequisites for what it requires, links for the links it shares). Emitted once each write is on the phone: the check's one gesture, or a pick in Details, which is written at once. The web's event, with opens and links added |
| Roadmap room, deleting a roadmap | `roadmap_deletion` | step: ask (the question opened, with door: details for the last row of Roadmap Details list for a row's swipe in All Roadmaps and folder for one on a folder's page), confirm (answered *Delete Roadmap*), cancel (closed unanswered), delete (the delete is written and final, with the door and openers, read as the answer is given: some where a step of another roadmap opens it or a roadmap under it, none otherwise, unknown while the phone has yet to read a roadmap of the person's, when the question states no count). The web's event tells held and undo alone, and its openers label on `roadmap_sheet` (step: delete, door: switcher), so a dashboard joins its held with this one's delete |
| Roadmap room, folders | `roadmap_folder` | step: open (a folder's page pushed, with count), new (*New Folder*'s alert raised, with door), taken (its name, or a rename's, was another folder's and the alert came back, with door), create (a folder made, with door; from the Move sheet its roadmap is filed in the same write), rename (with door), move (a roadmap put in a folder or in none, with door and place: folder or none), ask (*Delete Folder*, with door and count; a folder with no roadmap and no guide goes at once), cancel (its question closed unanswered, with door), ungroup (*Delete Folder Only*, with door and count) and delete (the folder and its roadmaps gone, with door, count and openers: some where a step elsewhere opened one of them, none, or unknown as `roadmap_deletion` says, read as the question opens) and gone (the folder being renamed was deleted by another device, which ends the rename, with door); door: list (All Roadmaps, + or a folder's row), folder (the folder's page), move (the Move sheet) or details (Roadmap Details' Folder); count: 0, 1, 2-5, 6-20, 21+, the roadmaps in the folder as a bucket. Each act is told once it is written on the phone. The settling of two folders of one name tells nothing. The web's event, with `count` for its `roadmaps` and `place` for its `to`. No name, guide or id is sent |
| Roadmap room, the view changed and the Graph opened | `roadmap_view_switch` | view: board, graph, the view the bar's button gave the open roadmap, and graph also when a roadmap opens on its Graph, as the room first comes to the front (the room reads the copy as the app starts, and tells nothing of it before), at a first read that ends after that, from the title menu or All Roadmaps, or as another takes the place of one gone; steps: 1-100, 101-1000, 1001-5000, 5001-10000, the roadmap's size as a bucket, on each event whose Graph comes up, once as it comes and not as it draws again. The Graph of a roadmap with no step is not offered. The web's event, with steps added; the web tells a roadmap opening on a view as its own `roadmap_view_open` |
| Roadmap Graph, Next | `roadmap_whats_next` | step: open (*Next*, at the Graph's foot while no Up next step is in view, held for the list of them), pick (a tap on *Next*, which takes the first, or a step chosen from its list, which is then selected and brought to the centre of the canvas); count: 0, 1, 2-5, 6-20, 21+, the roadmap's Up next steps as a bucket. The web's event without its close: the system's menu tells the room nothing when it closes with no step chosen |
| Roadmap Graph, Fit | `roadmap_graph_fit` | step: open (*Fit* pressed, offered while part of the roadmap is out of view: the camera goes to the whole roadmap). The iPhone's own: the web tells nothing of its camera |
| Roadmap Board, Find | `roadmap_board_search` | what: words (emitted once for each words Find looked for, at the search key or as Find closes on words not yet told, by its own close, the Graph shown or another roadmap opened) or kind (a kind chosen under Find's field, which narrows what Find lists until it closes). The web's event, with what added. Find's words and the kind are never sent |
| Roadmap Board, the order | `roadmap_board_sort` | sort: roadmap, newest, oldest; emitted when *Order* in Roadmap Details chooses another order. The web's event |
| Roadmap Board, a group's list | `roadmap_board_group` | column: locked (*Show All* under the nearest Locked steps) or done (the Done line at the Board's end), the group whose whole list was pushed. The iPhone's own: the web lists every group whole |
| Roadmap Board, several steps | `roadmap_board_select` | step: start (with door: menu for *Select* in a row's long-press menu, title for *Select Steps* in the title menu), end (with via: done for the checkmark, act once Recolor or Delete N Steps ended it). The web's event, with the iPhone's doors |
| Roadmap Board, an act on several steps | `roadmap_board_bulk` | step: recolor (Recolor wrote every step chosen) or delete (their delete is written and final), each with count: 1, 2-5, 6-20 or 21+, the steps as a bucket; and step: delete_refused with reason: last_root, as *Delete N Steps* is tapped over a choice that holds every starting step, or its question is answered once a sync has left the choice holding every one, which it says on itself. The web's event |
| Roadmap Kinds | `roadmap_kinds` | step: open (the list pushed, with door: details for *Kinds* in Roadmap Details, or raised as a sheet with door: form for *Edit Kinds…* in the Kind row's menu, in Details and in New Step), kind (a kind's page pushed), confirm (a kind's delete question answered *Delete Kind*), cancel (the question closed unanswered), close (that sheet closed). The iPhone's own: the web edits kinds in a legend panel. A kind's edits are `roadmap_board_edit` with step: saved and legend: add, rename, describe, recolor or remove, the web's event of its legend, emitted once each act is written on the phone |
| Roadmap Activity and History | `roadmap_activity` | step: open, with surface: activity (the roadmap's Activity pushed in Roadmap Details) or history (a step's History pushed from its page's … menu) and read: loaded (the domain's read of the phone's copy gave rows) or empty (it gave none, as on a roadmap with no step), emitted once as the screen is pushed; step: unfold, with surface: activity and count: 2-5, 6-20 or 21+, the steps a fold holds as a bucket, as a fold of steps added at once is opened. A row of Activity that opens its step is `roadmap_board_step_open` with door: activity. The iPhone's own: the web's Activity is a panel its verbs tell as `roadmap_verb` |
| Roadmap Guide | `roadmap_guide` | step: open (*Guide* pushed in Roadmap Details, with door: details, view: board or graph, the view Details rose over, and above: none or some, whether guides from above apply, those of the roadmaps above and of the folder; a folder's guide, from its menu, with target: folder on every step and door: list or folder on its open), edit (a draft began, with via: edit for the bar's *Edit*, add for *Add Guide*), save (*Save* wrote the draft, with outcome: saved, or cleared for a blank draft, which removes the guide, and length: 0, 1-500, 501-2000, 2001-4500 or 4501-5000, the saved guide's length in code points as a bucket; or outcome: failed with the draft's length and reason: refused where the domain refused the write, device where the phone's commit failed, account-changed where a sign-in or a sign-out overtook it and nothing was written), conflict (after a save of a draft begun from a guide another device has since replaced, which the save writes over), tooLong (the draft went past the guide's 5,000 characters, once each time it goes over), cancel (*Cancel* left an unchanged draft, or Details closed over one), discard (*Discard draft?* answered *Discard*), gone (a folder deleted by another device under a changed draft of its guide, told once) and copy (*Copy*, which stands in *Save*'s place from then on). A save is emitted once the write is on the phone, and the door's own `roadmap_write_refused` with write: guide tells a refused save too. The web's event, with the iPhone's doors; the guide's text, its count of characters and any id are never sent |
| Roadmap room, its first read | `roadmap_first_read` | step: shown (the room's first read of the phone's copy has run half a second and its spinner shows), ended (that wait ended, with outcome: read for a roadmap or none shown, failed for *Couldn’t load this roadmap*, left for the room put away while the read was under way). A first read that ends within half a second tells nothing, and a roadmap gone into that waits for its read tells none. The iPhone's own |
| Roadmap link opened | `roadmap_link_opened` | address: share (the share's `/t/<id>`) or app (the app's `#/app/<id>`, on the site's root or the Roadmap room's `/app/roadmap`), the claimed form the system handed the app; target: roadmap, step (the address names a step) or none (a claimed address that names no roadmap, or one off the site's origin, which opens All Roadmaps); mine: true where the roadmap is the person's own and opens in the room, false where it raises a cover; none carries no mine. With mine: true, outcome: ok (the link landed on the step's page, or on the Board where it names the roadmap or a subtree of it), unknown-step (the roadmap opened on its Board, holding no such step) or unknown-roadmap (the roadmap went from the person's list before the room could show it, and the link landed nowhere), emitted once the room shows the roadmap, or overtaken (another door took the room first: a roadmap chosen, Coach's review bringing one up, a later link, or a door onto another room: the workout, an intent or a quick action), emitted when it does; otherwise emitted once the room has read the phone's copy and followed the link. A link that comes while the account is changing, before the person's list has arrived, while a form holding the person's words asks first, or while the engine pulls and its pull may bring the roadmap or step its own-form address names, waits and tells nothing until it is followed, unless a later door overtakes it while it waits, in the shell or in the room: then it is told with outcome overtaken and no mine, as whose roadmap it names is not known yet. No address, id, title or name is sent. The iPhone's own: the web opens a link as a page load |
| Roadmap shared roadmap's cover | `roadmap_cover` | step: open, with read: loaded (the roadmap on the Graph with its owner's progress), seeds (the roadmap with its steps' own seeds, the read of its owner's progress having failed), missing (with a connection, the phone can neither read nor hold it: *This roadmap can’t be opened*), offline (Windmill cannot be reached, no network or a server that answers none of the engine's requests, and no copy on the phone: *Needs a connection*) or failed (the phone's copy of it could not be read: *Couldn’t load this roadmap*), once a cover, as it first shows something; step: close, with reason: closed (its close button), forked (its fork's copy opened in the room), copy_late (the copy did not arrive within fifteen seconds; the room opens it when it lands) or replaced (another link, or the same one found the person's own after a sign-in). A step page pushed on the cover is `roadmap_board_step_open`, its *Copy Link* `roadmap_board_step_action` with action copyLink, and the bar's view button and Find tell as the room's do. The iPhone's own: the web tells a reader's room as `roadmap_view_open` with role reader |
| Roadmap Fork | `fork_attempt`, `fork_claim` | mode: instant, the web's word for a fork asked of one roadmap rather than from its gallery, which every fork on the iPhone is. `fork_attempt` as *Fork Roadmap* is tapped, then again with outcome: signed_out (the phone has no session it can send as, signed out or while the session waits to be renewed: the shell's sign-in rose over the cover, before any request), unauthenticated (the request found no session to send, or the server answered 401: the sign-in rises), offline (the request found no connection), refused (the server's refusal: a roadmap the person may not read), busy (the server answered 503) or failed. A sign-in closed with no fresh session ends the fork; a fresh one follows the link again, and the fork runs, telling `fork_attempt` anew, once the roadmap is still someone else's. `fork_claim` once the server answers the copy, which the room opens when it arrives. With no connection the cover's *Fork Roadmap* is dimmed, and a subtree's cover has none; neither tells anything. The attach list's *Fork Roadmap*, over a pasted link to someone else's roadmap, tells the same: offline once tapped with no connection, which its band says, and signed_out where *Sign In to Fork* raises the shell's sign-in; its copy heads the person's roadmaps once it arrives. The web's events and their instant mode; the web's browse mode, a fork from its public gallery, the iPhone never tells, since it carries no gallery (Roadmap on iOS R-16) |
| Roadmap Share | `roadmap_verb` | verb: share; step: open (the title menu's *Share* raised the sheet over a root, in a roadmap gone into too), publish and private (the switch turned on or off and written on the phone, once a change, with outcome: ok, or failed where the domain refused the write or its commit failed, the switch then standing where the copy holds it; a turn that changes nothing tells nothing), link (*Share Link* pressed, handing the address to the system's share sheet), copy (*Copy Link* put it on the pasteboard), each of the two with sent: now where Windmill is heard to hold the roadmap as the sheet shows it, so the link opens, later where the phone holds a change of its visibility Windmill has not been heard to hold, no sent where the phone's copy could not be read; sign_in (*Sign In*, signed out, opened the shell's sign-in over the sheet). On a shared roadmap's cover the title menu's *Share* tells link with role: reader and no sent, as the system's share sheet comes up with the address; one that does not come up tells nothing. Signed out or with no connection the switch is dimmed and tells nothing. The web's event and its publish and private steps; open, link, copy and sign_in are the iPhone's own, the web telling a copy as `link_copy` and a failed one as this event's copy with outcome failed. No address, title or id is sent |
| Roadmap Export | `roadmap_export` | step: open (Export in Roadmap Details handed the roadmap's file to the system's exporter); outcome: saved (the person chose where the file landed and it was written), cancelled (the exporter closed with nothing saved) or failed (the system could not write it, also reported as `roadmap_export`). The web's event with its outcome done told as saved, cancelled and failed; step: open is the iPhone's own. The file's name and text are never sent |
| Roadmap, going into a roadmap a step opens | `roadmap_tree_open`, `roadmap_subtree_open` | door: swipe (a Board row's leading *Open*), step (the step page's Roadmap or Subtree row), foot (*Open Roadmap* or *Open Subtree* at the page's foot); view: board, graph, the view of the roadmap gone in from; `roadmap_subtree_open` for a subtree the step gone through owns, with role: owner, and `roadmap_tree_open` for a roadmap, subtrees included, the step's pointer opens. Emitted as the roadmap's room is pushed on the stack, in a roadmap gone into too. The web's events, with the iPhone's doors |
| Roadmap, coming back from a roadmap gone into | `roadmap_tree_back`, `roadmap_subtree_back` | `roadmap_subtree_back` with role: owner, as the going in was told; emitted once a going in, as its room leaves the stack: by the system's Back, by its long-press menu, or with the screen it was gone in from, as when another roadmap opens; one Back past several rooms tells each, the deepest first. The web's events |
| Roadmap, attaching a roadmap to a step | `roadmap_tree_attach` | step: open (the attach list pushed, with door: details from the Roadmap row of a step's Details, form from New Step's, page from *Choose Roadmap* at the foot of a step's page), paste (a copied link pasted, with outcome: own, one of the person's roadmaps, which is chosen, or where a step here would close a loop with it, chooses nothing and discloses its row with the reason; readable, someone else's they can read; unreadable, none they can read, or no roadmap named), fork (*Fork Roadmap* or *Sign In to Fork* tapped, beside `fork_attempt`), attach, change and detach (written: with mark: kept where the step holds a Done mark the roadmap sets aside or gives back, none otherwise; or by *Create*, with door: form); an attach or change also with target: root for a top-level roadmap, subtree for one under another. The list's Find, opening or closing a roadmap's rows, and a tap on a dimmed row tell nothing. The web's event, with the iPhone's doors; its retry is the web's alone, since the iPhone's list reads the phone's copy |
| Roadmap Graph, a step selected | `roadmap_graph_select` | column: upNext, locked, done, the group the step stands in; emitted when a tap on the canvas selects a step other than the one selected. A tap on empty canvas, which selects none, emits nothing. The iPhone's own: the web opens a step on the tap |
| Roadmap room, a refused write | `roadmap_write_refused` | write: mark (Complete, Reset, and the done marks of a plan planted), DeleteNode (a step's Delete), createRoadmap (Create, blank or from a plan), ImportSubgraph (Paste Steps' *Add*), title (Rename), visibility (Share's switch), deleteRoadmap (Delete Roadmap), CreateNode (New Step's *Create*, and New Step or Paste Steps refused at the registry's cap before anything opens), EditNode (the check on a step's page, a line added with Return, or a pick in Details), draft (the phone keeping words not confirmed, or letting them go), workspace (a subtask checked, or a subtask or a link removed), note (the note's save), BulkRecolor and BulkDelete (Recolor and Delete N Steps on several steps), and AddKind, RenameKind, DescribeKind, RecolorKind and RemoveKind (the acts of Kinds), guide (the Guide's *Save*), createFolder, changeFolder (a folder's name or its guide), fileRoadmap, deleteFolder, ungroupFolder and settleFolders (the acts of folders), coachWrite (a direct write of Coach's), coachDraft (the phone keeping words typed to Coach and not sent, or letting them go), pointer (a roadmap attached, changed or detached on a step's page); refusal: the domain's kind, invalid, gone, taken, tooLarge, full, roadmapGone, unreachable, notARoot, stepOpensARoadmap, depthLimit or other; startingStep where the room keeps a roadmap's one starting step. A limit the boards word (startingStep, full) is said on the control that met it, or at the room's foot where a write met it with no control to say it on; words of a step that were refused say so over the keyboard and stay; the attach list says why a choice was refused under the list; any other shows nothing. The web's event |
| Roadmap room, a change that met one made elsewhere | `roadmap_landing` | rule: follows (a step the person made or linked now follows something else, past a step another device deleted before their change landed) or cameBack (a step their change brought back); place: band (the room's foot, or the band of a step's page, drew it, 10.2 and 10.4) or step (the step's page showed it under its status row before its band was drawn, 10.3). Emitted once a line, the first time either is on screen, as the phone lets the line go from its note; a later visit is quiet. The band is offered a line only while the room stands on screen in the foreground with no sheet of the shell's over it and nothing else is told at the foot; it is drawn, and the line told, only where the person can see it: not while the screen's foot is away (a field holding the keyboard, steps being selected, a subtask or a link being added), and on the room's own screens not under a sheet or a cover the room raised. The web's event and its rule, with the iPhone's places. No step's name, title or id is sent |
| Roadmap room, a change that cannot land | `roadmap_write_cannot_land` | reason: roadmapDeleted, capFilled, accessEnded, noteTooLong, stepDeleted, the domain's (`CannotLand`). Emitted once for each step's words that lost their step or their roadmap elsewhere, and once a notice of roadmap's the domain lists, Set Aside's or one with no words of the person's that it does not show, however often the engine republishes it: the phone keeps the ids of the notices, and of the steps, it has told while it still holds them (`roadmapToldNotices`), never what they hold. The web's event |
| Roadmap Set Aside | `roadmap_kept` | step: open (the title menu's *N Set Aside* raised the list, with count: 0, 1, 2-5, 6-20, 21+, its changes as a bucket), copy (a change's *Copy*, in its … menu or its swipe, with door: menu or swipe, reason and outcome: copied, its words on the pasteboard), discard (a change's *Discard*, asking nothing, with door and reason, once the engine let its notice go; one the engine no longer held leaves the list and tells nothing), ask (*Discard All* asked, with count), cancel (that question closed unanswered) and discardAll (answered *Discard All*, with count: the notices the engine let go, as a bucket; none let go tells nothing). The web's event and its steps, with the iPhone's doors and its one question for all; the web asks once a change. No change's words, title, roadmap or id is sent |
| Appearance | `appearance_chosen` | appearance: light, dark, system; emitted when You changes it |
| Update required | `client_update_required` | Android's vocabulary: state: shown with status: 426 once the alert is on screen; action: update (Get the update, from the alert or You), keep (Keep working on this phone); outcome: failed when the destination could not open. trigger: sync (the engine's flag), sign_in (a 426 at sign-in) on every row. Dismissing the could-not-open transient emits nothing |
| Adoption | `room_adoption_answered` | room: journal, gym, roadmap, one event for each room the one answer covers; action: add, discard; no counts or identifiers |
| Returning on a new phone | `sign_in_restore` | stage: started (a sign-in from Where to start? brings rooms back), room_opened (the room last written to opens: its records are in, the connection or session is lost, or nothing lands for 10 s), complete (every room's records are in); no counts, names or rooms. Restore failures report through the sync engine's existing `sync_pull` boundary |
| Delete account | `account_delete` | state: shown (the page opens); outcome: ok (closed and gone from this phone), failed (the request, the phone's flush, sign-out or discard failed, another account change was running, or a 401 after the confirm, when the phone discards the account and lands on You signed out), cancelled (Cancel or Back). No email, id or count. A failure other than offline reports to Sentry under `account_delete`: the request's own boundary, or failure_kind keychain (no session token), flush (a room could not save first), unexpected (the sign-out), and unexpected for the discard the phone owes once the account is closed, which it retries on Try again and at the next launch; a store failure of that discard is the engine's `storage_write` alone |
| Gym screens | `gym_screen_viewed` | screen: routines, routine, routine_editor (once a visit to the editor, however often the picker pops off it), routine_movement_editor (the movement form: name, equipment, targets and rest), routine_movement (the Add movement picker), movement, log, on_this_phone (the list On this phone opens), session, fix_set, record, bodyweight, weigh_in, session_share, coach, history, notes, note, review (the Routines row's proposal sheet), connected_log, connected_log_guide (How this works), sources (What Coach read), workout, edit_sets (the workout's Edit sets sheet), receipt |
| Outside the app | `gym_activity_set_logged`, `gym_activity_offer_refused`, `gym_intent_opened` | surface: activity (the Live Activity's *Log set*), control (the workout control in Control Center), shortcut (an App Shortcut) on every row; `gym_activity_set_logged`: a set logged durable on the phone, with moved_on: true where it completed its movement's plan and moved the rack on to the next movement waiting on a set, false otherwise; `gym_activity_offer_refused`: outcome: refused (the rack had moved past the offer, or a rule of the log refused the set, and the logger opened), failed (the phone could not save the set and the logger opened, or Windmill could not start to log it and opened instead), absent (a *Log set* shortcut found no workout open); `gym_intent_opened`: intent: start_workout, open_workout (Windmill opened on Routines or on the logger, a *Log set* shortcut with nothing on offer included) |
| Home Screen quick actions | `quick_action` | item: write (*Write tonight*), start (*Start ‹routine›*, which also records `gym_session_started` when the workout begins), open_workout (*Open workout*); once per item chosen, from a cold start or the background. The routine's name is never a property. |
| URLs of the app's own scheme | `app_url_refused` | no properties: a `windmill://` URL handed to the app that names no door (any host but workout), which opens nothing; the URL and its host are never sent. |
| Coach routine setup | `gym_setup_step` | screen: coach, or receipt for the phone's first signed-out receipt's Keep it (action: keep); action: shown, screenshot, build_manually, drafts_rejected (Reject on the drafts card), save_routines (outcome: failed, when a signed-out result cannot be saved on the phone), routines_saved (after Apply and its durable receipt), open_routine, keep_routines, photo_selected, photo_removed, sign_in (a recovery's Sign in, or the one under a signed-out answer whose call needed the account), connect (the cap's Use your own AI agent). Legacy draft actions remain decode-compatible. No chosen option, goal, program text, image, amount or routine name is sent. Storage failures use the existing static gym_read/gym_action boundary. |
| Training | `gym_session_started`, `gym_set_logged`, `gym_session_finished` | screen: workout; outcome: ok (for `gym_session_finished`, the phone's finish), and refused for a Finish the phone refuses or cannot save; `gym_session_finished` refused with trigger: sync is the server's refusal of a finish the phone predicted, once per refused finish |
| Hidden workout | `gym_hidden_workout` | action: hide when the lifter hides the open workout (*Hide Workout* in the menu under its name, *Build my routine* on a first workout, or a door out of the workout from Coach over it: You, Keep, a routine Coach made, *Build my own*); action: open with door: accessory (the tab bar's accessory, iOS 26) or row (The log's Hidden row, iOS 18) when the lifter brings it back. A return the room cannot make records nothing and leaves the band's *Gym could not restore this workout. Try again.* |
| Routines | `gym_routine_saved` | screen: routine_editor; action: create, update |
| Workout rack adjustment | `gym_workout_adjusted` | screen: workout; field: weight, reps; outcome: ok, failed, refused — once per save of a burst of taps, with what the save came to (refused when the log refuses it or an account change is under way). No numeric value is sent. |
| Workout load typed | `gym_workout_load_typed` | screen: workout; action: open (a tap into the rack's numeral raised the decimal pad), land (the pad let go after its keys changed the load; a pad let go unchanged sends nothing). The load's save reports as `gym_workout_adjusted` field: weight, and its failures under the rack's existing gym_action boundary. No numeric value is sent. |
| Workout movement picker | `gym_workout_picker` | action: open, select, cancel; selection outcome: ok or refused. A refused addition keeps the picker open. No query, movement name, identifier or set value is sent. Existing read/write failures report under gym_read/gym_action. |
| Workout rest target | `gym_rest_target_reached` | screen: workout. Once per rest, when the selected movement's since-last-set clock reaches its rest target (the plan entry's rest, else the rest preference) while the workout is on screen; a rest without a target never sends it. No duration, target, movement or set value is sent. The one light impact it plays is not reported. |
| Workout plan edits | `gym_workout_plan_changed` | action: retarget, add_set, remove_set, swap, add_movement, remove_movement, rest — one event per kind of change a save makes (Edit sets' ✓, Swap, Add movement, a removal from This workout or Edit sets); outcome: ok, refused (the log refused it — a movement with a logged set, a plan changed elsewhere, a finished workout — or the workout could not take an edit then), failed (the phone could not save it); door: workout (the lifter's edit; an applied Coach workout change is `gym_proposal_outcome` target: workout). Storage failures report under the existing gym_action boundary. No movement, target, load, reps or rest value is sent. |
| Receipt plan save | `gym_receipt_plan_saved` | outcome: ok (Done with *Save to ‹routine›* on saved the plan to the routine), refused (the routine changed since the start, or the log refused the save), failed (the phone could not save it); nothing is sent with the switch off. Storage failures report under gym_action. No routine name or change count is sent. |
| Exercise editor | `gym_exercise_updated` | screen: movement; action: rename (only the name changed), equipment (the equipment or the dumbbell count changed); outcome: ok, refused, failed. No exercise name, weight, quantity or identifier is sent. |
| Coach navigation | `gym_action` | screen: coach or history; action: new_chat, view_answer, open_conversation, delete_conversation; door on new_chat: tab, history, handoff, new_chat, workout (Coach opened over the open workout); outcome: ok, failed or refused. Archive failures use static gym_read/gym_action reports. No conversation text, photo, owner, thread or request identifier is sent. |
| Coach | `gym_ask_started`, `gym_ask_outcome`, `coach_turn`, `coach_ability` | screen: coach. `gym_ask_started` once a turn is recorded on the replica; `gym_ask_outcome` once it ended or was refused: answered (completed), cancelled (stopped), refused (declined, a refusal before the first round that names no cap, or the local admission of a log still arriving), failed (failed or interrupted), capped with cap: allowance (an allowance code, before the first round or ending a later one failed) or daily (the AI service's `rate_limited`, `busy` or `paused`), absent (a deployment without the pass door), offline (a send held back with no network); duration_ms. `coach_turn` once per turn the engine ran, from its telemetry port (gym Coach on the AI service §11), as the turn's record took its end: state (completed, declined, failed, stopped, interrupted), seat (anon, bound), code (the AI service's code or the engine's own a turn ended or was withdrawn on — `host-fault` where the host failed or the record refused a write of the turn's own and the turn ended `failed` in its place — bounded to the label set, `unknown` for any other; none on an interrupted turn the connection or the seat ended), rounds, ability_calls, refusals and answer_bytes as bounded counts, answer_bytes the UTF-8 bytes of the text the message holds, duration_ms. `coach_ability` once per ability call the engine ran: name (the catalog name, `unoffered` for one the profile does not offer), outcome (ok, or the refusal code: the gate's one-proposal, one-note, not-offered, invalid-input, seat-required, coach-turn-volume and stopped, and the executor's seat-required, invalid-arguments, refused, load-floor, load-bound, removes-differ, result-too-large). Never the question, the answer, a result, a picture or an id. |
| Proposals | `gym_proposal_outcome` | screen: coach (the card in the conversation, or the Routines row's sheet, whose toolbar Apply and Reject row record the same events); target: workout (a change to the open workout, decided on its own card, which records apply or reject as decided, refused or failed and no stall or retry) or routine; action: apply, reject (Android records the same turn-down as dismiss), retry; outcome: decided, refused, failed, stalled, ok, offline (a decision is decided when the log took it, refused when the phone's rules refuse it, as a target past the load bound or under its movement's load floor, and failed when the log refused it, stalled once a launch when unanswered after 15 seconds, however many Try agains then wait, with no action when the queue cannot be read; action retry is a Try again on a decision still queued, ok when the log took it, offline when its push got no answer — no network, a refused connection, a deadline — and failed when the log answered with a failure; a Try again after the log refused an Apply decides afresh and records apply). Failures report under `gym_action`; offline is this event, never a Sentry Issue |
| Connected log | `gym_connect_tool` | action: connect, manage (Connect a tool, a connected credential's row); outcome: ok, failed (whether the browser opened) |
| Gym actions | `gym_action` | screen: gym, session_share, history, workout, log, session, on_this_phone, review (the Remove that a connected tool's routine removal asks before, on its proposal sheet; Remove routine then records the Apply's `gym_proposal_outcome`); outcome: ok, refused, failed, cancelled. Receipt Share uses action share. Destructive confirmations use action discard + state shown, then action cancel + outcome cancelled on dismissal; committed removals use their existing outcome. No action payloads |
| Log moments | `gym_moment_opened` | no properties; a new-best moment on the log opened its Record |
| Weigh-in entry and history | `gym_action` | screen: log; action: open with item weigh_in for new entry, fix with item weigh_in for correction, inspect with item bodyweight for the chart. Deletion uses screen weigh_in, action discard, outcome saved, refused or failed at the shared write boundary; no date, weight or identifier is sent. |
| Weigh-in form | `gym_action` | screen: weigh_in; action: open, apply or cancel with item date for the staged native calendar; cancel with outcome cancelled for the form; create/update with outcome saved, refused or failed for persistence; fix with outcome refused for validation. No selected day or measurement is sent. |
| Workout receipt | `gym_screen_viewed` | screen: receipt. Coach, Done and Keep retain their existing events. |
| Open workout discarded | `gym_action` | screen: workout; action: discard with state shown for the question, then cancel with outcome cancelled when it closes unanswered. A discard is one act, reported as screen gym with outcome ok or refused, and sends no `gym_session_finished`; a storage failure reports under gym_action. |
| Routine editing | `gym_action` | screen: routine_movement_editor; stage with outcome ok or refused (the account changed, the routine is full), cancel with outcome ok. The routine_movement picker records cancel with outcome ok. Outer routine_editor create/update records saved, refused or failed; cancel records ok. The atomic save reports unexpected failures through gym_action. No name, equipment, target value or identifier is sent. |
| Import recovery | `gym_import_recovery` | Android's vocabulary: action: inspect, fix, keep, retry, discard; state (a screen opening only): opened; outcome (a commit or a close only): completed, cancelled, and the iOS-only refused, failed; reason, iOS-only: session-open, session-overlap, id-taken, bad-instant, too-many-sets, invalid-set, unknown-exercise, session-finished, unsent, other |
| Writing | `journal_line_saved` | day_kind: today; emitted after a changed body with non-whitespace text saves |
| Refused save | `journal_save_refused` | reason: too_large (over the page's byte limit, refused on the phone), invalid, other (the log's refusal), page_changed (a save of Journal Talk's guarded by the page as last saved, a recovery's, which found it changed between its read and its save); never the page |
| Page menu | `journal_page_menu` | an earlier page's menu, held open from its date, or VoiceOver's actions on that date: step: copy, ask (Delete Page raised its question), cancel (the question left unanswered) or confirm; outcome, beside confirm alone: ok (the page is gone, or already was), refused (the log's rules refused it) or failed (the store did not take it, also reported under the operation `journal_delete`). Never the page, its day or its length |
| Echo sheet | `journal_echo_ink` | action: open, close, back |
| Echoes | `journal_echo_shown`, `journal_echo_reader_opened`, `journal_echo_opened`, `journal_echo_useful`, `journal_echo_dismissed` | no properties |
| Journal Talk, refused | `journal_talk_refused` | reason: the row of [Journal Talk](foundation/journal-talk.md) §4 that held, signedOut (signed out, or a session refused), offline (no connection, or no pull since launch that brought the journal's scope to its head within `OPEN_WAIT` of the press, or for a quick open before its wait for `started`, BRIDGE_WAIT from the touch, ran out, §5.1 step 1), updateRequired, noWindmillOne (where the account may buy Windmill One on this phone, the press then opens the Windmill One screen once the finger lifts, and the screen's own `subscription_buy_shown` and purchase events follow, as they do from Coach's *Get Windmill One*), notFunded, allowanceUsed, anotherRequest, busy, off, defect or microphone, or notTurnedOn (Talk not yet turned on, held after every other row and before the microphone's prompt; its answer is the ask to turn Talk on, [AI consent](design/ios/ai-consent.md)); phase: before (at the press, or before any live door had opened, as a quick open whose wait for `started`, BRIDGE_WAIT from the touch, ran out during its check) or during (the live door refused a take the check let open, before it said `started`); code: the code that made the row hold, one of busy, rate_limited, paused, funding_required, subject_exhausted, concurrency_exhausted, accounting_unavailable, provider_unavailable, provider_failed, invalid_request, conflict, too_large, idle, went_away, session_limit, restarting, pass_missing, pass_signature, pass_audience, pass_malformed, pass_expired, client-update-required, unauthenticated, invalid_installation, device_bound, unavailable, anonymous_ai_unavailable, not-found and invalid-answer, `other` for a code the client does not know, absent where no code did; open: quick where the press opened the microphone at the touch, before its check (D-7), so the check or the door refused a take that had heard, slow where the microphone never opened. One a refusal, however many presses shared the check; a press that may open tells nothing. Never a word, a `callId`, a pass, an amount or a date |
| Journal Talk, a take | `journal_talk_started`, `journal_talk_ended` | `journal_talk_started` once a take's first session has said `started`: open, quick or slow, as `journal_talk_refused`'s; wait: from the touch to that `started`, as 0-0.5, 0.5-1, 1-2, 2-5, 5-10 or 10+ seconds. `journal_talk_ended` once a take has ended, a press that opened no take (the day's end, a full page) included: pressed: tap, hold (a finger still down at half a second, whose lift ended an unlocked take) or lock (a hold slid up to its lock), as D-6 names them, tap for every press assistive tech makes and for a hold the system's question on the microphone took; open: quick or slow, as `journal_talk_refused`'s; cause: person, limit, dayEnd, background, microphone, capture, pageFull, refused, service, bridge or defect, or seat for a take a change of account forgot before it ended; code: the service's or the door's code, bounded as `journal_talk_refused`'s, absent where none came; seconds: from the press to the microphone's last close, as 0-10, 11-30, 31-60, 61-120, 121-300 or 301-600, absent where the microphone never opened, a quick open's that would not open at the touch among them; turns, commits and bridges as counts, and reads_failed, how many reads of the page failed during the take; bridge_1 to bridge_3: what began each bridge, closed, offline, transport, ping or backlog (how the session was lost) or provider_failed. A take forgotten at a change of account carries no code, turns or commits, only what the driver counted, a take still connecting included. microphone: taken (something else took it) or gone (its device went), beside cause microphone alone. A take the door refused before its first `started` also sends `journal_talk_refused` with phase during. Never a word, a level, a `callId` or a pass |
| Journal Talk, a recovery | `journal_talk_recovered`, `journal_talk_recovery_waiting` | `journal_talk_recovered` once a recovery of a take's mark (journal-talk.md §5.6) has ended and the store has said whether it took that step's saves: cause: recovered, dropped, press, or seat for one a change of account forgot; sessions, answered, gone and written as counts: the sessions its mark named, those whose words were stepped, those whose result stood unknown or gone, and its writes of the page that committed (a seat carries what was counted until the change). `journal_talk_recovery_waiting` once a process a reason, while a mark stands, signed in, and before any recovery has begun in the process: reason: scope (the journal's scope not yet pulled whole since launch, the last change of seat or the app's last return to the foreground) or session (the scope whole and a session the server does not take); signed out tells nothing for either reason, the mark being in a replica not open. Never a word, a `callId` or a pass |
| Journal Talk, a press let go | `journal_talk_cancelled` | step: checking. A press the person let go with Stop or the lift of a hold while its check ran, before its take opened: it opens nothing and shows no band. A quick press has opened its take at the touch, so its Stop or lift is that take's end. A press the app's leaving, a change of seat or a driver let go tells nothing. Never a word or an account |
| Journal Talk, the band | `journal_talk_band` | step: update (Update, to the App Store's page) or settings (Open Settings, to Windmill's page there); door: band. A band dismissed, swiped away or sent off by Write, and the light on a take's words put out by a tap, a keystroke or a new take, tell nothing: each changes nothing and is no step of a flow, and a press's answer is already told by its own event |
| AI services, the ask | `ai_consent_shown`, `ai_consent_answered` | feature: coach, talk, echoes. `ai_consent_shown` as the ask's sheet comes up: Coach's at Send or a photo's send in the gym and the roadmap while Coach is not on, Talk's once a press while Talk is not on has lifted, the journal's blocking one whenever it opens while Echoes is unasked. `ai_consent_answered` answer: turn_on, not_now (Coach and Talk), dismissed (their sheet swiped down), leave_off (Echoes). [AI consent](design/ios/ai-consent.md). Never the question waiting in the field |
| AI services, an answer dropped | `ai_consent_dropped` | feature: coach, talk, echoes. An answer that still waited for one account, let go unwritten when another account signs in, or when the person answers again under another account: it never reaches the account it was not given under. Never an account |
| AI services, an answer changed | `ai_consent_changed` | feature: coach, talk, echoes; to: on, off; where: ask (an answer of the ask that changed the feature), settings (a Toggle in You › AI services). Emitted once the phone keeps the answer, signed in or out, before the account's door hears of it. Never an account or a time |
| Synchronization | `sync_pull_outcome`, `sync_push_outcome` | outcome: ok, failed; failure_kind, status, duration_ms |
| A write planned under another seat | `sync_commit` | outcome refused, code not-writable: the engine refused a write the room planned before a sign-in, a sign-out or a replica change (`ReplicaChanged`, engine §7.12); nothing was written. No record, scope or account id |
| Undo of an act | `sync_inverse` | an Undo or Redo of a journaled act (engine K-3). Requested: outcome ok (cancelled in place, or settled at once), pending (its slots wait or travel), unavailable (an act it cannot invert), failed (the transaction did not commit). A request the phone sent that settles later: outcome settled, with `applied` and `skipped` operation counts and `skip_reason`, why operations were skipped: none, the phone's own refusals to send (history-changed, epoch-changed, reference-unbound), the server's conditions (version-changed, record-changed, record-present, scope-changed), or other (a refusal, an unreadable answer, a discard, an ended scope); when slots skipped for several reasons, the first in that order. At engine start, while requests still wait: outcome pending, with how many (`waiting`) and the oldest one's `age_ms`. At sign-in's Add, when the acts it adopted gave up Undo targets because the account's dormant replica holds writes of their records (engine §7.10): outcome adopted, with how many (`given_up`); an Undo asked later plans nothing for them. No act, request or record id and no value |
| Reliability | `api_request_failed`, `client_error` | operation, method, route, status, failure_kind, duration_ms; optional coarse scope_kind |
| Subscriptions, buy & manage | `subscription_buy_shown`, `subscription_manage_opened` | store: app_store, play_store, paddle; emitted when the buy control is shown or the manage subscription link is opened. The Windmill One screen tells `subscription_buy_shown` once an opening, whichever door opened it, You's Plan row, Coach's *Get Windmill One* or Talk's press without Windmill One, and names none of them; from Talk, `journal_talk_refused` with reason noWindmillOne comes just before it. Never a JWS, transaction id, subscription id or account id |
| Subscriptions, purchase | `subscription_purchase_started`, `subscription_purchase_completed`, `subscription_purchase_cancelled`, `subscription_purchase_failed` | store: app_store; `subscription_purchase_completed` carries outcome: ok or pending; `subscription_purchase_failed` carries reason: storekit or unverified. StoreKit errors and unverified transactions report to Sentry under `subscription.storekit` (`failure_kind`: `storekit`, `unverified`) |
| Subscriptions, claim | `subscription_claim_accepted`, `subscription_claim_refused` | store: app_store, duration_ms; `subscription_claim_accepted` carries outcome: ok (200) or copy_behind (202); `subscription_claim_refused` carries code: bound_to_another_account, invalid_transaction, rate_limited, subscriptions_unavailable, unauthorized, offline, timeout, tls, decode, transport, unavailable or other. Backend reads report unexpected failures under `subscription.read` on `/v1/subscription` (401 and 429 are `api_request_failed` metrics alone). The Plan screen's allowance read, the AI service's `GET /v1/allowance` under a new pass from `POST /v1/ai/passes` each read, tells each failure under the door it last reached (`GET` on `/v1/allowance`, or `POST` on `/v1/ai` for the pass door) with the status that door answered, where it answered one. It files under `subscription.read` what the AI client could not read, with the client's `failure_kind` (`wire`, `transport`, `refusal`, `proxy-5xx`), and an answer of 5xx carrying no refusal the client knows, an outage of that door, as `proxy-5xx`; a refusal either door explains (`http` for 401 and 429, `refusal` for the rest) and a lost connection or timeout (`offline`) are `api_request_failed` metrics alone, and an absent pass door tells nothing; claims report 5xx, transport/decode errors and verified-transaction 400 `invalid_transaction` under `subscription.claim` on `/v1/subscription` (409 `bound_to_another_account`, 401 and 429 are never Sentry Issues) |
| Subscriptions, claim retry | `subscription_claim_retry` | store: app_store; outcome: started when a purchase's or restore's claim refused with 429, 503 or a transport error starts its tries again (5, 15, 30, 60 and 120 seconds apart), or when the person's Try again starts them over; stopped when the last try was refused too and the sheet says the purchase could not be added. Each try reports as a claim |
| Subscriptions, restore | `subscription_restore_started`, `subscription_restore_completed` | store: app_store; `subscription_restore_completed` carries outcome: ok, pending (its claim is waiting on the service or being tried again), empty (the App Store holds no Windmill One for this Apple Account), not_entitled (the service took the App Store's purchase, and it turns on no Windmill One for the account), refused, cancelled or failed (the App Store could not be reached, also a Sentry Issue under `subscription.storekit`) |

Echoes reads and feedback stay REST and report failures under the static operation `journal_echoes`
and coarse route `/journal/v1`. Expected HTTP refusals, a busy service (`503`) and offline/DNS/connect failures emit only
`api_request_failed`; cancellation is quiet. Timeouts, TLS, unexpected HTTP responses and decoding
failures also reach Sentry. Offline, Echoes adds no cached echo, placeholder, spinner or error to the
journal and never blocks writing. Product events contain no journal text, excerpts, connection
reasons, dates, similarity scores, echo/page identifiers or counts. Echoes REST bodies and dynamic
routes never enter telemetry. Echo events carry only common app metadata, and `journal_echo_ink` its action.

The account's connections, which You and gym's Coach list (`GET /v1/oauth/grants`, `GET /v1/mcp-keys`), report failures
under the static operation `account_connections` and the coarse route `/v1/oauth` or `/v1/mcp-keys`; an answer the phone
cannot read reports as decode. No client, key name or scope is sent.

The account's answers about AI services (`GET /v1/me/ai-services`, `PUT /v1/me/ai-services/{feature}`) report failures
under the static operations `ai_services_read` and `ai_services_write` and the coarse route `/v1/me`. Offline, a session the
server refused (401), a 404 that names no feature (a server the door is not deployed on yet), a rate (429) and a 5xx, an
outage the backend reports itself, emit only `api_request_failed`; a 400 or a 404 `unknown-feature`, a body or a feature
the door does not take though the phone sent it, a timeout, TLS and a body that is not the answers also reach Sentry. A
write the door cannot reach stays kept on the phone and goes at the next read: a foreground, a sign-in, or the connection
or session coming back. A write the account refuses is reported once, at the door, and not sent again in that launch.
`ai_services_store` reports, as decode, a kept copy of the answers the phone cannot read, which then starts unasked;
`ai_consent_answer` reports, as unexpected, a choice its ask does not offer. A send that reaches gym Coach's door while Coach
is not on, which its room never lets through, reports `gym_coach_turn` as unexpected with cause not_turned_on, before
anything leaves the phone.

A day's count opens its echo sheet with `journal_echo_ink` action `open`. Close, a swipe down, the count again or the
keyboard closes it with action `close`; the room's own closes (Back to tonight, Not useful, an account sheet taking the
screen, an offline or failed read) record none. *Back to tonight*, or a day in its menu, records action `back`.
`journal_echo_shown` records each verified passage once per foreground session, when its row draws in the sheet; the
count draws no passage and records nothing. The sheet standing at `.large`, every passage by year, records
`journal_echo_reader_opened`, whether it opened there at an accessibility size or the person raised it; the sheet's
other detent changes are the room's or a drag back down and record nothing.
The first echo's one line of introduction asks nothing and records nothing. `journal_echo_opened` records following a passage to
its source in the canvas, which lowers the sheet to its smallest detent; the REST opened signal is best effort.
*Useful* records one `journal_echo_useful` per tap and marks every passage the sheet holds, one REST signal each;
*Not useful* records one `journal_echo_dismissed` and retires the page's echo. Both are optimistic and roll back if a
request fails. Closing the sheet dismisses no echo.

Journal Talk's microphone capture (`Sources/Journal/Talk`, [Journal Talk](foundation/journal-talk.md) §5.2) reports each
failure once, where it happens, under the static operation `journal-talk-capture` with `room` journal, and `failure_kind`
naming what failed: permission (a start without the microphone granted, which the room asks for first), session (the audio session
refused its category, its options or its activation), engine (the input would not start, or start again after its format
changed), format (an input with no usable format), conversion (a buffer that would not convert), reset (the system's media
services reset under it), overflow (a frame found 20 frames still waiting for their reader) or stalled (the input handed
over no buffer for two seconds). A failure of the system's audio also carries `audio_error`, the system's error as one
word of `AVAudioSession.ErrorCode`'s cases or `other`, read from either OSStatus or AVFAudio's domain, and `audio_step`,
start or restart. Its `client_error` follows, as every failure's does. Another app, a call, an alarm or the assistant
holding the microphone, including the system refusing to start recording because of it, the microphone's device going,
the app going into the background and the owner's stop are how a take ends, and report nothing. No sample, level, route,
device name, number or error message enters a report, and the capture emits no product event: a take's events are the
room's.

Journal Talk's check (`TalkAccess`, [Journal Talk](foundation/journal-talk.md) §4) reads `GET /v1/subscription` and the AI
service's `GET /v1/allowance` together at a press, and each refusal arrives as one `journal_talk_refused`. What else
arrives:

- The subscription read (`SubscriptionREST`, operation `subscription_read`, route `/v1/subscription`, method GET). No
  connection: `api_request_failed` with failure_kind offline. A timeout: the same `api_request_failed`, failure_kind
  offline. Either is the first of its outage alone, with one Sentry info event of those tags, and nothing more until a
  sync or a sign-in succeeds. A 401, a 429, a 5xx and the other statuses the app expects (400, 403, 404, 409, 410, 422,
  426): `api_request_failed` with failure_kind http and the status, and nothing in Sentry. Any other status, a redirect
  refused among them, a body that is not a subscription (failure_kind decode, status 200), TLS (tls) or another transport
  failure (transport): that `api_request_failed`, a Sentry Issue under `subscription_read` with the same tags, and a
  `client_error`.
- The AI client's own reports, through `TalkTelemetry`: a Sentry Issue under `ai-pass` or `ai-call` with failure_kind wire,
  refusal, transport, credentials or proxy-5xx and `room` journal, and a `client_error` with the same three, for a
  malformed answer, an unexpected transport failure, the refusals its own table calls defects, credentials it could not
  read, and a 5xx from the pass door that names no refusal (a proxy's page in front of it), which Talk reads as Busy and
  reports no further. Any other proxy's page, a refusal it cannot read, a lost connection and a timeout reach no report
  of the client's.
- One Sentry Issue and `client_error` under `journal-talk-access`, for the row that held, when the read it came from filed
  nothing in this press: a defect of the AI read (kind refusal, `route` `/v1/ai` for the pass door or `/v1/allowance`, and
  its code, bounded as the event's), a defect of the subscription read (kind http, `route` `/v1/subscription` and the
  status), or an AI door the client could not read while the backend answered, which is Busy (kind transport, `route`
  `/v1/ai`), but for the pass door's 5xx that names no refusal, which the client reported.
- A connection lost during the AI read: once the app's own connection flag is off by the time both reads have answered,
  it is Offline, the event alone. While the flag stays on, the client's lost connection cannot be told from a door it
  could not read, and it is Busy with the kind transport report above, at each press.
- Nothing at all for a press that may open, a press cancelled before or while its check runs, or answers made stale
  that start the check over; a second stale answer is `journal_talk_refused` busy. Signed out, a paused session and no
  connection at the press are the event alone.

No `callId`, pass, session, account, allowance amount, reset time or body enters a report or an event.

Journal Talk's driver (`TalkDriver`, [Journal Talk](foundation/journal-talk.md) §5) runs a take over the check, the live
door and the capture, and tells what broke through `TalkTelemetry`:

- The live door's own reports, from the AI client: a Sentry Issue and `client_error` under `ai-live` with `room` journal,
  failure_kind wire (a message it cannot read, the first one included, a second `started` on an open session, which still
  reaches the take and ends it as a defect, a refused upgrade of 400, a redirect or a second
  401, a handshake that answers no subprotocol or another one), transport (a socket or upgrade error that is no dropped
  network), code (a last
  message's code the client does not know) or refusal (a first failure `invalid_request` or `conflict`); and under
  `ai-call` for a lost session's result the client could not read or whose code it does not know. A dropped network, a socket closed with no last
  message, an unanswered ping, audio waiting too long, a close or cancellation the driver made and a seat change are
  losses or nothing, never reports.
- A refused upgrade of any other status: `api_request_failed` with operation `ai-live`, route `/v1/calls`, method GET,
  the status and failure_kind http, and no Sentry Issue. The take reads 429 and 5xx as busy, any other status as a defect.
- `journal-talk-save` for a save of a take or a recovery that did not commit: kind refusal with the journal's reason (invalid,
  too_large, other), or unexpected for one that threw outside the store's own reports. A write its digest
  guards that found the page changed between its read and its save is the race the take expects: `journal_save_refused`
  with reason page_changed, and no Sentry Issue. After either, the saves after it in that step are not run, and the take
  is given the page and the mark as the store holds them.
- `journal-talk-read` (kind unexpected) for the first read of the page and the mark to fail since a take's press or a
  recovery's start, when that one threw outside the store's own reports; the take's end counts every failed read as
  reads_failed. A press whose read failed is not stepped; the store's word on a save, and any other input of a
  running take, are stepped over the page as last read. The read at the room's word that would begin a recovery reports
  nothing of Talk's when it fails: the room's own read, made just before it, reports `journal_read`.
- `journal-talk-send` for audio not sent: kind overflow for a send that named frames dropped past a bridge's wait of them
  (100 frames), malformed for a frame the connection refused.
- `journal-talk-recover` (kind refusal), once a session, when a session that said `started` in this process has its result
  stand unknown (code call_unknown: it was opened under another principal) or gone (code result_gone: answered gone a
  second time, `RESULT_POLL` after the first, as the logic lets a gone result stand, within `RECOVER_FOR` of the session
  last heard, which is the service's `RESULT_LINGER`, so the service lost a result it should hold). A session not seen to
  start in this process reports neither, after a relaunch among them: a mark lists a session before its door opens, so
  there an unknown or gone result is expected, and the recovery's `gone` count carries it.
- `journal-talk-recover` (kind unsaved), once a recovery, when the room's typing could not be saved before a session's
  answer (R-16): the answer is not stepped but read again `RESULT_POLL` later, and the room tells nothing of that save.
- `journal_talk_recovered` once a recovery of a mark has ended and the store has said whether it took that step's saves,
  so a write the store did not take tells the end the recovery then comes to: cause recovered (every session
  answered or given up at `RECOVER_FOR`), dropped (a mark of another day, of no session or that does not fit its page),
  press (the logic's), or seat for one a change of account forgot; sessions (the mark's), answered (those whose
  words were stepped, whether or not the page could take them; an answer not stepped, for typing that could not be saved
  or a store that could not be read, is read again and not counted), gone (those whose result stood unknown or gone) and
  written (its writes of the page that committed), as counts. Typing that won over a recovery's answer reads written 0
  under answered 1. A recovery tells nothing else while it reads, and none begins, nor is told, where no mark stands.
- `journal_talk_recovery_waiting` with reason scope or session, once a process a reason, when the room's word finds a mark
  standing that cannot be recovered yet while signed in; none once a recovery has begun in the process, and none signed
  out for either reason. The room gives no word while it is held (`editorReadOnly`), so a held room tells nothing.
- From a change of seat until the app says the seat has settled, as the change finished, failed or was called off,
  nothing begins, neither a recovery nor a press, and nothing is told of either.
- A press whose check passed while its session went before the take could open: `journal_talk_refused` signedOut with
  phase before; one whose read of the page failed, `journal_talk_refused` busy with phase before. A press the person let
  go with Stop or a lift while its check ran, `journal_talk_cancelled` with step checking. A press the app left during,
  that a change of seat let go or whose driver was let go, tells nothing.
- `journal-talk-access` (kind unexpected, `room` journal) once at launch where a build with a server cannot compose the
  driver; that build shows no Talk.

The journal room draws what the driver publishes. A press of Talk or Stop is told by the driver's events; the band's
Update and Open Settings are the room's
`journal_talk_band`, and a band sent away tells nothing. The room reports one failure of its own: `journal-talk-hand-back`
(`room` journal; kind sqlite or storage where the store failed, unexpected otherwise), once each time the read that
gives the editor the page back after a take fails. The page then stays Talk's, read-only and holding the take's words,
under the room's failed read, Talk takes no press, and the poll reads again; the report tells a locked editor apart from
a plain `journal_read`, which the room's other failed reads stay. The reads that fail after it report nothing more,
the third in a row among them, after which the room says the take's words are saved and that Windmill must be opened
again to write (journal-talk.md R-23): the one report and the line say it together, and no event carries it, since
nothing the person did began it. A take ended because the room was left or covered (R-15) is
told as the person's own end, cause person.

Each of the driver's own reports carries `room` journal, and so does the capture's. A refusal the check or the door gives, the end of a take by any
cause and the frames a take let go when it ended are events or nothing. The driver describes itself, its held frames and
its sessions by their phase and counts; no `callId`, pass, audio, level, word or account enters any of these.

Coach archive migration and read failures report under `gym_read`; save, selection and removal
failures use `gym_action`. A gym Coach turn's failures report as the Coach engine libraries section
below says, under `gym_coach_turn`, `agent-host`, `ai-call` and `ai-pass`; expected refusals (the installation, an update
required, a round gone, any allowance or rate code) are `coach_turn` codes and `gym_ask_outcome` alone.
Conversation content, draft text, photo data, archive paths and thread, message, turn or call
identifiers stay out of these reports.

The finished-workout receipt’s Done emits `first_run_choice` with screen `workout` and action `close`.
Its Coach button emits `gym_action` with screen `workout` and action `share`, retains its intent through sign-in and enters the
existing Coach flow; events contain no workout names, set values or Coach question.

Every door to Share this workout opens one sheet, which records `gym_screen_viewed` with screen `session_share` each
time it is presented. Signed out or paused, its *Sign in to share* opens You (`first_run_screen_viewed` with screen
`you`); when You closes signed in, the sheet is presented again and records its view again, and a sign-in left
unfinished shares nothing and records nothing more.

The Roadmap room's boundary operation labels are `roadmap_read`, `roadmap_write`, `roadmap_plant`, `roadmap_file`,
`roadmap_export`, `roadmap_landing` and `roadmap_kept`, and those of its requests, `roadmap_progress` and `roadmap_fork`.
`roadmap_plant` says a creation from a plan did not stand whole where no limit refused it: failure_kind refusal, with the
domain's refusal kind, for a creation the domain refused other than at the roadmap's cap, which the grammar's bounds should
leave nothing to do; marks for a roadmap planted whose done steps could not be marked after it, refused or failed (not
one a sign-in or a sign-out overtook, which is no failure), the roadmap standing and the band counting none done. `roadmap_file` says a file New Roadmap's importer handed back could not
be opened, or that the importer handed back none (failure_kind unexpected), with error_domain: cocoa, posix or other, and
error_code: missing, permission, unreadable, cancelled or other, its code as a bucket; it names no file and carries no
message. `roadmap_export` says the system's exporter could not write the file Export handed it: failure_kind storage for a
Cocoa file error, unexpected for any other, with error_domain: cocoa, posix or other and error_code: missing, permission,
space, unreadable, cancelled or other, its code as a bucket, as `roadmap_file`'s, and with no file's name or message; the
person's choice to save nothing is an event. A read reports a view of the person's
roadmaps the room could not ask the engine for (failure_kind unexpected), a view the engine could not read from the store
(storage), or records the domain could not read (decode), while
the room shows *Couldn’t load this roadmap* and *The copy on this iPhone couldn’t be read.* with *Try Again*; New Step's read of how many steps the roadmap holds reports the
same way where it throws, and opens nothing, and the read of the words the phone kept of a step reports it too, the step then opening as it stands. The model reports each kind once per launch, since a read runs
again with every change; the engine reports the view's failed read of the store as its own `storage_read` too, and once a
retry of it lands the room shows the roadmap by itself. A write reports
every throw of an act's commit but one a sign-in or a sign-out overtook (`ReplicaChanged`), which wrote nothing, is no report
and is told by the engine's `sync_commit` (outcome refused, code not-writable), and every throw of letting an act's journal go, which the room does as soon as the act is written, with the write as its one label (mark for Complete and Reset, DeleteNode, createRoadmap,
title, visibility for Share's switch, deleteRoadmap, CreateNode and EditNode for what a person confirms of a step, draft for the phone's copy of words not confirmed, ImportSubgraph for Paste Steps' *Add*, workspace for an act on a step's subtasks or
links, note for the note's save, BulkRecolor and BulkDelete for an act on several steps, AddKind, RenameKind,
DescribeKind, RecolorKind and RemoveKind for Kinds', guide for the Guide's save, clearLanding for letting a line told
once go from the phone's note, dismissNotice for Set Aside's *Discard* and *Discard All*, release): failure_kind storage for a commit
the store failed, unexpected for any other, while the room's screens stay as the phone's copy holds them and say nothing, New
Roadmap and the Guide's draft staying open, and a step's words staying in their fields, which say so over the keyboard; a failure the store itself classifies is the engine's report. A step's page reads the same
views as the Board, its workspace from three more of them in the person's overlay, and adds no boundary: a workspace record the
domain cannot read is the read's decode report, and a step that is
gone while its page or its History is open closes it, unless the page holds words of it, and reports nothing. Activity and a step's History are the
domain's read of those same views and add no boundary. A refusal is an event (`roadmap_write_refused`), never a
report. `roadmap_landing` says the domain's read of what the phone tells once of a roadmap threw (failure_kind unexpected, or
decode for a record it could not read), once a launch each: the room tells no line and reads on, and the phone's note keeps
what it holds. `roadmap_kept` says a notice no rule of Set Aside lists (failure_kind unexpected, with code: the engine's
refusal code, other where it is not one a code is spelled as), once a launch each code, and only of a notice not told
before; a *Discard* whose dismissal throws is a write's report with write dismissNotice, and the change stays listed. A
notice the engine cannot decode is left out of its notices view with nothing reported, so Set Aside never lists it. The
Graph reads the same views and reports two things of its own, each kind once per launch, whichever of a launch's Graphs
meets it: the room's, a nested roadmap's, a shared roadmap's cover's or a proposal's review's (`GraphReports`).
`roadmap_layout` says the picture is not the bubble layout's: failure_kind fallback for a roadmap that layout refused
and the fallback seated, which is drawn, and unseated for steps that follow each other in a loop, which have no seats,
while the Graph's place says *Couldn’t load this roadmap*, and a review's place stays empty. `roadmap_canvas`,
failure_kind budget, says the Graph missed its budget
([Roadmap on iOS](foundation/roadmap-ios.md) §5) on a roadmap of at most 5,000 steps, the size the budget is measured at:
budget first_frame where the first frame that drew the picture came more than a second after the tap that showed the
Graph, the switch or a roadmap opened on its Graph; and frames where a gesture or a glide of the camera of half a second
or more was given more than a tenth of its frames later than a frame and a half at 60 a second, as a display link on the
main actor saw them. Both
carry steps, the roadmap's size as a bucket: 1-100, 101-1000 or 1001-5000. The room's two requests of the backend each
tell `api_request_failed` with their route under their operation where they fail, and report where nobody expects it,
neither no connection nor a status the server answers on purpose: `roadmap_progress` for a shared roadmap's cover's
owner's progress (`GET /v1/trees/{id}/progress`, route /v1/trees), and its failure_kind decode, reported too, for an
answer that is not the contract's or holds a mark row or a subtree row it cannot read, which it leaves out;
and `roadmap_fork` for Fork on a cover or in the attach list (`POST /v1/trees/{id}/fork`, route /v1/trees), with mode:
cover or attach, where it was asked, and decode for an answer that names no copy. A 503 is the server busy, told and
never reported, and a request its asker gave up, as a cover that closed, tells nothing. `roadmap_subscribe`, failure_kind
unexpected, says the engine threw as the cover followed a roadmap's scope, while the cover reads what the phone holds,
or with step close as it let one go, and as the attach list follows and lets go a pasted link's roadmap; a scope the
engine answers gone is the person's access, and reports nothing. A cover's read of the phone's copy that throws reports
as the room's own (`roadmap_read`). No event or report carries a roadmap's title, a step's text, a subtask's words, a
note's text, a link's title or address, a kind's name or description, a plan's text, a file's name, a count of
roadmaps, a count of steps or kinds finer than a bucket, what was searched for or an id. The Board measures its first
frame and its scrolls only on a simulator launch that names a file for them (`BoardFrames`), and reports nothing.

Gym boundary operation labels are `gym_read`, `gym_action`, `gym_flush`, `gym_rest`, `gym_reissue_workout_proposal` (a proposal a signed-out workout held that the account did not take),
`gym_activity_request`, `gym_activity_update`, `gym_control_update`, and `gym_import_fix`, `gym_import_keep`, `gym_import_retry`
and `gym_import_discard` for the commits that recover a saved workout. The gym model reports each distinct `gym_read`
failure once per launch, a session whose saved plan this build cannot read included, so a record a view reads on every
render files one report; every failed write reports. Finish ends the workout on the phone and waits on
no server, so the network never reports through it: its outcome ok follows the receipt, and a Finish the
phone refuses emits `gym_session_finished` with outcome refused. A finish the server refuses later gives
the workout back and emits `gym_session_finished` once more, outcome refused with trigger: sync. The
receipt reads its review from the log on the phone, once the whole of it is here; a review that cannot be read is a
`gym_read` failure and shows nothing. The room reports `gym_flush` when it
cannot keep pending changes as it flushes or goes to the background.
Expected REST refusals emit metrics. Missing network, refused connections, dropped connections
and timeouts become one `api_request_failed` with `failure_kind=offline` and one informational
Sentry event per offline stretch in the process. The Sentry state has no exception, message,
request, content or identity; the normal scrubber retains only bounded operation labels. Repeated
offline requests and failed sync outcomes are suppressed until a successful sync or sign-in event.
The first-party event stays queued for later delivery. Unexpected responses, TLS and other
transport failures still report as failures. Known missing paths report even when hello is skipped. REST requests retain their captured account and bearer and cancel
on real backgrounding or an account transition; an inactive scene saves what is typed while live sync and
REST work continue. Late conversation reads and Stop results are accepted only for
the work they captured. A late Stop reply preserves newer composer text and photos, including their
durable draft. Send reuses the retained request ID after a lost response when question and
attachments are unchanged. These local identifiers remain outside event properties.
Gym engine notices retain typed refusals for local UI only. No movement/routine names, set values,
notes, Coach messages, counts, IDs or REST bodies enter telemetry.
Removal receipts emit the same bounded proposal outcome once, when their durable result is first observed, in the
launch that sent them or after a relaunch: the receipt keeps that its outcome was recorded, and a failure to mark it
reports through `gym_action`. Any other decision records `decided` or `failed` when the log's answer reaches the phone in
the launch that sent it; one still waiting when the app quits records none. A decision the log has not answered after
15 seconds emits its action with outcome `stalled`, once a launch for that decision, though a Retry's wait or the Review
opened again runs out on it after; a queue that cannot be read reports through `gym_read` and the stall carries no
action. Retry pushes the queued command again and emits action `retry` with the push's outcome.
Reading their local journal reports through `gym_read`; failure to
acknowledge a shown receipt reports through `gym_action` and leaves it available for retry.

Gym adoption uses the verified account's explicit Add/Discard decision, one answer for every room due. Finished
signed-out workouts use one whole-session import, with their original set identities and values.
An unfinished workout refused by an account's open workout retains a durable recovery copy; an
explicit Keep as finished imports it as finished at its last set. It is never silently
joined into the account workout. The recovery copy is refreshed before each change of the replica; a
failed refresh reports through `gym_action` and aborts that account change, which its auth operation
also reports. Recovery commits also emit the bounded `gym_action` outcomes;
adoption approvals use `room_adoption_answered`, without workout counts, content or identifiers.

A saved workout the account has not taken is a row of The log's **On this phone** section with the
reason the engine notice or the phone's own retry checks give it; the Log tab's badge counts the
rows waiting on the lifter. Opening Inspect, opening Fix workout, Keep, Retry, Save and retry and Discard each
emit one `gym_import_recovery` with the action and the reason as bounded labels, in the vocabulary
Android's event uses. Opening Inspect or Fix workout is `state=opened`. A queued commit is
`outcome=completed`; when the log refuses it, the action is recorded again with `outcome=refused` and the row's new
reason once that answer reaches the row (kept in memory, so an answer that arrives after the app quits records nothing).
Closing Fix workout without saving is `fix` with `cancelled`. Confirmed Discard returns to The log
and emits `discard` with its commit’s outcome. Cancelling the confirmation keeps the workout. A retry that lands dismisses the notices it answered. A
restart queues the start and every saved set in one plan, or refuses whole; sets a landed workout
refused go back into it in one plan, appended while it is open or through an additive correction,
and the ones outside its window become a saved copy of their own whose import is queued. An
unexpected storage or engine failure of a commit reports to Sentry under its action's own operation
(`gym_import_fix`, `gym_import_keep`, `gym_import_retry`, `gym_import_discard`) and the outcome is
`failed`; a refusal the phone or the log gives is the outcome `refused` and never a Sentry issue. No
times, movement names, set values, notes, counts or identifiers enter the event.

An app the server finds too old is an expected refusal, never a Sentry Issue: every HTTP boundary reads
`ExpectedStatuses`, so a 426 from sync or an auth route is an `api_request_failed` metric whose message never
reaches the screen, and the engine's upgrade-required sign-in error is skipped by the auth boundary report. The engine
requires the upgrade only for a 426 whose body names `upgrade-required`; a bare 426 (a proxy) backs off like any
failure. `client_update_required` records the alert once it is on screen — after the introduction or another alert,
when one is in front — which the app shows once per launch while the flag holds and again for each sign-in the
server refuses for it. Signed out the alert reads *Update Windmill to sign in.*; signed in, *to keep syncing*.

Screen and choice events also record visits when the same screens are revisited after first run.
Apple auth operations use static labels `auth_apple`, `auth_apple_create`, `auth_verify_code`,
`auth_methods` and `auth_apple_remove`. Removal uses method `DELETE`; reading methods uses `GET`.
Gym REST uses `GET` for reads, `POST` for share creation and `DELETE` for share revocation; gym records,
conversations included, are written only through the engine. A Coach turn runs on the phone: each model
round is a call to the AI service (`PUT /v1/calls/{callId}/text?label=`, its result read again with `GET …/result` where the
stream broke, a picture's model copy put once to `/v1/pictures/{id}`) under a pass the backend signs
(`POST /v1/ai/passes`, with the session and the installation credential signed in, the installation alone signed
out), and a share calls `POST` or `DELETE /gym/v1/sessions/{id}/share` as the Share sheet does. The installation
credential is issued with a POST and bound after verified sign-in with another. Installation calls use
`ai_installation` and the `/v1/ai` route family, and a 200 whose credential is malformed or already bound reports
`ai_installation` (kind decode); the AI client reports under `ai-pass` and `ai-call`. The separate installation Keychain service
reports read/write failures with `keychain_read`/`keychain_save` and never replaces an unreadable or
rejected credential. Expected installation, rate and allowance refusals are metrics; accounting and
unexpected transport/decoding failures report to Sentry. Stop records `gym_ask_outcome:cancelled` once
the turn ended stopped. Applying an archived signed-out answer's drafts uses `gym_action`; no creation
receipt appears until all routines and their replay marker commit.
Keep, sign-in and Add/Discard retain the existing account/adoption events; installation costs bind
independently of whether local content is added or discarded. Local drafts, photos, result identities,
allowance amounts and IP signals never enter product events or failure properties.
The simulator model follows the same auth-boundary failure reporting, without secrets in diagnostics.
A legacy Apple door returning `created: true` is a decode failure; its session never reaches the engine.
`auth_pending` is You's *Finish signing in* section, an authenticated sign-in awaiting engine recovery, drawn above
the rest of You once a try to finish it has ended short or was closed, or the app was closed over it, never while its first
try is under way; `retry` resumes the retained identity without repeating code verification or ticket creation, and
`cancel` gives the sign-in up: the engine forgets it, the verified session is revoked and `auth_signed_in` carries
outcome `cancelled`. In-process authenticated sign-in retries
also run after a five-second delay while the app is open; restored engine sign-ins use the account
recovery cooldown below. Completing a restored app sign-in retains its method and linked outcome.
Paused Apple linking validates the verified account id before bearer attachment. Apple removal treats
HTTP 404 as already removed, alongside 204.

The four-page introduction records each viewed page, Skip and completion; opening About Windmill
records replay before the sheet's page views. `first_launch` is every presentation at a launch: the first
plain launch on which the install has not presented the introduction, whatever the phone already holds. A
reinstall is counted again, and an install that updated is counted once on its next plain launch, since the
`windmillIntroductionShown` it can carry does not say the introduction was presented and is not read. A
launch through a door (a link, a user activity, a quick action, an intent that brings Windmill forward)
records none of them and leaves the introduction to the next plain launch. A door that opens while a
launch's introduction is up closes it, which records `onboarding_interrupted` with the page it was on in
place of Skip or completion; that install presents the introduction again on its next plain launch and
records `first_launch` again, so one install can count more than one `first_launch` presentation.
Its labels contain no picture text or user content.
It crosses no boundary and reports no failure. Its pictures and rim are bundled assets, which
`OnboardingLaunchTests` asks of the app's catalog; a page draws nothing until every page's words
are measured, and the onboarding UI tests wait on its title.
Account recovery runs independently of introduction gating and scene changes. Interrupted recovery
stays retryable and emits no outcome; a failed initial restore emits `auth_restore: failed`, and a later
successful retry emits its restored outcome. Retries are single-flight with a jittered 1–30 second
exponential cooldown.
No page counts, record IDs, dates, text, scale values or account identity are included in properties.
The wire schema is `{sessionKey, platform: "ios", events: [{id, name, clientMs, props}]}`.
UUID event IDs and the session key persist across relaunch and retries.

## Delivery and limits

Queue restoration opens and decodes the file on a detached utility worker, independently of journal
startup. A 1 MiB size check precedes reading/decoding, and the read itself is capped to reject growth
between checking and reading. Enqueues await the same restoration and preserve restored IDs.
The actor-owned queue writes atomically before sending, excludes its directory from backup and uses
file protection until first unlock. It retains at most 500 events across account shelves and sends
batches of at most 50. Full queues reject new events and report `telemetry_overflow` once until
delivery frees capacity. Queue failures cannot fail a journal action. Launch and identity changes
attempt delivery, and a running process schedules a flush every 30 seconds. Delivery failures wait
30 seconds before retrying. Storage failures retain dirty state and retry persistence before delivery,
even at capacity, with exponential backoff from 1 second capped at 30 seconds. New events cannot
bypass that storage backoff; a scheduled flush can recover without relaunch or another event.

Anonymous queued events always send without credentials, including after sign-in. An account's
events wait until that account is active with a usable token. Account identity is local queue routing
metadata and is omitted from the wire batch. Tokens remain in memory/Keychain, never in the event
file. A request in flight retains its original credential and acknowledges only its captured IDs.
The backend resolves signed-in identity from the bearer, independently of event properties.

`202 {"accepted":N}` removes the submitted batch. Partial acceptance reports `telemetry_rejected`
and drops the entire submitted batch because the client cannot identify rejected entries. An invalid
acknowledgement retains the events and IDs. Unexpected delivery failures report once per failure
streak, reset after success, without recursively producing a product event. Expected HTTP statuses,
offline and cancellation do not create delivery Issues. Storage errors likewise use Sentry directly.

Delivery is bounded best effort. Uninstall, corrupt storage, a full queue, termination before an
asynchronous enqueue, or an account that never returns can lose events. Stable IDs let Amplitude
deduplicate retries; Postgres may retain repeated accepted entries. Backend forwarding has no durable
outbox, so neither local persistence nor Postgres receipt proves vendor delivery.

ActivityKit request failures report `gym_activity_request`; offer persistence and clock-correction read failures report
`gym_activity_update`, with bounded failure kinds only. Local updates carry no titles, movement names,
loads or identifiers into telemetry. ActivityKit update itself has no throwing failure channel.
Rack edits synchronously replace or revoke the durable offer before accepting new values. A failed
write rejects the edit visibly and makes one separate synchronous revocation attempt; continuing
storage failure blocks logging. Activity dates subtract the current engine server offset so its
workout/set clocks and four-hour expiry use device wall time. An unreadable offset prevents publication.
Every reconcile also writes the workout control's state (the offer, or whether a workout is open, and its stale point)
to the App Group file the extension's control reads, then reloads the control; a failed write reports
`gym_control_update` with failure kind storage, a missing App Group container unexpected, each once until the state
changes; an unreadable clock offset publishes nothing and reports `gym_control_update` storage or unexpected, unless
storage already reported the read. The app embeds the `WindmillWorkoutActivity` widget extension. Release generation selects automatic
signing and sets its team and build number to the app’s values.

## Release readiness

`WM_APPLE_SIGN_IN_ENABLED=NO` is the default: `Tools/Windmill-NO.entitlements` declares no Sign in
with Apple capability, and `YES` selects the entitlement and UI only for a configured server/team. Every app
entitlement file and `Tools/WorkoutActivity.entitlements` declare the App Group `group.works.windmill.app`, registered
in the developer portal and assigned to `works.windmill.app` and `works.windmill.app.workout-activity`. Both app
entitlement files declare the associated domain `applinks:windmill.works`, which claims a roadmap's link for the
Roadmap room in every build. The App ID carries Associated Domains, which the release workflow's automatic signing
turns on, so a release archive is signed with that domain ([Roadmap on iOS](foundation/roadmap-ios.md) §4).
The release workflow sets `WM_APPLE_SIGN_IN_ENABLED` from the repository variable `IOS_APPLE_SIGN_IN_ENABLED`, which
is `YES`. `CFBundleVersion` follows `CURRENT_PROJECT_VERSION`. The app's `PrivacyInfo.xcprivacy` declares UserDefaults
for the app's own state (CA92.1) and the system uptime for elapsed durations (35F9.1), with no tracking. It declares
every type the app's own code sends for us or a processor to keep, each linked to the account: the email address, the
name Apple passes and the IDs; weigh-ins and journal mood and energy as Health and the workout log as Fitness; Coach's
pictures, Talk's audio and every other writing; App Store purchases; product events and AI usage; and durations and
failures. Writing and scale values have only the app-functionality purpose. Sentry and GRDB bundle their own
manifests, and Sentry's declares its crash reports, not linked. The manifest follows
[Apple's required API reasons](https://developer.apple.com/documentation/bundleresources/describing-use-of-required-reason-api)
and [data collection categories](https://developer.apple.com/documentation/bundleresources/app-privacy-configuration/nsprivacycollecteddatatypes/nsprivacycollecteddatatype).

`.github/workflows/ios-release.yml` runs only through `workflow_dispatch`, with Xcode 27.3. It uses
`APPLE_TEAM_ID`, `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_P8_BASE64`, `IOS_DEV_CERT_P12_BASE64`,
`IOS_DEV_CERT_PASSWORD` and `IOS_SENTRY_DSN`. `IOS_DEV_CERT_P12_BASE64` is the base64 of a
password-protected .p12 holding one Apple Development certificate and its private key; the workflow
imports it into a temporary keychain, so automatic development signing reuses that certificate
instead of creating one per run. It archives with automatic development signing (a registered device
is required), fails if the app or its extension is signed by any other certificate, then
exports/re-signs for App Store Connect and uploads. The certificate expires after a year; then export
a new one from Keychain and set both secrets again. Build number is the workflow run number. It never
forces a distribution identity onto SPM targets. dSYMs are retained as CI artifacts; uploading them to Sentry requires
authentication beyond the DSN and is not configured with the existing secrets.

After upload, `Tools/AppStoreBuildStatus.swift` reads the archive's bundle identifier, version and
build, then polls Apple's [build status endpoint](https://developer.apple.com/documentation/appstoreconnectapi/get-v1-builds)
for up to ten minutes. The existing runner-only key signs short-lived, GET-scoped JWTs. CI records
only processing and internal/external beta states in structured status lines and a versioned JSON
artifact. Static `app_store_status` error codes identify failed lookup, invalid responses and HTTP
status without response bodies, tokens or private keys. Pending or inaccessible status never means
tester access is confirmed; a status failure after successful upload must not trigger another upload.

## Local checks

Always use `export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer` locally.

```sh
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
export IOS_SENTRY_DSN=https://nonproduction@example.invalid/1 # Local/CI verification only.
cd apps/ios/App
xcodegen generate
python3 -m unittest discover -s Tools/tests -v
xcodebuild test -project Windmill.xcodeproj -scheme Windmill \
  -destination 'platform=iOS Simulator,id=<own-simulator-uuid>'
# Build Windmill in Debug and Release for generic/platform=iOS Simulator, then inspect both:
codesign -d --entitlements :- <derived-data>/Build/Products/Debug-iphonesimulator/Windmill.app
codesign -d --entitlements :- <derived-data>/Build/Products/Release-iphonesimulator/Windmill.app
# From each package directory:
swift test # Sync (twice), Domain and SyncTestingSurface
# From Sync:
xcodebuild build -scheme WindmillSync-Package -destination 'generic/platform=iOS Simulator'
# From the repository root:
actionlint .github/workflows/ios.yml .github/workflows/ios-release.yml
```

Regression tests block the technical sink while committing and subscribing, proving it does not
enter adaptive writer timing; they also exercise queue restoration off startup, oversized/growing
files, storage backoff and recovery of a full 500-event dirty queue without relaunch.

The simulator-only `-scenario telemetry-first-run -report <path> -code-file <path>` fixture uses the
real backend with a seeded development code in a throwaway database. It saves anonymously, chooses
Keep, signs in, backs up, exercises session revocation/reauthentication and sign-out, and returns to
the same account. With Resend unset, its final code request forces a real handled 502 auth failure.
Run with `-server http://127.0.0.1:8089 -telemetry -sentry-dsn http://ios@127.0.0.1:8091/42`, a local
Sentry envelope collector and the checkpoint helper described in App/README.md. Inspect `events`
with `props->>'platform'='ios'` and the collector envelope for excluded content and scrubbed fields.
These checks establish first-party and local SDK receipt. Native crash delivery, real Apple sign-in,
Sentry symbolication, Amplitude acceptance and App Store Connect/TestFlight upload require separate
credentials/device or vendor checks.

The eight-step isolated backend account/Journal journey records 41 first-party iOS events and one
decoded handled Sentry envelope for `auth_request_code` / HTTP 502. Its privacy scan finds none of
the fixture page text, email or auth code. Local evidence is
`/tmp/ios-gym-ui-verify/telemetry-journey.log` and `telemetry-evidence.json`. This covers that account
journey's intake and failure scrubbing. The signed Gym backend journey separately records 99
first-party events, including combined-editor stage, workout-picker open/cancel, weigh-in calendar
open/cancel, fresh Coach entry from the tab and receipt menu activation. Across the isolated run,
352 structured writes are recorded. The Gym scan finds no fixture content, email, session tokens or
links in events or Sentry envelopes (`gym-telemetry-evidence.json`). These checks establish the named
local paths, not external Amplitude forwarding or production Sentry receipt.

The isolated serial signed journey also passes with 99 events covering the same changed steps and
a clear privacy scan (`gym-serial-evidence.json`). It records one `App Hang Non Fully Blocked` after
edited-set Save as the load-wheel sheet closes, in addition to three parallel-run reports. The original
baseline journey passes with 84 events and the same hang category at the same boundary; its privacy
scan is clear and original/copied debug-library hashes and UUIDs match (`baseline-native/evidence.json`).
Sampled stacks identify framework UI work, not a changed flow function. This establishes a pre-existing
simulator responsiveness issue, not harmlessness or severity/rate equivalence. The scoped comparison
is `/tmp/ios-gym-ui-verify/gym-hang-audit.md`.

The Roadmap room's run builds the app with `IOS_SENTRY_DSN=http://ios@127.0.0.1:8091/42`, `WM_DEBUG_TELEMETRY=YES` and
`WM_TELEMETRY_ENVIRONMENT=test` through `Tools/generate_project.py` and `WM_SERVER_BASE_URL=http://127.0.0.1:8089` on the
`xcodebuild build-for-testing` line, so every board launch of the room's UI tests posts its events to a local backend on a
throwaway database while the in-process model server serves sync and the covers' requests. `ShellFlowTests` but account
deletion, `RoadmapFlowTests`, `RoadmapNestedFlowTests` and `RoadmapSharingFlowTests`, with Sort's Newest First, a row
menu's Complete and Back from a subtree walked once by a journey kept outside the suites, record the room's events, and
every Roadmap row of the table above arrives with labels its row names. `RoadmapIntegrationFlowTests`' first case,
against the verify skill's backend, emits `roadmap_verb` (open, publish, copy, link) and `roadmap_export` (open and
saved) as the owner shares and exports, then `roadmap_tree_attach` (open, paste readable, fork, attach) with
`fork_attempt` and `fork_claim` in mode instant as the reader forks the pasted link first, each with only the labels its
row names.
The room's drive against `tools/roadmap-e2e/drive_stack.py` (the verify skill's "Roadmap, and the three rooms
together") runs the end-to-end cases of the roadmap spec's §10 and keeps each case's events, write lines and Sentry events.
Each case fails unless every event its steps name arrived, and fails where an event's labels or an envelope, its header's
DSN aside, hold a title or step text the case wrote, an id its browsers planted, the email of an account the stack signed
in, or `127.0.0.1` or `localhost`, the hosts every address of the stack names. When the stack closes it searches every log and record it wrote
for each session it signed in and each AI pass and installation credential, and fails the run on any.
`-board roadmap-unreadable` forces `roadmap_read` (unexpected)
and `-board roadmap-unwritable` `roadmap_write` (storage, write mark); each arrives at the envelope collector as one
handled event with its allowlisted tags and no message, request, user, extra or breadcrumbs, beside its `client_error`
event, and so do `roadmap_file` and `roadmap_canvas` (budget frames), beside 17 App Hang reports of the simulator. Every
property of every event passes the allowlist, and neither the events nor the envelopes hold a fixture's roadmap, step,
subtask, note, link or guide text, an email, an address or an id. The run reaches no `roadmap_layout`, `roadmap_plant`,
`roadmap_progress`, `roadmap_fork` or `roadmap_subscribe`: no board seats a loop or refuses a plan, and the boards' covers
answer their own requests. Local evidence is `.claude/scratch/roadmap-ios/events-arrive/evidence/` (`rows.txt`,
`timeline.txt`, `analysis.json`, `envelopes.jsonl`). These checks establish the named local paths, not Amplitude
forwarding or production Sentry receipt.

## Coach engine libraries

The `Agent` and `WindmillPlatform` packages expose telemetry ports for their library integration. The App's gym Coach
routes them through `GymCoachTelemetry` (`App/Sources/Gym/Coach/Turn/GymCoach.swift`): `hostFailure()` reports
`agent-host` (kind host) for an unexpected fault of the host, `AiDiagnostics` reports `ai-call` and `ai-pass` with their kinds (transport, wire, code,
refusal, credentials where the phone cannot read its own credentials, proxy-5xx where the pass door fails behind a
proxy; a connection the phone knows is gone reports nothing), the ability and turn outcomes become `coach_ability` and
`coach_turn` above, and its own wiring reports `gym_coach_turn`: refusal where a turn's record refuses a write of the
turn's own (its text, a call's record or its end; once a turn, however many of its writes are refused, with no
`agent-host` beside it, and the turn ends `failed` `host-fault`) or a turn nobody ended refuses the sweep's
`interrupted` (once for each message while the app runs); storage where a turn's records cannot be written, ended or
withdrawn, a mark cannot be read back, the picture row of the question being sent is missing or unreadable, or the
sweep of the messages cannot run (once while the app runs, however many minutes it fails, sync live or not); decode
where the sweep finds a Coach message whose calls or receipt this build cannot read (once for each message while the
app runs), which no other path reports; and unexpected where its seat or profile cannot be built. An answer past the
text's bound is held cut and `truncated`, and an answer's U+0000 removed, with no report. A Share door answer the phone
cannot read reports as the Share sheet reports it, `gym_rest` (kind decode) with its `api_request_failed` event. The App's Roadmap Coach
routes them (`App/Sources/Roadmap/Coach/RoadmapTurnHost.swift`, `CoachTelemetry`): `hostFailure()` reports `agent-host`
(kind host), `AiDiagnostics` reports `ai-call` and `ai-pass` with their kinds, the ability and turn outcomes become
`roadmap_coach_ability` and `roadmap_coach_turn` above, a turn's record that refuses a write of the turn's own (a round,
its text, its end or its withdrawal) reports `roadmap-coach-turn` (kind refusal, with the refusal's `code`: roadmap's kind,
or the sync engine's code where roadmap has none, else `other`; once a turn, however many of its writes are refused, with no
`agent-host` beside it: the turn ends `failed`, told `host-fault` where a round, its text or its end was refused and as it
was asked to end where its withdrawal was; an end or a withdrawal the record refused leaves its state alone, with its mark
cleared, and where the record refuses that too the mark lets go of the turn), a failure of the App's own wiring around a
turn (a seat it cannot read, its records written or withdrawn before the engine runs, or a profile that cannot be built)
reports `roadmap-coach-turn` (kind storage or unexpected; the profile with cause profile), a direct write whose journal could not be let go reports `roadmap_write` with write coachWrite, and
History's delete that throws reports it with write coachDelete, and words typed to Coach that the phone could not keep or let go with write coachDraft. A proposal's decisions report
`roadmap-coach-apply` (kind storage or unexpected) where the review's opening, Apply, its settling or Reject
throws, and where Coach settles a row found applying as it starts; a refused Apply is an event, never an Issue. A photo
the library, a file or the camera fails to hand over reports `roadmap-coach-photo` (kind unexpected); a view of Coach's
records that fails, and a read for the conversation, History, a card, the review, or what was typed in a chat or a photo kept on
the phone that throws, report `roadmap-coach-read` (kind storage or unexpected) once for each kind while the app lives; and
the sweep of photo rows as Coach starts reports `roadmap-coach-turn` where it throws.
A photo stays on the phone in its picture row and leaves it only as the model copy the AI service holds for the turn; a
file that is no photo is a notice in the composer, never an Issue. History's delete asks once and is final, and tells no event: Roadmap Coach §13 names
none. Journal Talk's check and its driver route `AiDiagnostics` through `TalkTelemetry` (`App/Sources/Journal/Talk/TalkAccess.swift`)
onto the same reports. The App's gym Coach keeps its own event and failure routes above. `Agent.Telemetry`
receives one ability outcome with a profile-allowlisted name (unknown names become `unoffered`)
and bounded refusal code, and one turn outcome with state, seat kind, bounded code, rounds,
admitted executions, gate refusals, answer bytes and elapsed milliseconds. Host-returned codes
outside the profile and engine allowlists become `unknown` in telemetry. Its `hostFailure()` port
carries no data and must report static operation `agent-host`: unexpected host/storage/runtime
failures at open, recovery, marks, visible text, ability checks/execution or completion use this port,
and the turn ends `failed` `host-fault`. Expected record-gone, stale-seat and host refusals produce no Issue, nor does
`HostFailure.recordRefused`, which the host reports itself. These failures are distinct
from AI wire defects.

`AiDiagnostics` receives only static operation `ai-call` or `ai-pass` and kind `wire`, `refusal`, `code`,
`transport`, `credentials` or `proxy-5xx`. It reports malformed answers, unexpected transport failures, defect
refusal codes, credentials the phone could not read, and a 5xx from the pass door that names no refusal, which the
client answers with its own code `proxy-5xx`: gym Coach and Roadmap Coach say *Coach didn’t answer. Try again in a
moment.*, Talk's check reads it as Busy, and a Talk take reads it as a door that never opened. Offline connections, call and result answers without a valid service refusal, recognized
temporary pass refusals and actionable refusals create no Issue. Recovery `call_unknown` is quiet because its mark
may precede dispatch; a live `call_unknown` remains a defect. A pass-expired answer refreshes once;
a second reports a defect. Picture repair follows the same once-only rule. Passes, installation and
session credentials, seat keys, call IDs, prompts, questions, text deltas, assistant carry and tool
inputs/results never enter these ports. The shared-story tests assert complete telemetry traces;
platform tests reject malformed event, allowance, pass and refusal shapes before delivery, assert
delayed old-seat replies cannot publish allowance or authorize another seat, and prove a suspended
response ends at the whole-round deadline. Host fault tests assert only `agent-host`, with no raw
error text. Offline pass and picture requests map to the offline outcome without an Issue.
