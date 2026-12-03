# Backend observability

`SENTRY_DSN` enables Sentry Issues for uncaught request exceptions and handled failures reported
through `FailureReporter`, and level-warning events for the expected events filed through
`reportWriteWarning`: never the one failure a request reports, and under a per-minute cap apart from
the failures' cap, so no burst of them drops a failure. A lapsed AI hold's release is their one
caller.
`SENTRY_ENVIRONMENT` identifies the deployment and `SENTRY_RELEASE` identifies its build. Unexpected
request exceptions carry their compiled exception type and matched route, excluding their raw
messages. Audited application `LOG_*` messages are forwarded separately as structured Sentry Logs; a
log at error level does not by itself create an Issue. Every composition root installs a
privacy-safe exception handler before forwarding. It preserves the server JSON 500 response and the
standalone host's framework error response. Framework, vendor and unknown-source log bodies become a
fixed diagnostic; only a bounded filename and line number remain.

Coach history's optional `answerPreview` is response content, never a diagnostic property. Its
owner-scoped bounded read adds no mutation or product event. Unexpected projection failures use the
existing privacy-safe request exception boundary with the matched `/v1/gym/threads` route; no
question, answer, thread identity, SQL or raw database exception enters that report.

Each write boundary emits one `write {…}` completion record with static `operation`, bounded
`product` and `door`, `outcome`, numeric `duration_ms` rounded to 0.01 ms, and an internally generated
`request_id`, and `refused`, a count, on a write that refused parts of itself while the rest applied — the pointers it
sent steps that own a subtree (`SPEC.md`, Model, Legacy pointers) — whatever its outcome, absent when none was and on a
dry run, which writes nothing. Exactly one successful outer door completion is INFO per request; nested successful
admissions, commands, publication, server calls and MCP transport use DEBUG. MCP write tools own the
INFO completion instead of their transport. Refusals use WARN and failures ERROR at every boundary; a write
that lands nothing completes `unchanged`, and one a person stopped `stopped`, at the level `ok` would take, and
neither creates an Issue.
`WINDMILL_LOG_LEVEL` controls emitted levels and `SENTRY_LOG_LEVEL` independently controls forwarding;
both default to INFO. Use DEBUG for inner outcomes and timings. Background runs emit a completion only
after a committed write or failure. Session refresh emits only for a matched UPDATE or failure; its
successful housekeeping completion always uses DEBUG, including authenticated read requests.
HTTP response codes, engine codes and tool outcomes are read without modifying wire objects.
Refusals without a machine code use `http_NNN` or `refused`. Expected refusals — unavailable
configuration, a busy gym engine, rate limits, invalid tool arguments and every 4xx, a retired path's
410 included — never create Issues.
AI allowance, funding and pricing 503 refusals keep their bounded codes on the
matching HTTP routes. Accounting failures and unknown 503 responses remain Issues.
The access log writes one `http …` line per request a handler takes, at the same split: ERROR once the request's write
observation failed or reported a failure, whatever it answered; otherwise INFO for traffic, WARN for every
4xx and for a 5xx its route reads as an expected refusal (`writeHttpOutcome` under the route's static
operation and its policy, a read route's included), ERROR for every other 5xx. Its `caller=` is the account the request
was served as, `anon` for one that sends no credential, or `refused` or `lapsed` for credentials that fail (`SentCaller`,
`platform/adapters/http/Caller.h`), so a refused credential is a WARN line and never an Issue. A socket's upgrade line
is written as the connection upgrades, after its gate has read the caller. An upgrade a gate refuses (`/v1/socket`,
`/v1/sync/live`) writes no access line: its one line is a WARN `write` completion under `roadmap.ws.upgrade` or
`sync.live.upgrade`, door `websocket`, naming the refusal (`untrusted-origin`, `malformed`, `upgrade-required`,
`unauthenticated`, `unavailable`).
A full worker-pool queue answers 503 `unavailable` (the App Store claim door, `subscriptions_unavailable`) and files one
`worker_pool.saturated` Issue per five minutes per pool (`FailureWindow`), the pool named in its detail; a stopping pool files none. A push whose
bind fails transiently answers 503 `unavailable` and files one `sync.push.bind_unavailable` Issue per five
minutes, with the exception type.
Unexpected exceptions and unclassified 5xx create Issues grouped by static operation and compiled
exception type; the Issue's `tags.request_id` matches its completion. Nested boundaries share the
request state and report its first unexpected failure once. Admission, command and postcommit
publication are separate completions: a failed watcher leaves the committed admission successful.

`WriteRoutes` registers all HTTP handlers, automatically wrapping mutating verbs and explicitly
marking GET authentication/OAuth writes. The early advice finds declared write routes before rate
limiting. Its callback and `observedHttpCallback` carry the request state across asynchronous work.
Account closure, legacy and recoverable, uses `platform.DELETE.v1.me`; receipt reads use
`auth.account.closure.read`. Their completions carry only bounded outcomes. A close that reaches the
account also carries `revoked_keys`, how many API keys that request revoked as a count bucket (`0`, `1`,
`2-5`, `6-20`, `over-20`): `0` for a replay or for a refusal met there; a request refused before it
(malformed, account-mismatch, signed out) carries none. Storage failures report
under the same static operations even when the client receives `pending`; expected malformed,
account-mismatch, clock-ahead, unauthenticated and unavailable results create no Issue. Receipt
retention is counted in `platform.retention`. No account/operation id, proof, digest or deadline
enters these observations. OAuth admission races return the existing `login_required` or
`invalid_grant` refusal on their existing route completion, without an Issue.
`WriteRoutes::retire` registers the 20 retired gym write paths listed in `products/gym/routes.cpp`,
and the four writes and four reads of roadmap's own sync listed in
`products/roadmap/routes.cpp`; `WriteRoutes::retireSocket` retires `/v1/socket`, its upgrade refused by a gate and a
plain GET of it answered as a retired read, both under `roadmap.GET.v1.socket`. Each answers 410
`client-update-required` before authentication with nothing behind it and emits one WARN completion with outcome
`client-update-required`, without an Issue, and the rate limiter skips it (`retiredRoute`). MCP's `CompositeToolHost`, Coach's `AskTools` and roadmap's `ScopedToolHost`
dispatch by their access declarations; `ScopedToolHost` refuses the tools it withholds from a run
(`create_tree`, `list_trees`, `delete_tree`, `update_tree`) before it opens any observation, so a run
emits only the roadmap operations listed below; an argument it withholds (`opens`) completes the tool's own
operation as `refused`. Sync admission instruments every intent and catalog command;
it validates labels against its sealed registry, and a product refusal code (gym's `plan-logged` and `session-finished`
on a workout plan write, `proposal-superseded` on a workout proposal out of date) completes at WARN under that
code with no Issue; the movement and the reason stay in the result detail, off the log. `Heartbeat` and `MailSweep` cover scheduled work
and mail slots. A tool process writes its structured logs to stderr and keeps stdout for what it answers. Every composition root stops its heartbeat, worker and vendor producers before draining logs and
envelopes. `ObservabilityLifetime` preserves producer dependencies, stops producers in reverse order,
then closes and joins the writer, including stdio EOF and exception exits. Sentry shutdown cancels its
timer, waits for pending envelopes and releases its HTTP client before stopping its loop.

Stdout/stderr output uses one joinable asynchronous writer and a queue of at most 1,024 records, each
at most 8,192 bytes. Request threads never write or flush the output stream. The writer uses
nonblocking `write(2)` and `poll`, without a stdio lock. This bounds pipe/socket/terminal
backpressure; a kernel filesystem stall can delay regular-file writes. A full queue or oversized record is dropped
and counted; overflow reports occur at most once every five seconds and once for a remaining count
on shutdown. Sentry receives these counts independently of the output sink. Its own log buffer is
bounded and accounts for overflow separately. Shutdown stops acceptance and allows two seconds to
drain, then joins after preserving pending records and loss counts in a private emergency file.
The file defaults to `/tmp/windmill-<pid>.emergency.log`; `WINDMILL_LOG_EMERGENCY_FILE` overrides it.
The emergency sink must be a regular file, opened without following symlinks and with mode 0600.
After producer shutdown, framework and Sentry delivery cleanup diagnostics are suppressed.
Only sanitized, preformatted records enter this file. Its `log_queue_loss` summary includes attempted,
written, recovered, dropped and unrecovered (`lost`) counts. SIGABRT, SIGSEGV, SIGBUS, SIGILL, SIGFPE
and SIGTRAP use a signal-safe path over the committed queue slots and preopened file, then re-raise
the signal. Fatal delivery may leave a partial primary record; the emergency record carries the same
request id. Queue overflow cannot recover an unqueued record and reports its count. If the emergency
file cannot be opened, recoverable output and Sentry still receive shutdown counts; a fatal signal
cannot send a network report. Admission keeps ordered feed publication inside the scope mutex and
emits publication/digest completions after releasing the transaction and mutex.

No completion or Issue contains request/response bodies, names, journal text, training notes,
questions/answers, email addresses, cookies, tokens, raw exception messages, digest values, cursors,
replica ids or caller-supplied deduplication ids. Existing authentication/access diagnostics use
account UUIDs; new completion records use no account identifier. Access paths are matched templates
or `unmatched`. Machine-code allowlists discard arbitrary body strings. Exception messages remain
available only to existing application responses/storage where those contracts require them.

Coach's shared `ask.run` observation spans admission, model execution and conversation persistence;
`ask.stop` covers recovery and stop persistence. A generation the lifter stopped completes `ask.run` as
`stopped` at the level `ok` takes, with no Issue, also when the Stop cut a model round short; a phone
turn's stop ends in its `coach_turn` line as `state=stopped`, likewise with no Issue. Each offered write ability has its own completion.
Provider/model failures use fixed diagnostics. Fuse denials are classified per invocation; prior
denials do not suppress later transport or malformed-response Issues. Usage-ledger writes have
their own `ai.usage.record` observation, including private-loop callbacks without request context. An absent vendor key leaves the Coach POST route
unmounted; its declaration coverage is still tested with injected fakes.

The `/v1/events` endpoint accepts anonymous or authenticated client batches:

```json
{
  "sessionKey": "client-session-uuid",
  "platform": "android",
  "events": [
    {
      "id": "event-uuid",
      "name": "gym_ask_outcome",
      "clientMs": 1789550000000,
      "props": {"outcome": "failed", "failure_kind": "timeout"}
    }
  ]
}
```

`platform` is optional and accepts `android`, `ios` or `web`. When present it overrides
`props.platform` for each event and becomes Amplitude's platform field. Without it, existing event
properties are preserved. The user comes exclusively from the Bearer session or session cookie.
Names must be lowercase snake case; properties must be flat JSON within 1 KB, including the
platform. Batches accept at most 50 valid events and sessions are limited to 2,000 events per day.
Clients own their event/property allowlists and must exclude user content and credentials. An event
named after one only the server records, the six `subscription_*` lifecycle events below and `ai_spend`,
drops alone, and a batch whose session key starts `subscription-` or is `windmill-backend`, the device
keys the server's own events are told under, is refused with 400: no client can forge a server event or
take its insert ID.

An event's optional `id` uses the same bounded alphabet as `sessionKey`: 1–64 letters, digits,
hyphens or underscores. It gives Amplitude the stable insert ID `sessionKey:id`, including when a
client retries events in a different batch. An event without an `id` keeps its timestamp/name/index key.

`202 {"accepted":N}` means the accepted events reached Postgres. It does not confirm delivery to
Amplitude. `AMPLITUDE_API_KEY` enables forwarding and `AMPLITUDE_HOST` chooses the region
(`api2.amplitude.com` by default, `api.eu.amplitude.com` for EU). Transport errors, 429 and 5xx get
up to three attempts with the same payload, waiting one then two seconds between retries. A numeric
`Retry-After` overrides that wait, capped at 30 seconds; other errors are terminal. Exhausted network/5xx
failures create an Issue at `amplitude.forward`; 4xx/429 are logged refusals. Storage and dispatch exceptions
are also reported, using fixed diagnostics without event properties or API keys.

Client-batch forwarding is held in memory, has no durable outbox and stops on process exit. Postgres keeps the
accepted rows, with no automatic replay of client batches to Amplitude. Repeated accepted client batches can
create duplicate Postgres rows; the stable event ID deduplicates the Amplitude mirror. An unset
Amplitude key intentionally disables forwarding and the server-event resend pass below.

A renewal, a failed charge or a refund happens with no device present, so the subscription follower
records those events itself ([subscriptions.md](../docs/foundation/subscriptions.md) §10), into the same
`events` table and through the same forwarder: `subscription_started`, `subscription_renewed`,
`subscription_renewal_turned_off`, `subscription_payment_failed`, `subscription_expired` and
`subscription_revoked`, one for each such event the ledger tells: a refund that revokes a subscription
still renewing turns its renewal off too, so it sends `subscription_renewal_turned_off` and then
`subscription_revoked`. Each carries exactly `store` (`app_store`, `play_store`, `paddle` or `unknown`),
`environment` (`production` or `sandbox`) and `offer_kind` (`none`, `free_trial`, `introductory`,
`promotional`, `offer_code`, `win_back` or `unknown`); a word the feed's contract does not name yet reads
`unknown`. The account the feed entry names is the row's `user_id` and Amplitude's `user_id`, never a
property, and the event names no device. An event that is no one's, a start before the purchase is bound
or one naming an account this backend no longer holds, names no user: its `device_id` is `subscription-`
and 32 hex characters of the SHA-256 of the subscription's id. No event the server sends names both, so
nothing Amplitude receives ties a device to an account; the backend itself can, since the copy's
entitlement names its subscription, for as long as `account_entitlements` holds that account's row.
`time` is the store's instant.

An event's key is 32 hex characters of the SHA-256 of the subscription's id, the name and that instant,
carried on the row as `server_key`. `server_event_keys` keeps every key after retention or an erasure
deletes the row, so a page read again and a rebuild record nothing twice. That rests on a restored ledger
replaying the same statements: a renewal the service hears again through another observation, stamped at
another instant, is recorded again. Two events of one name for one subscription at one instant are one
row. The insert ID is the key, after `device_id:` when there is one. The forward runs once the page has
committed; a page that rolls back forwards nothing. When Amplitude confirms delivery (HTTP 2xx), the row's
`forwarded_at` timestamp is set in Postgres under a 250 ms bounded database deadline so a slow database never
stalls Amplitude's event loop; if the initial forward fails after its retries or the confirmation is lost or
times out, `forwarded_at` stays null. While `AMPLITUDE_API_KEY` is set, `ServerEventResender` scans due
unforwarded server events (`server_key IS NOT NULL AND forwarded_at IS NULL`, at least 30 s old, still within
`events` retention and not erased with their account) every 60 s in bounded batches of 50, resending each with
the exact same `insert_id` so Amplitude deduplicates and marking `forwarded_at` once confirmed. Transient
failures (network, 429, 5xx) back off per row from 2 min to 60 min and stop the pass after 3 consecutive
failures; non-429 4xx rejections back off per row from 1 h to 24 h without tripping the circuit breaker so
healthy events behind them still deliver. While `AMPLITUDE_API_KEY` is unset, the resend worker stays off and
`forwarded_at` stays null without errors or retries. A sandbox purchase costs its buyer nothing; it is recorded
with `environment: sandbox`, and analysis of subscribers excludes it by that property.

The inventory has 91 HTTP write registrations: REST platform 27, roadmap 13 (four of them retired paths of roadmap's own
sync), gym 33 (20 of them retired paths), journal 11, probe 2; sync 3; MCP transport 2. Excluding the two dev routes
leaves 89 production HTTP operations. MCP has one write operation
per write tool in the tables below, and a compatibility alias shares its canonical operation. Coach
has ask's operations and one per gym ability and per roadmap ability a tend is offered, each in the
tables below. The catalogs have twenty-two production commands (gym 9, journal 2, roadmap 11: five of its own and
the engine's three captures and three restores), plus
fourteen probe commands. Background coverage includes 26 scheduled/stage
operations plus sync publication, Amplitude forwarding, server-event forwarding confirmation and the AI usage ledger
(30 background operations). Server-origin entry points include the gym door, ServerCall metadata, session refresh,
signup fork and the erasure of an account a sign-in finds past its grace.

The HTTP coverage test enumerates every source registration, rejects alternate registration APIs,
and requires the shared registrar, including handlers in headers and computed method lists; a second
case requires the registered retired paths to equal the Retire rows of gym's route ledger, and roadmap's routes case
(`test/products/roadmap/RoutesTest.cpp`) every route its registration declares, with its static operation. `roadmap_routes` asks the real server each of them, and reads its
refusal lines back. MCP,
Coach and command tests enumerate the real catalogs and exercise each write through the dispatcher
or admission. Failure, refusal, asynchronous correlation, exact JSON preservation and callback
exception cases use capture sinks. Every test source is listed in `CMakeLists.txt`. Process-level
`log_lifecycle` regressions run `windmill_log_lifecycle_probe` through 500 rejected MCP writes at EOF and SIGABRT
with unread stderr, and through shutdown with a permanently full stderr pipe.
Queue, heartbeat, session and dispatcher tests cover bounded shutdown/loss accounting, idle ticks,
actual writes, one INFO completion per request id and two-decimal duration serialization.

Client scope digest mismatches, doubts and scheduled re-pulls are local client transitions. The
server receives only a scope and cursor, so it cannot label a request as an actual client mismatch
or doubt. It logs each scope pull/reset and intent/call digest disagreement. Scope digests are
maintained transactionally; admission/pull do not perform a new full-table digest scan.

In the table, **completion** means all six fields above; **unexpected** means a correlated Issue
with static operation and compiled type, excluding expected refusals. Export/download reads are
listed separately because their only server writes are authentication refresh or lazy settlement.

| Path / boundary | Operation | Logged | Sentry Issues |
| --- | --- | --- | --- |
| Restore epoch tool (platform; tool) | `sync.epoch.rotate` | completion: `ok`, `already-applied`, argument/configuration refusal, `epoch-mismatch` or failure; no epochs | unexpected |
| Subtree inventory tool (roadmap; tool; reads only) | `roadmap.subtree.inventory` | completion: `ok`, `configuration-unavailable` or failure; the counts go to stdout, never to a log line | unexpected |
| Demo seeder (roadmap; tool) | `roadmap.seed-demo` | completion, its verdict the outcome: INFO for `seeded` or `present`, WARN for `noSource` or `stops`, ERROR on a failure; the counts go to stdout, never to a log line | unexpected |
| `PATCH /v1/journal/nudge` (journal; rest) | `journal.PATCH.v1.journal.nudge` | completion; bounded refusal or result | unexpected |
| `POST /v1/journal/nudge/pause` (journal; rest) | `journal.POST.v1.journal.nudge.pause` | completion; bounded refusal or result | unexpected |
| `POST /v1/journal/nudge/unsubscribe` (journal; rest) | `journal.POST.v1.journal.nudge.unsubscribe` | completion; bounded refusal or result | unexpected |
| `POST /v1/admin/journal/nudge/sweep` (journal; rest) | `journal.POST.v1.admin.journal.nudge.sweep` | completion; bounded refusal or result | unexpected |
| `POST /v1/journal/echoes/{triggerDay}/offer/dismiss` (journal; rest) | `journal.POST.v1.journal.echoes.triggerday.offer.dismiss` | completion; bounded refusal or result | unexpected |
| `POST /v1/journal/echoes/{triggerDay}/dismiss` (journal; rest) | `journal.POST.v1.journal.echoes.triggerday.dismiss` | completion; bounded refusal or result | unexpected |
| `POST /v1/journal/echoes/{triggerDay}/{matchDay}/dismiss` (journal; rest) | `journal.POST.v1.journal.echoes.triggerday.matchday.dismiss` | completion; bounded refusal or result | unexpected |
| `POST /v1/journal/echoes/{triggerDay}/{matchDay}/useful` (journal; rest) | `journal.POST.v1.journal.echoes.triggerday.matchday.useful` | completion; bounded refusal or result | unexpected |
| `POST /v1/journal/echoes/{triggerDay}/{matchDay}/opened` (journal; rest) | `journal.POST.v1.journal.echoes.triggerday.matchday.opened` | completion; bounded refusal or result | unexpected |
| `POST /v1/admin/journal/echo/sweep` (journal; rest) | `journal.POST.v1.admin.journal.echo.sweep` | completion; bounded refusal or result | unexpected |
| `POST /v1/journal/transcribe` (journal; rest) | `journal.POST.v1.journal.transcribe` | completion; bounded refusal or result | unexpected |
| `POST /v1/trees`, `PATCH /v1/trees/{id}`, `DELETE /v1/trees/{id}` and `PUT /v1/trees/{tree}/steps/{step}/subtree` (roadmap; rest; retired) | `roadmap.POST.v1.trees`, `roadmap.PATCH.v1.trees.id`, `roadmap.DELETE.v1.trees.id`, `roadmap.PUT.v1.trees.tree.steps.step.subtree` | completion; `client-update-required` | none: expected refusal |
| `GET /v1/trees`, `GET /v1/trees/{id}`, `GET /v1/trees/{id}/guides`, `GET /v1/trees/{id}/diagnostics`, and `/v1/socket`'s upgrade and plain GET (roadmap; rest; retired) | `roadmap.GET.v1.trees`, `roadmap.GET.v1.trees.id`, `roadmap.GET.v1.trees.id.guides`, `roadmap.GET.v1.trees.id.diagnostics`, `roadmap.GET.v1.socket` | completion; `client-update-required` | none: expected refusal |
| `POST /v1/trees/{id}/fork` (roadmap; rest) | `roadmap.POST.v1.trees.id.fork` | completion; bounded refusal or result; `not-a-root` for a subtree's id; `bad-request-id` for a request key that could name a part or runs past 128 characters; `busy` (503) for a fork the engine could not take now and `request-conflict` (409) for a key sent before with another fork | unexpected |
| `PUT /v1/trees/{id}/og-image` (roadmap; rest) | `roadmap.PUT.v1.trees.id.og.image` | completion; bounded refusal or result | unexpected |
| `PUT /v1/trees/{id}/og-video` (roadmap; rest) | `roadmap.PUT.v1.trees.id.og.video` | completion; bounded refusal or result | unexpected |
| `POST /v1/trees/{id}/tend` (roadmap; rest) | `roadmap.POST.v1.trees.id.tend` | completion; bounded refusal or result. A refused run answers 200 and its line carries the refusal at WARN — `prompt-empty`, `prompt-too-long`, `not-enabled`, `no-such-tree` (absent or private), `not-yours`, `nobodys-tree`, `out-of-allowance`, `out-of-budget` — and starts no `roadmap.tend.run` | unexpected |
| `PATCH /v1/reminders` (roadmap; rest) | `roadmap.PATCH.v1.reminders` | completion; bounded refusal or result | unexpected |
| `POST /v1/reminders/pause` (roadmap; rest) | `roadmap.POST.v1.reminders.pause` | completion; bounded refusal or result | unexpected |
| `POST /v1/reminders/unsubscribe` (roadmap; rest) | `roadmap.POST.v1.reminders.unsubscribe` | completion; bounded refusal or result | unexpected |
| `POST /v1/admin/reminders/sweep` (roadmap; rest) | `roadmap.POST.v1.admin.reminders.sweep` | completion; bounded refusal or result | unexpected |
| `POST /v1/gym/exercises` (gym; rest; retired) | `gym.POST.v1.gym.exercises` | completion; `client-update-required` | none: expected refusal |
| `PATCH /v1/gym/exercises/{id}` (gym; rest; retired) | `gym.PATCH.v1.gym.exercises.id` | completion; `client-update-required` | none: expected refusal |
| `POST /v1/gym/sessions` (gym; rest; retired) | `gym.POST.v1.gym.sessions` | completion; `client-update-required` | none: expected refusal |
| `POST /v1/gym/sessions/import` (gym; rest) | `gym.POST.v1.gym.sessions.import` | completion; bounded refusal or result | unexpected |
| `POST /v1/gym/sessions/{id}/sets` (gym; rest; retired) | `gym.POST.v1.gym.sessions.id.sets` | completion; `client-update-required` | none: expected refusal |
| `PATCH /v1/gym/sessions/{id}/sets/{setId}` (gym; rest; retired) | `gym.PATCH.v1.gym.sessions.id.sets.setid` | completion; `client-update-required` | none: expected refusal |
| `DELETE /v1/gym/sessions/{id}/sets/{setId}` (gym; rest; retired) | `gym.DELETE.v1.gym.sessions.id.sets.setid` | completion; `client-update-required` | none: expected refusal |
| `POST /v1/gym/sessions/{id}/finish` (gym; rest; retired) | `gym.POST.v1.gym.sessions.id.finish` | completion; `client-update-required` | none: expected refusal |
| `DELETE /v1/gym/sessions/{id}` (gym; rest; retired) | `gym.DELETE.v1.gym.sessions.id` | completion; `client-update-required` | none: expected refusal |
| `POST /v1/gym/routines` (gym; rest; retired) | `gym.POST.v1.gym.routines` | completion; `client-update-required` | none: expected refusal |
| `PUT /v1/gym/routines/{id}` (gym; rest; retired) | `gym.PUT.v1.gym.routines.id` | completion; `client-update-required` | none: expected refusal |
| `DELETE /v1/gym/routines/{id}` (gym; rest; retired) | `gym.DELETE.v1.gym.routines.id` | completion; `client-update-required` | none: expected refusal |
| `POST /v1/gym/proposals/{id}/apply` (gym; rest; retired) | `gym.POST.v1.gym.proposals.id.apply` | completion; `client-update-required` | none: expected refusal |
| `POST /v1/gym/proposals/{id}/dismiss` (gym; rest; retired) | `gym.POST.v1.gym.proposals.id.dismiss` | completion; `client-update-required` | none: expected refusal |
| `PUT /v1/gym/preferences` (gym; rest; retired) | `gym.PUT.v1.gym.preferences` | completion; `client-update-required` | none: expected refusal |
| `PUT /v1/gym/notes` (gym; rest; retired) | `gym.PUT.v1.gym.notes` | completion; `client-update-required` | none: expected refusal |
| `PUT /v1/gym/notes/{id}` (gym; rest; retired) | `gym.PUT.v1.gym.notes.id` | completion; `client-update-required` | none: expected refusal |
| `DELETE /v1/gym/notes/{id}` (gym; rest; retired) | `gym.DELETE.v1.gym.notes.id` | completion; `client-update-required` | none: expected refusal |
| `PUT /v1/gym/bodyweight/{dateLocal}` (gym; rest; retired) | `gym.PUT.v1.gym.bodyweight.datelocal` | completion; `client-update-required` | none: expected refusal |
| `DELETE /v1/gym/bodyweight/{dateLocal}` (gym; rest; retired) | `gym.DELETE.v1.gym.bodyweight.datelocal` | completion; `client-update-required` | none: expected refusal |
| `PUT /v1/gym/threads/{thread}/attachments/{id}` (gym; rest) | `gym.PUT.v1.gym.threads.thread.attachments.id` | completion; bounded refusal or result | unexpected |
| `POST /v1/gym/threads/{thread}/generations/{request}/stop` (gym; rest) | `gym.POST.v1.gym.threads.thread.generations.request.stop` | completion; bounded refusal or result | unexpected |
| `DELETE /v1/gym/threads/{id}` (gym; rest) | `gym.DELETE.v1.gym.threads.id` | completion; bounded refusal or result | unexpected |
| `POST /v1/gym/sessions/{id}/share` (gym; rest) | `gym.POST.v1.gym.sessions.id.share` | completion; bounded refusal or result | unexpected |
| `DELETE /v1/gym/sessions/{id}/share` (gym; rest) | `gym.DELETE.v1.gym.sessions.id.share` | completion; bounded refusal or result | unexpected |
| `POST /v1/gym/sessions/{id}/corrections` (gym; rest; retired) | `gym.POST.v1.gym.sessions.id.corrections` | completion; `client-update-required` | none: expected refusal |
| `POST /v1/gym/log-shares` (gym; rest) | `gym.POST.v1.gym.log.shares` | completion; bounded refusal or result | unexpected |
| `DELETE /v1/gym/log-shares/{id}` (gym; rest) | `gym.DELETE.v1.gym.log.shares.id` | completion; bounded refusal or result | unexpected |
| `POST /v1/gym/ask` (gym; rest) | `gym.POST.v1.gym.ask` | completion; bounded refusal or result | unexpected |
| `POST /v1/gym/coach/turns` (gym; rest) | `gym.coach.turn.open` | completion; bounded refusal before the stream (`coach-*` — among them `coach-turn-stopped` at 409 for an open whose Stop came first, which ran no round — `anonymous_ai_unavailable` at 503 and every allowance code log as the code; the allowance codes answer 429), or the stream | unexpected; `coach-vendor-error` and `ai_accounting_unavailable` are failures |
| `POST /v1/gym/coach/turns/{turnId}/results` (gym; rest) | `gym.coach.turn.results` | completion; bounded refusal (`coach-bad-request`, `coach-turn-unknown`, `coach-turn-order`) or result | unexpected |
| `POST /v1/gym/coach/turns/{turnId}/stop` (gym; rest) | `gym.coach.turn.stop` | completion; bounded refusal (`coach-turn-unknown`, which leaves the tombstone an open of that id meets) or result | unexpected |
| `POST /v1/dev/sign-in` (probe; rest) | `probe.POST.v1.dev.sign.in` | completion; bounded refusal or result | unexpected |
| `POST /v1/dev/sync/epoch` (probe; rest) | `probe.POST.v1.dev.sync.epoch` | completion; bounded refusal or result | unexpected |
| `POST /mcp (MCP_PATH)` (platform; mcp) | `mcp.transport` | completion; bounded refusal or result | unexpected |
| `DELETE /mcp (MCP_PATH)` (platform; mcp) | `mcp.session.delete` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/magic-link` (platform; rest) | `platform.POST.v1.auth.magic.link` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/verify` (platform; rest) | `platform.POST.v1.auth.verify` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/verify-code` (platform; rest) | `platform.POST.v1.auth.verify.code` | completion; bounded refusal or result | unexpected |
| `GET /v1/auth/google/start` (platform; rest) | `auth.google.start` | completion; bounded refusal or result | unexpected |
| `GET /v1/auth/google/callback` (platform; rest) | `auth.google.callback` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/apple` (platform; rest) | `platform.POST.v1.auth.apple` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/apple/create` (platform; rest) | `platform.POST.v1.auth.apple.create` | completion; bounded refusal or result | unexpected |
| `DELETE /v1/me/sign-in-methods/apple` (platform; rest) | `platform.DELETE.v1.me.sign.in.methods.apple` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/apple/native` (platform; rest) | `platform.POST.v1.auth.apple.native` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/link` (platform; rest) | `platform.POST.v1.auth.link` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/logout` (platform; rest) | `platform.POST.v1.auth.logout` | completion; bounded refusal or result | unexpected |
| `PATCH /v1/me` (platform; rest) | `platform.PATCH.v1.me` | completion; bounded refusal or result | unexpected |
| `DELETE /v1/me` (platform; rest) | `platform.DELETE.v1.me` | completion; bounded refusal or result; `revoked_keys`, the API keys the close revoked as a count bucket | unexpected |
| `POST /v1/account-deletion/result` (platform; rest) | `auth.account.closure.read` | completion; bounded receipt availability only | unexpected |
| `DELETE /v1/sessions` (platform; rest) | `platform.DELETE.v1.sessions` | completion; bounded refusal or result | unexpected |
| `DELETE /v1/sessions/{id}` (platform; rest) | `platform.DELETE.v1.sessions.id` | completion; bounded refusal or result | unexpected |
| `POST /v1/mcp-keys` (platform; rest) | `platform.POST.v1.mcp.keys` | completion; bounded refusal or result; `session-ended` (WARN, answered `401` as a signed-out caller is) when the account closed or the minting session ended before the key was stored | unexpected |
| `DELETE /v1/mcp-keys/{id}` (platform; rest) | `platform.DELETE.v1.mcp.keys.id` | completion; bounded refusal or result | unexpected |
| `POST /oauth/register` (platform; rest) | `platform.POST.oauth.register` | completion; bounded refusal or result | unexpected |
| `GET /oauth/authorize` (platform; rest) | `oauth.authorize` | completion; bounded refusal or result | unexpected |
| `POST /oauth/token` (platform; rest) | `platform.POST.oauth.token` | completion; bounded refusal or result | unexpected |
| `POST /v1/oauth/decision` (platform; rest) | `platform.POST.v1.oauth.decision` | completion; bounded refusal or result | unexpected |
| `DELETE /v1/oauth/grants/{clientId}` (platform; rest) | `platform.DELETE.v1.oauth.grants.clientid` | completion; bounded refusal or result | unexpected |
| `POST /v1/events` (platform; rest) | `platform.POST.v1.events` | completion; bounded refusal or result | unexpected |
| `POST /v1/feedback` (platform; rest) | `platform.POST.v1.feedback` | completion; bounded refusal or result | unexpected |
| `POST /mcp (MCP_PATH)` (platform; mcp) | `mcp.transport` | completion; bounded refusal or result | unexpected |
| `DELETE /mcp (MCP_PATH)` (platform; mcp) | `mcp.session.delete` | completion; bounded refusal or result | unexpected |
| `POST /v1/resend/webhook` (platform; rest) | `platform.POST.v1.resend.webhook` | completion; bounded refusal or result | unexpected |
| `GET /v1/sync/hello` (platform; sync) | `sync.hello` | completion; bounded refusal or result | unexpected |
| `POST /v1/sync/push` (platform; sync) | `sync.push` | completion; bounded refusal or result | unexpected |
| `POST /v1/sync/pull` (platform; sync) | `sync.pull` | completion; bounded refusal or result | unexpected |
| `MCP roadmap_create_tree` (and unambiguous `create_tree` alias) | `mcp.roadmap_create_tree` | completion; bounded refusal or result | unexpected |
| `MCP roadmap_create_subtree` (and unambiguous `create_subtree` alias) | `mcp.roadmap_create_subtree` | completion beside the create's own `roadmap.subtree.create` line, door `mcp`, both under one outcome: `ok` for a subtree created, `unchanged` at INFO for one the step already owned, a retry among them; the refusal's code for `kinds-refused`, `no-such-tree`, `not-yours`, `nobodys-tree`, `step-gone`, `depth-limit`, `step-opens-a-tree`, `save-pending` (WARN, no Issue), nothing created; `refused` for an argument the door cannot read — `nodeId` missing, `kinds` that is no list of kinds — which does not reach the create and writes no create line; `not-granted` for a grant without write; `failed` on both lines when the create throws | unexpected: the request's one report, under `roadmap.subtree.create` |
| `MCP roadmap_delete_tree` (and unambiguous `delete_tree` alias) | `mcp.roadmap_delete_tree` | completion; bounded refusal or result; `not-a-root` for a subtree's id | unexpected |
| `MCP roadmap_update_tree` (and unambiguous `update_tree` alias) | `mcp.roadmap_update_tree` | completion; bounded refusal or result | unexpected |
| `MCP roadmap_create_node` (and unambiguous `create_node` alias) | `mcp.roadmap_create_node` | completion; bounded refusal or result; `opens-not-yours` when an `opens` sent a step that owns no subtree names a tree that does not stand or is not the caller's; `opens-a-subtree` when it names a subtree of the caller's, nothing written; a pointer sent a step that owns a subtree — a present one the create lands on, or the deleted one it revives — that would change its register is answered in `opensRefused` on an `ok` line counting it as `refused`; `kind-unknown` when a `kind` names a kind the legend does not hold, `kind-hue-mismatch` when the `color` sent beside it is another hue than that kind wears, `kind-unnamed` when the node names neither `kind` nor `color` in a legend that has kinds and none of them terracotta | unexpected |
| `MCP roadmap_delete_node` (and unambiguous `delete_node` alias) | `mcp.roadmap_delete_node` | completion; bounded refusal or result; `branch-unconfirmed` when a step it deletes owns a subtree its `branches` do not name, nothing deleted | unexpected |
| `MCP roadmap_add_kind` (and unambiguous `add_kind` alias) | `mcp.roadmap_add_kind` | completion; bounded refusal or result | unexpected |
| `MCP roadmap_remove_kind` (and unambiguous `remove_kind` alias) | `mcp.roadmap_remove_kind` | completion; bounded refusal or result | unexpected |
| `MCP roadmap_update_kind` (and unambiguous `update_kind` alias) | `mcp.roadmap_update_kind` | completion; bounded refusal or result | unexpected |
| `MCP roadmap_import_subgraph` (and unambiguous `import_subgraph` alias) | `mcp.roadmap_import_subgraph` | completion; bounded refusal or result; `opens-not-yours` when an `opens` sent a step that owns no subtree names a tree that does not stand or is not the caller's; `opens-a-subtree` when it names a subtree of the caller's, nothing written, a dry run's too; `owns-a-subtree` when the graft, not a dry run, changed nothing, carried no `progress[]`, and an `opens` it sent a step that owns a subtree, whatever tree it named, was refused — one refused beside a graft that landed, or in a dry run, is answered in `opensRefused` on an `ok` line; every line but a dry run's counts the refused ones as `refused`; `kind-unknown` when a `kind` on any node names a kind the legend does not hold, `kind-hue-mismatch` when the `color` sent beside it is another hue than that kind wears, `kind-unnamed` when a node it would create names neither `kind` nor `color` and the legend the batch leaves has kinds and none of them terracotta; `branch-unconfirmed` when a `tombstone` step owns a subtree its `branches` do not name, nothing applied, a dry run's too; `opens-a-tree` when the graft changed nothing and its `progress[]` recorded no mark and had at least one refused as on a node that opens a tree; When the graft landed, `progress[]` rows the progress store fails to land answer `progressApplied: false` on an `ok` line and are reported as `roadmap.import.marks`; when it landed nothing — no node or kind sent, or only what the tree holds — the rows are the call, and their failure is this line's `failed` and its report; a clear of the marks on removed nodes that throws is its own `roadmap.import.clear_marks` line and leaves this one `ok` | unexpected |
| `MCP roadmap_update_nodes` (and unambiguous `update_nodes` alias) | `mcp.roadmap_update_nodes` | completion; bounded refusal or result; `opens-not-yours` when an `opens` sent a step that owns no subtree names a tree that does not stand or is not the caller's; `opens-a-subtree` when it names a subtree of the caller's, nothing written, a dry run's too; `owns-a-subtree` when the call, not a dry run, landed no tree op, carried no mark, and an `opens` it sent a step that owns a subtree, whatever tree it named, was refused — one refused beside a tree op that landed, or in a dry run, is answered in `opensRefused` on an `ok` line; every line but a dry run's counts the refused ones as `refused`; `kind-unknown` when a `kind` in any row names a kind the legend does not hold, `kind-hue-mismatch` when the `color` sent beside it is another hue than that kind wears. When a tree op landed in the call, marks the progress store fails to land answer `progressApplied: false` on an `ok` line and are reported as `roadmap.update_nodes.marks`; when none did — no tree field sent, or only fields the nodes hold — the marks are the call, and their failure is this line's `failed` and its report; `opens-a-tree` when the marks are the call, recorded none and had at least one refused as on a node that opens a tree | unexpected |
| `MCP roadmap_change_edges` (and unambiguous `change_edges` alias) | `mcp.roadmap_change_edges` | completion; bounded refusal or result | unexpected |
| `MCP gym_save_note` (and unambiguous `save_note` alias) | `mcp.gym_save_note` | completion; bounded refusal or result | unexpected |
| `MCP gym_start_session` (and unambiguous `start_session` alias) | `mcp.gym_start_session` | completion; bounded refusal or result | unexpected |
| `MCP gym_log_set` (and unambiguous `log_set` alias) | `mcp.gym_log_set` | completion; bounded refusal or result (`load-floor` for a load below its movement's load floor, `clock-ahead` for a set completed past the skew) | unexpected |
| `MCP gym_finish_session` (and unambiguous `finish_session` alias) | `mcp.gym_finish_session` | completion; bounded refusal or result (`bad-instant` for a finish before the start or the last set) | unexpected |
| `MCP gym_create_routine` (and unambiguous `create_routine` alias) | `mcp.gym_create_routine` | completion; bounded refusal or result (`load-floor` for a target below its movement's load floor) | unexpected |
| `MCP gym_propose_routine_change` (and unambiguous `propose_routine_change` alias) | `mcp.gym_propose_routine_change` | completion; bounded refusal or result (`load-floor` for a target below its movement's load floor) | unexpected |
| `MCP gym_update_exercise` (and unambiguous `update_exercise` alias) | `mcp.gym_update_exercise` | completion; bounded refusal or result | unexpected |
| `MCP gym_create_exercise` (and unambiguous `create_exercise` alias) | `mcp.gym_create_exercise` | completion; bounded refusal or result | unexpected |
| `MCP gym_share_session` (and unambiguous `share_session` alias) | `mcp.gym_share_session` | completion; bounded refusal or result | unexpected |
| `MCP gym_discard_session` (and unambiguous `discard_session` alias) | `mcp.gym_discard_session` | completion; bounded refusal or result | unexpected |
| `MCP gym_propose_routine_removal` (and unambiguous `propose_routine_removal` alias) | `mcp.gym_propose_routine_removal` | completion; bounded refusal or result | unexpected |
| `MCP gym_revoke_share` (and unambiguous `revoke_share` alias) | `mcp.gym_revoke_share` | completion; bounded refusal or result | unexpected |
| `MCP gym_log_sets` (and unambiguous `log_sets` alias) | `mcp.gym_log_sets` | completion; bounded refusal or result (`load-floor` for a load below its movement's load floor) | unexpected |
| `MCP gym_import_session` (and unambiguous `import_session` alias) | `mcp.gym_import_session` | completion; bounded refusal or result (`load-floor` for a load below its movement's load floor) | unexpected |
| `gym` registry command `gym.start` | `sync.command.gym.start` | completion; command result | unexpected |
| `gym` registry command `gym.importSession` | `sync.command.gym.importSession` | completion; command result | unexpected |
| `gym` registry command `gym.correctSession` | `sync.command.gym.correctSession` | completion; command result | unexpected |
| `gym` registry command `gym.finish` | `sync.command.gym.finish` | completion; command result | unexpected |
| `gym` registry command `gym.applyProposal` | `sync.command.gym.applyProposal` | completion; command result | unexpected |
| `gym` registry command `gym.dismissProposal` | `sync.command.gym.dismissProposal` | completion; command result | unexpected |
| `gym` registry command `gym.applyWorkoutProposal` | `sync.command.gym.applyWorkoutProposal` | completion; command result, `proposal-settled` or `proposal-superseded` | unexpected |
| `gym` registry command `gym.dismissWorkoutProposal` | `sync.command.gym.dismissWorkoutProposal` | completion; command result, `proposal-settled` or `proposal-superseded` | unexpected |
| `gym` registry command `gym.closeStale` | `sync.command.gym.closeStale` | completion; command result | unexpected |
| `journal` registry command `journal.savePage` | `sync.command.journal.savePage` | completion; command result | unexpected |
| `journal` registry command `journal.claimPage` | `sync.command.journal.claimPage` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.createSubtree` | `sync.command.roadmap.createSubtree` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.recolourKind` | `sync.command.roadmap.recolourKind` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.undoCreateRoadmap` | `sync.command.roadmap.undoCreateRoadmap` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.undoCreateSubtree` | `sync.command.roadmap.undoCreateSubtree` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.redoCreateSubtree` | `sync.command.roadmap.redoCreateSubtree` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.capture` | `sync.command.roadmap.capture` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.captureTree` | `sync.command.roadmap.captureTree` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.captureOverlay` | `sync.command.roadmap.captureOverlay` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.restore` | `sync.command.roadmap.restore` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.restoreTree` | `sync.command.roadmap.restoreTree` | completion; command result | unexpected |
| `roadmap` registry command `roadmap.restoreOverlay` | `sync.command.roadmap.restoreOverlay` | completion; command result | unexpected |
| `probe` registry command `probe.capture` | `sync.command.probe.capture` | completion; command result | unexpected |
| `probe` registry command `probe.captureTree` | `sync.command.probe.captureTree` | completion; command result | unexpected |
| `probe` registry command `probe.captureOverlay` | `sync.command.probe.captureOverlay` | completion; command result | unexpected |
| `probe` registry command `probe.restore` | `sync.command.probe.restore` | completion; command result | unexpected |
| `probe` registry command `probe.restoreTree` | `sync.command.probe.restoreTree` | completion; command result | unexpected |
| `probe` registry command `probe.restoreOverlay` | `sync.command.probe.restoreOverlay` | completion; command result | unexpected |
| `probe` registry command `probe.unbranch` | `sync.command.probe.unbranch` | completion; command result | unexpected |
| `probe` registry command `probe.branch` | `sync.command.probe.branch` | completion; command result | unexpected |
| `probe` registry command `probe.sprout` | `sync.command.probe.sprout` | completion; command result | unexpected |
| `probe` registry command `probe.adopt` | `sync.command.probe.adopt` | completion; command result | unexpected |
| `probe` registry command `probe.start` | `sync.command.probe.start` | completion; command result | unexpected |
| `probe` registry command `probe.end` | `sync.command.probe.end` | completion; command result | unexpected |
| `probe` registry command `probe.copy` | `sync.command.probe.copy` | completion; command result | unexpected |
| `probe` registry command `probe.tick` | `sync.command.probe.tick` | completion; command result | unexpected |
| `Admission::admit` / `admitBuilt` (replica and server-origin intents; gym 13 types, journal 2 types, roadmap 14 types, probe 10 types) | `sync.admit` | completion; bounded refusal or result | unexpected |
| Roadmap's binding recording a deed in `tree_ops` inside an admission (`products/roadmap/sync/PgRoadmap`, `PgDeeds`) | `roadmap.activity.record` | ERROR report `seq-taken` only, at the admission's door and request: a row already holds the roadmap's seq, so the deed is lost and the intent still lands. A deed that writes leaves no line of its own; its admission's `sync.admit` line is the write's. No report carries a tree id, a gesture id or a label | the `seq-taken` report |
| `Admission::commitAndPublish` committed change publication | `sync.publish` | completion; bounded refusal or result | unexpected |
| `GymDoor::execute` (engine writes from MCP, Coach, `POST /v1/gym/sessions/import`, Coach conversation deletion, a dropped Coach turn's message and the lazy close of a stale workout; `proposeWorkout`, which only the ability corpus calls, included) | `gym.server_call` | completion; actual call result, expected training refusal, and a door's refusal before admitting: `append` (`load-floor`, `clock-ahead`), `appendSets` and an entered `importSession` (`load-floor`), `finish` (`unknown-record`, `bad-instant`), `createRoutine` (`id-taken`, `unknown-exercise`, `load-floor`), `propose` and `proposeRemoval` (`unknown-record`, `no-change`, `id-taken`, `id-reused`, `unknown-exercise`, `load-floor`), `proposeWorkout` (`unknown-record`, `no-plan`, `id-reused`, `no-change`, `id-taken`, `load-floor`) | unexpected |
| `RoadmapDoor::run` (roadmap's engine writes: the MCP roadmap tools, tending through them, `POST /v1/trees/{id}/fork` and the fork at sign-up) | `roadmap.server_call` | completion at the calling door (`mcp`, `rest`, `background`); `unchanged` for a call answered its stored reply under its requestId; `busy` when the door's queue is full, a scope stayed locked or the call is still running, nothing written; an engine refusal is the `sync.admit` line's | unexpected |
| `ServerCall::admit` / `admitBuilt` invalid dedupe id | `sync.server_call.admit` | completion; bounded refusal or result | log only |
| `ServerCall::finish` dedupe metadata write | `sync.server_call.finish` | completion; bounded refusal or result | unexpected |
| `Admission::storedAnswer` / `callAnswer` call digest disagreement | `sync.call.digest` | completion; expected digest conflict | log only |
| `ReplicaPush::storedAnswer` replay intent digest disagreement | `sync.intent.digest` | completion; expected digest conflict | log only |
| `ScopePull::page` each requested scope including reset/re-pull | `sync.scope.pull` | completion; scope result/reset | unexpected |
| `SyncApi::onWorker` async exception boundary | route operation `sync.hello`, `sync.push`, `sync.pull` | completion; bounded refusal or result | unexpected |
| `SyncUpgradeGate` credential resolution on a worker (`proveUpgrade`) | `sync.live.upgrade` | ERROR completion, door `websocket`, only when the credential cannot be resolved; the upgrade answers 503 | unexpected, with the exception type |
| `WorkerPool::post` refused for a full queue (`sync`, `ai-installation-http`, `ai-pass-http`, `subscription-claim`) | `worker_pool.saturated` | none; the caller answers 503 | once per five minutes per pool |
| `ReplicaPush::bind` transient failure | `sync.push.bind_unavailable` | none; the push answers 503 `unavailable` | once per five minutes |
| `SyncService::push` recording a push answered 200 as the replica of the session it was served through (`sessions.sync_replica`, which `GET /v1/me` answers) | `sync.push.session_replica` | DEBUG completion `ok` under the push's request id when the session's replica changed, none when the session already held it; WARN `session-absent`, no Issue, when no session of the push's account has the digest it was served through, gone since it was resolved or another account's, so a miss on every push shows as a line on every push; ERROR `failed` when the write throws. In each, the push is still answered with what it admitted, its `sync.push` completion still `ok`. No replica id, session digest or token on the line or the report | unexpected: the push's one report, with the exception type |
| `products/gym/application/AskService.cpp ask admission + generation/thread persistence` (coach) | `ask.run` | completion; bounded stage outcome | unexpected |
| `products/gym/application/AskService.cpp stop` (coach) | `ask.stop` | completion; bounded stage outcome | unexpected |
| `products/gym/application/AskService.cpp AskTools dispatcher + recovery` (coach) | `gym.create_routine` | completion; draft prepared, catalog or slot refusal, `refused` when the asking client does not review drafts | unexpected |
| `products/gym/adapters/http/ThreadsApi.cpp confirmRoutine` | `gym.coach.routine.confirm` | completion; `ok` (saved, or already saved by an earlier or overlapping confirmation), `http_400`, `http_401`, `coach-draft-not-found` (404), `ask-generation-active` or `routine-save-in-progress` (409), `coach-draft-invalid` (422), `gym-engine-busy` or `gym-engine-unavailable` (503) | unexpected |
| `products/gym/application/AskService.cpp AskTools dispatcher + recovery` (coach) | `gym.update_exercise` | completion; bounded validation or unknown exercise refusal | unexpected |
| `products/gym/application/AskService.cpp AskTools dispatcher + recovery` (coach) | `gym.save_note` | completion; bounded stage outcome | unexpected |
| `products/gym/application/AskService.cpp AskTools dispatcher + recovery` (coach) | `gym.propose_routine_change` | completion; bounded stage outcome | unexpected |
| `products/gym/application/AskService.cpp AskTools dispatcher + recovery` (coach) | `gym.propose_routine_removal` | completion; bounded stage outcome | unexpected |
| `products/roadmap/application/ScopedToolHost.cpp dispatcher` (coach) | `roadmap.create_node` | completion; bounded stage outcome | unexpected |
| `products/roadmap/application/ScopedToolHost.cpp dispatcher` (coach) | `roadmap.delete_node` | completion; bounded stage outcome | unexpected |
| `products/roadmap/application/ScopedToolHost.cpp dispatcher` (coach) | `roadmap.add_kind` | completion; bounded stage outcome | unexpected |
| `products/roadmap/application/ScopedToolHost.cpp dispatcher` (coach) | `roadmap.remove_kind` | completion; bounded stage outcome | unexpected |
| `products/roadmap/application/ScopedToolHost.cpp dispatcher` (coach) | `roadmap.update_kind` | completion; bounded stage outcome | unexpected |
| `products/roadmap/application/ScopedToolHost.cpp dispatcher` (coach) | `roadmap.import_subgraph` | completion; bounded stage outcome; `opens-a-tree` when the graft changed nothing and its `progress[]` recorded no mark and had at least one refused as on a node that opens a tree | unexpected |
| `products/roadmap/application/ScopedToolHost.cpp dispatcher` (coach) | `roadmap.update_nodes` | completion; bounded stage outcome; `opens-a-tree` when the marks are the call, recorded none and had at least one refused as on a node that opens a tree | unexpected |
| `products/roadmap/application/ScopedToolHost.cpp dispatcher` (coach) | `roadmap.change_edges` | completion; bounded stage outcome | unexpected |
| `platform/application/RetentionSweep.h via platform/application/Heartbeat.h` (background) | `background.retention` | completion; bounded stage outcome | unexpected |
| `products/roadmap/application/ReminderSweep.cpp via platform/application/Heartbeat.h` (background) | `background.reminder` | completion; bounded stage outcome | unexpected |
| `products/journal/application/NudgeSweep.cpp via platform/application/Heartbeat.h` (background) | `background.journal-nudge` | completion; bounded stage outcome | unexpected |
| `products/journal/application/EchoSweep.cpp via platform/application/Heartbeat.h` (background) | `background.journal-echo` | completion; bounded stage outcome | unexpected |
| `products/journal/application/EchoDerivations.cpp via platform/application/Heartbeat.h` (background) | `background.journal-echo-live` | completion; bounded stage outcome | unexpected |
| `platform/adapters/ws/SyncSocket.cpp via platform/application/Heartbeat.h` (background) | `background.sync-live` | completion only for actual writes or failure | unexpected |
| `products/journal/application/EchoExplain.cpp via platform/application/Heartbeat.h` (background) | `background.journal-echo-explain` | completion; bounded stage outcome | unexpected |
| `platform/application/RetentionSweep.h` (background) | `platform.retention` | completion; bounded stage outcome | unexpected |
| `platform/application/ClosedAccountSweep.h via platform/application/Heartbeat.h` (background) | `background.closed-accounts` | completion only for an erased account or failure | unexpected |
| `platform/subscriptions/UnbindSweep.cpp via platform/application/Heartbeat.h` (background) | `background.subscription-unbinds` | completion only for a pass that failed, as one that cannot read the owed unbinds; each attempt writes its own `subscription.unbind` | unexpected |
| `platform/subscriptions/GrantSweep.cpp via platform/application/Heartbeat.h` (background) | `background.subscription-grants` | completion only for a pass that failed, as one that cannot read the owed grants; each attempt writes its own `subscription.grant.deliver` | unexpected |
| `AuthService::eraseFinalCloses` via `ClosedAccountSweep` (background) | `auth.account.erase` | DEBUG completion per erased account, door `background`, nested in `background.closed-accounts`; one INFO `auth: closed account erased` line per account with the door, the erased account's id and the shared `request_id`; a failed account is an ERROR completion and the pass goes on to the next | unexpected |
| `platform/subscriptions/FeedFollower.cpp follow` (background, on its own thread: at most 5 s apart once caught up, at once when asked to reach a seq, 30 s after a read that made no progress; off while `SUBSCRIPTIONS_INTERNAL_URL` and `SUBSCRIPTIONS_INTERNAL_TOKEN` are unset, which one INFO line says at start) | `subscription.follow` | one completion per page read, door `background`: `ok` for a page applied, its cursor moved in the same transaction; `rebuilt` (WARN) when a restored ledger, read whole from zero, replaced the copy in one transaction, after one WARN `subscription follow: the ledger was restored (…)` line naming the cause; `unavailable` (WARN) when the feed could not be read, beside one WARN `subscription follow: the feed is unavailable (…)` line naming a bounded answer (`timeout`, `unreachable`, `network`, `tls`, `bad-reply`, an HTTP status, `malformed`, `out-of-order`, `epoch-changed`, `behind` for a rebuild that met an empty page short of the ledger); `behind` (WARN) for an empty page while the ledger reports newer events; `failed` (ERROR) for a page that could not be applied and rolled back whole, read again at the next attempt. A read that finds the copy caught up writes no line. No line or report carries an account id, a seq, an epoch, a body or the bearer secret | `failed`: unexpected, with the exception type. `subscription.follow.restored` (`cause=epoch` or `cause=latest_seq_below_cursor`) when a page starts a rebuild, and `subscription.follow.stalled` (`cause=behind` or `cause=failed` with `behind=N`, how far the ledger's newest seq is past the cursor, or `cause=unavailable answer=…`) when the cursor has not moved for 60 s while the ledger reports newer events or the feed cannot be read, beside one WARN `subscription follow: the cursor has stalled (…)` line naming that cause, which the report does not carry; each at most once per 5 minutes and under a request id of its own, apart from the read's completion. `subscription.follow.unknown_word` once per word per process, under a request id of its own, when an entry that still applied carries an event type, store or offer the contract does not name yet, beside one WARN `subscription follow: the feed names a word the backend does not know (field=word)` line; a word that is not 1–64 of `a-z0-9_` reads `(not a word)` |
| `platform/subscriptions/PeriodFunding.cpp` (background, a side consumer handed each page the follower applies, a rebuild being one page holding the whole ledger; each ledger call in a transaction of its own before the page commits; off with the follower) | `subscription.fund` for a production period recorded under an account, paid and not refunded, or reversed with no grant; `subscription.refund` for a refund or its reversal, each with the `ai.budget.fund` or `ai.budget.refund` line it makes nested under it. Only a period's last event in the page calls the ledger | one completion per ledger call, door `background`, under a request id of its own, apart from the page's: `ok` (INFO), a period funded, or a refund or reversal the grant is brought to, its close changed or not, as every period's last refund or reversal in a rebuild under a restored ledger's new epoch; `replay` (WARN), a period already funded for that account, as every period a rebuild meets last as its recording, or a refund or reversal no later than the statement the grant holds in the same epoch, as a page read again; `unchanged` (INFO), a refund or reversal of a period no grant funds, a reversal then funding it; `conflict` (WARN), a period already funded for another account, one that leaves nothing beside the grants the account holds or still overlaps one, or a reopened grant that would, which leaves paid money unfunded and lets the page commit. Any other ledger answer completes under its code at ERROR and the page rolls back. A sandbox period, a period priced at nothing, a refunded one, one with no account, an event the contract does not name and a period's earlier events in the page call nothing and write no line; a period of an account the backend no longer holds, its `users` row gone, as after an erasure the service had not yet taken or in a rebuild, calls nothing and writes `no_account` (WARN), under a request id of its own. No line or report carries an account id, a period id, a price or a body | `conflict`: a Sentry event at level warning under the call's operation, outcome `conflict`, tag `event` (the feed's event type), under the call's request id, never a failure's Issue. Unexpected: an Issue under `subscription.fund` or `subscription.refund` (or the nested `ai.budget.*` line that failed), and the page's own under `subscription.follow` as it rolls back |
| `platform/subscriptions/PgLifecycleEvents.cpp consume` (background, in the follower's page transaction, per lifecycle entry) | `subscription.record` | DEBUG completion per lifecycle entry, door `background`, nested in the page's `subscription.follow`: `ok` when recorded in the page, its forward waiting on the page's commit; `unchanged` when its key was recorded before (a page read again, a rebuild). Other entries write no line. No line carries an account id, a subscription id or a key | `failed`: unexpected, with the exception type, under the page read's request id; the page rolls back and is read again |
| `platform/subscriptions/UnbindSweep.cpp attempt` (background, on its own thread: a pass as soon as an erasure commits, 10 s after start, then every minute, each attempting at most 20 owed unbinds, the longest owed first; off while `SUBSCRIPTIONS_INTERNAL_URL` and `SUBSCRIPTIONS_INTERNAL_TOKEN` are unset, when one INFO line at start says the unbinds wait and each erasure that commits meanwhile writes one WARN `subscriptions: an erased account's unbind is owed to the subscription service and waits, since the unbind sweep is off …` line) | `subscription.unbind` for the unbind a deleted account owes the subscription service, recorded in `owed_subscription_unbinds` by the trigger on every delete of a `users` row, an erasure's or a fold's, in the deleting transaction (subscriptions.md §6.4) | one completion per attempt, door `background`, under a request id of its own: `ok` (INFO), the service answered 204 and the owed row is deleted; `owed` (WARN) for any other answer or none, a 404 included, with the service's bounded answer as its `code` (`timeout`, `unreachable`, `network`, `tls`, `bad-reply` or an HTTP status), its attempt counted and the next due after a wait that doubles from one minute to at most an hour, at the first pass past it, beside one WARN `subscription unbind: an erased account's unbind is still owed to the service (answer=… attempt=N)` line; `failed` (ERROR) when the owed row could not be kept or deleted, which ends the pass. No line or report carries an account id, a body or the bearer secret | `owed`: an Issue at level error under `subscription.unbind`, outcome `owed`, tagged with `code` (the answer), `attempt` and the attempt's `request_id`, once the unbind has been owed five minutes and then at most once an hour for each owed account, so a restart shorter than five minutes raises none. `failed`: unexpected, with the exception type; a pass that cannot read the owed unbinds fails `background.subscription-unbinds` |
| `platform/subscriptions/GrantRecorder.cpp consume` (background, in the follower's page transaction, per event of a production period, after the copy and the lifecycle events; a rebuild being one page holding the whole ledger) | `subscription.grant.owe` for the grant each paid period owes the AI service, one row of `period_grants` (docs/foundation/ai-service.md I-7, subscriptions.md §6.3) | one completion per statement it records, door `background`, under a request id of its own, written once the page commits, so a page that rolls back writes none: `ok` (INFO), a grant recorded, or one that comes to want something else, owed unless what is known of the service is what it now wants; `unchanged` (INFO), a statement that leaves what the grant wants as it was, or one no later than the row's in the same epoch; `no_account` (WARN), a period of an account the backend no longer holds, which records nothing; `conflict` (WARN), a recording under another account than its grant's, which records nothing; `failed` (ERROR, at once, no report of its own) with `code` `read` or `write`, which fails the page. A sandbox period, an event the contract does not name, and a period with no row whose entry would fund nothing write no line. No line or report carries an account id, a period id, a price or a body | `conflict`: a Sentry event at level warning under `subscription.grant.owe`, outcome `conflict`, tag `event`, once the page commits. A failure is the page's Issue under `subscription.follow` as it rolls back |
| `platform/subscriptions/GrantSweep.cpp attempt` (background, on its own thread: a pass soon after a page that left a grant owed commits, 10 s after start, then every minute, each taking at most 20 grants under the sweep's lock: those owed and due, then, with room left, those of a running period settled 24 h ago or more, whatever the service answered, every Close before any Fund, then by period start and the statement that recorded the grant; a pass ends between attempts once the server is told to stop, and the door ends the call in flight. With `AI_INTERNAL_URL` and `AI_FUNDING_SECRET` unset one INFO `subscriptions: the AI service's grants door is off (…)` line says so at start, and set one INFO `subscriptions: each paid period's grant is brought to the AI service until it takes it, every 60 s` line) | `subscription.grant.deliver` for an attempt at the AI service's grants door: the grant claimed (nothing known of the service until its answer is written), then Fund, Reopen where it answers `replay`, or Close at the earliest of the period's end, its refund and its account's erasure; and `unattempted` for a pass that can attempt nothing | one completion per attempt, door `background`, under a request id of its own, labelled `step` (`fund`, `reopen`, `close`) with the door's answer as its `code` (`ok`, `replay`, `conflict`, `not_found`, `400`, `401`, a 5xx, `timeout`, `unreachable`, `network`, `tls`, `malformed`, `stopping`, `reference`): `funded`, `closed` (INFO) and `unchanged` (INFO, a close of a reference the service funded nothing under, asked again each day while the period runs), the answer written whatever the row became; `conflict` (WARN), the service funded nothing or would not reopen, asked again each day and when the service takes a Close of one of the account's grants, which also owes the account's grants of running periods answered `funded` again at once; `moved` (WARN), the answer written while a page made the row want something else, which stays owed and is due at once; `held` (WARN, `code` `held`), the grant's row held by a page past a 500 ms wait, or a deadlock with one, left to the next pass; `owed` (WARN) for an answer that says nothing of the service, its attempt counted and the next due after a wait that doubles from one minute to at most an hour, beside one WARN `subscription grant: a paid period's grant is still owed to the AI service (step=… answer=… attempt=N)` line, the pass ending where the door gave no answer; `failed` (ERROR) with `code` `claim` or `write`, which ends the pass; `unattempted` (WARN, `code` `door_off` or `locked`, label `owed`, the count) when the door is off or another session holds the lock and grants have been owed five minutes, then hourly, beside one WARN `subscription grant: no grant can be brought to the AI service (cause=… owed=N)` line. An erased account's grant is removed once the service has taken its Close. No line or report carries an account id, a period id, the funding secret or a body; the period id travels only in the request's path | `conflict`: a Sentry event at level warning under `subscription.grant.deliver`, outcome `conflict`, tag `step`, the first time a grant meets it. `owed`: an Issue at level error under `subscription.grant.deliver`, outcome `owed`, tagged `step`, `answer` and `attempt`, once the grant has been owed five minutes and then at most once an hour. `unattempted`: an Issue tagged `cause` and `owed`, on the same pace. `failed`: unexpected, with the exception type; a pass that cannot read the owed grants fails `background.subscription-grants` |
| `platform/application/MailSweep.h + ReminderSweep.cpp` (background) | `roadmap.reminder.sweep` | completion; bounded stage outcome | unexpected |
| `platform/application/MailSweep.h + ReminderSweep.cpp` (background) | `roadmap.reminder.sweep.slot` | completion; bounded stage outcome | unexpected |
| `products/roadmap/application/TendingService.cpp execute` (background) | `roadmap.tend.run` | completion; bounded stage outcome | unexpected |
| `platform/infra/main.cpp startup orphaned tending runs` (background) | `roadmap.tend.reap` | completion only for reaped runs or failure | unexpected |
| `products/roadmap/adapters/llm/AnthropicAgent.cpp` (background) | `roadmap.tend.model` | completion; bounded stage outcome | unexpected |
| `platform/application/MailSweep.h + NudgeSweep.cpp` (background) | `journal.nudge.sweep` | completion; bounded stage outcome | unexpected |
| `platform/application/MailSweep.h + NudgeSweep.cpp` (background) | `journal.nudge.sweep.slot` | completion; bounded stage outcome | unexpected |
| `products/journal/application/EchoSweep.cpp run` (background) | `journal.echo.sweep` | completion per pass; bounded stage outcome, with `code` naming the word that ended the pass early (the AI service's refusal for itself, no answer, or a refused pass) when one did. The pass is one request: its pages' completions share its `request_id` | unexpected; one Issue a pass at most, the first its pages report |
| `products/journal/application/EchoSweep.cpp settlePage` (background) | `journal.echo.derive` | completion per page, as `EchoSweep::fateOf` maps the AI service's answer ([ECHOES.md](products/journal/ECHOES.md)), with `code` the word the step failed with: `ok`; `refused` for a declined call; `budget_limited` (WARN) for a page deferred, no attempt counted; `failed` (ERROR) for an unsettled step, an attempt counted. A page deferred by the account's own refusal ends that account's part of the pass, and one deferred by the service's own refusal, no answer, a refused pass or an answer no background call should get ends the pass | unexpected, once per request — the repair pass's first such page, and each live derivation's: an unsettled step as `journal.echo.derive`; a pass the service would not take (`pass_*`) as `journal.echo.pass_refused`; an answer no background call should get (a person's free pool, `funding_required`, an unknown code) as `journal.echo.unexpected_answer`, both completing `budget_limited` at ERROR. Expected deferrals file none |
| `products/journal/application/EchoSweep.cpp derivePage` (background) | `journal.echo.derive_page` | completion; bounded stage outcome | unexpected |
| Echoes' model call (`platform/ai_service/AiServiceClient.cpp ask`, inside `journal.echo.derive`) | `ai_text_call` structured line | one line per call: `operation` (`echo.segment`, `echo.curate`), `label` (`echoes`), `code` (the `ended` stop, the `failed` or refusal code, or the client's `unreachable` or `unreadable`), `asks` (a broken stream and an expired pass are each asked once more) and `duration_ms`, with the derivation's `request_id`; INFO for `completed`, WARN for every other code. Never a prompt, a passage, an answer, a pass or a callId | `ai_service.unreachable` (`unanswered_minutes=N`), once in a five-minute window, when calls have gone unanswered for 15 minutes with none answered between, beside an ERROR `ai_service_unreachable unanswered_minutes=N` line; one unanswered call, or a deploy restarting the service, files none. Otherwise none of its own: `journal.echo.derive` tells Sentry what the answer does to the page |
| `AuthService::revalidate` (REST/MCP/WS reads and writes) | `auth.session.refresh` | DEBUG completion only for actual session UPDATE; ERROR on failure | unexpected |
| Sign-in (link, code, Google, Apple, account link) meeting a close past its grace | `auth.account.erase` | DEBUG completion, door `server-origin`, nested in the sign-in route's INFO completion, before the new account is made; one INFO `auth: closed account erased` line with the door, the erased account's id and the route's `request_id` | unexpected |
| `ForkSignup::plant` | `roadmap.signup.fork` | completion; `ok`, `source-missing-or-id-taken`, `failed` | unexpected |
| `AmplitudeClient::forward` | `amplitude.forward` | completion after all retries; `ok`, `http_NNN`, `rate_limited`, `failed` | unexpected transport/5xx |
| `PgLifecycleEvents` marking `events.forwarded_at` after confirmed initial Amplitude delivery (bounded 250 ms `StatementLimits` deadline so slow Postgres never blocks Amplitude's event loop) | `events.mark_forwarded` | ERROR completion `failed` only when the update throws or times out, door `background`, under a request id of its own; a successful mark writes no line, and a failed mark leaves `forwarded_at` null for `events.resend` to recover with the same `insert_id`. No event props, user id, email, key or API key | unexpected storage failure |
| `platform/application/ServerEventResender.cpp pass` (background, on its own thread: 30 s after boot, then every 60 s, up to 50 due unforwarded server events at least 30 s old per pass; transient failures back off per row 2 min–60 min and trip the pass breaker after 3 consecutive transient failures; non-429 4xx rejections back off per row 1 h–24 h without tripping the breaker so newer rows keep delivering; off while `AMPLITUDE_API_KEY` is unset, which one INFO line says at start) | `events.resend` | one completion per pass that finds due unforwarded work or fails, door `background`, carrying bounded numeric `sent`, `failed` and `rejected` counts and `duration_ms`: `ok` (INFO) when every event in the batch was confirmed and marked forwarded; `partial`, `unavailable` or `rejected` (WARN) when one or more deliveries failed transiently or were rejected with 4xx; `stopped` (INFO) when shutdown cut a pass after sending at least one event; `failed` (ERROR) when reading, marking or backing off the store threw. A pass that finds no due unforwarded rows writes no line. No event props, user id, email, key or API key | `failed`: unexpected storage failure under `events.resend`, with the exception type. `events.resend.failed` (`failed=N`) once per five minutes (`FailureWindow`) when transient resend failures persist for at least five minutes, cleared once a pass completes with zero transient failures. `events.resend.rejected` (`rejected=N`) at most once per hour (`FailureWindow`) when a pass encounters non-429 4xx rejections |
| `TreeApi::readRecords` (`GET /v1/trees/{id}/progress` and `/activity`, read from the engine's records, `EngineReadModels`) | `roadmap.tree.read` | ERROR completion `failed` only, door `rest`; a read that does not fail leaves no line, and a failed one still answers the 404 an absent tree gets | unexpected, with the exception type |
| `SharePageApi::page` (`GET /t/{id}`) reading the roadmap's records | `roadmap.share.read` | ERROR completion `failed` only, door `share`; a read that does not fail leaves no line, and a failed one serves the shell unchanged, `200`, as for a tree the caller may not read. No line or report carries a tree id | unexpected, with the exception type |
| MCP `get_tree` reading the trees above a tree on its first page, for its writer | `roadmap.tree.guides` | ERROR completion `failed` only, door `mcp`; a read that does not fail leaves no line, and a failed one does not fail the call: the reply carries the tree's own guide and `tree.guidesAboveUnavailable: true` | unexpected, once, with the exception type |
| MCP `get_diagnostics` following the trees a tree opens, for its writer | `roadmap.diagnostics.follow` | ERROR completion `failed` only, door `mcp`; a follow that does not fail leaves no line, and a failed one does not fail the call: the reply carries the graph's diagnostics and `pointerDiagnosticsUnavailable: true`. No line or report carries a pointer, a title or a tree id | unexpected, once, with the exception type |
| An MCP edit that changes the tree a node opens (`create_node`, `update_nodes`, `import_subgraph`) following the pointers it set for its receipt, after the edit is saved, under a 750 ms statement budget of its own | `roadmap.receipt.follow` | door `mcp`; a follow that answers in time leaves no line. WARN completion `timeout` when the read runs past the budget: an expected refusal under load. ERROR completion `failed` when it fails. Either way the edit keeps its own completion line and its receipt carries the graph's diagnostics and `pointerDiagnosticsUnavailable: true`. No line or report carries a pointer, a title or a tree id | unexpected failure only, once, with the exception type; a `timeout` files none |
| The gallery (`GET /gallery`, `GET /v1/gallery`) following each owner's engine records to show the owner's derived completion (`EngineReadModels::wall`, under the bounds `OwnerFollows` keeps), under a 750 ms budget for each owner and 1,500 ms for all its owners | `roadmap.progress.follow`; `roadmap_progress_follow_recovered` and `roadmap_gallery_follows` structured lines | door `gallery`; a follow that answers leaves no line. A follow that runs its whole budget or fails puts its owner in a five-minute cool-off, in the process's memory, during which the gallery shows that owner's steps that hold a pointer unread without trying: entering it writes one WARN completion `timeout` or one ERROR completion `failed`, whose duration counts the wait for a pooled connection; a follow that fails while a racing request already began the cool-off writes nothing. The first follow of theirs that answers after it ends it with one INFO `roadmap_progress_follow_recovered` line: the door and `degraded_replies`, the replies that showed the owner unread. A gallery view that showed anyone unread writes one INFO `roadmap_gallery_follows` line of counts: `followed`, `timed_out`, `failed`, `cooling_off`, and `past_cap` for owners the 1,500 ms cap cut short or never reached, who are shown unread for that view alone, with no other line and no cool-off. The door answers `200` either way. No line or report carries a pointer, a title, a tree id or a user id | unexpected failure only, one per owner per cool-off, with the exception type; a `timeout` files none |
| `DoorForks::fork` (`POST /v1/trees/{id}/fork`, the signup fork), copying a root and its standing branch through `RoadmapDoor`, the root's meta last | `roadmap_tree_fork` structured line | one INFO line per fork that stored its copies: `trees`, how many it copied, the root's among them, `duration_ms` from the call to the commit of the root's meta, and the `request_id` it shares with the door's completion. Nothing is written per tree. No line carries a title, a step or a tree id | none: the door's completion carries a failure |
| `GET /v1/journal/export`, `GET /v1/gym/history`, session/share/download reads | `auth.session.refresh` or `gym.server_call` | authentication refresh; actual lazy settlement where applicable; no export body | unexpected write failure |
| `PgAiUsageRepository::record` (noexcept ledger persistence, including transcription callback) | `ai.usage.record` | completion; `ok` or `failed`; no spend fields | unexpected compiled storage exception |
| `AiBudgetService` reservation lifecycle | `ai.budget.reserve`, `ai.budget.dispatch`, `ai.budget.uncertain`, `ai.budget.settle`, `ai.budget.release`, `ai.budget.reconcile_overrun` | one completion per transition; bounded outcome and duration; no subject, USD amount or content | unexpected storage failure; unfunded overrun under `ai.budget.settle` |
| Lapsed holds (`AiBudgetService`: each admission and allowance read releases its own principal's at door `ai`; `AiBudgetHoldSweep` releases everyone's each minute at door `background`, at most ten batches a pass and none after the process starts stopping) | `ai.budget.release_lapsed`, nested in the sweep's `background.ai-budget-holds`; `ai_hold_released` and `ai_hold_lapses` structured lines | one completion per batch of up to 20 that released something, and the sweep's pass one INFO completion when it did; none when nothing lapsed. Per released hold one WARN `ai_hold_released operation=ai.budget.release_lapsed door=… outcome=… age=… request_id=…` line: `outcome` is the state the hold left — `reserved` (never sent), `dispatched` (no answer was ever booked: a restart mid-call or a failed accounting write), `uncertain` (the vendor exchange was ambiguous) — and `age` is the time since admission, `under_1h`, `under_1d` or `over_1d`. Per release that let anything go one WARN `ai_hold_lapses operation=ai.budget.release_lapsed door=… released=N dispatched=… dispatched_nanos=… reserved=… reserved_nanos=… uncertain=… uncertain_nanos=… request_id=…` line: the holds and the reserved amount let go, by the state each left, the bound on what Windmill absorbed. The release's lines share one request id of its own. No subject or content | one level-warning event per release that let anything go, `ai.budget.release_lapsed: released`, fingerprinted by operation and outcome, tagged with the release's request id and its `dispatched`, `reserved` and `uncertain` counts, under the warnings' own cap; unexpected storage failure is an Issue under `ai.budget.release_lapsed` |
| `AiBudgetService` funding, refunds and device binding | `ai.budget.fund`, `ai.budget.refund`, `ai.budget.bind_device` | funded/idempotent/conflict outcomes, `not_found` for a refund of a grant that does not exist; no payment/account/device identifiers | unexpected storage failure |
| `AiBudgetService::view` | `ai.budget.view` | completion when trusted owner access creates a grant or the read released a lapsed hold; successful pure reads omit write logs | unexpected read or grant failure |
| Durable alert worker | `ai.budget.alert.claim`, `ai.budget.alert.delivered`, `ai.budget.alert.retry`, `ai.budget.alert_send` | claim/delivery/retry outcome; no recipient, identifiers or amounts in telemetry | unexpected outbox or delivery failure |
| `AiCallBudget` | `ai.call.admit`, `ai.call.account`; `ai_output_admission` diagnostic | admission refusal or settlement/uncertainty, `cancelled` at WARN for a round this server stopped on purpose, booked at once at what it used, or `released` at WARN for a round whose hold lapsed while it was out, which books nothing; diagnostic carries only input nanos, output-token nanos, minimum/maximum/selected tokens and static code; no prompt, image, account or provider body | unexpected boundary failure, shared request deduplication |
| `POST /v1/ai/passes` | `ai.pass.sign` | one completion, including the durable address admission; bounded `client`, configured `use`, positive `version`, principal kind and plan; no pass or identifier | `ai-pass` for unexpected authentication, entitlement, counter or signer failures; ordinary refusals, including a full pass queue, are log-only |
| `POST /v1/ai/installations` | `ai.installation.issue` | bounded issue or rate-limit outcome | unexpected storage/credential failures |
| `GET /v1/ai/installations/current` | `ai.installation.read` | HTTP status via access log, WARN for its `anonymous_ai_unavailable` 503; no credential, balance or identifier | unexpected read failures |
| `POST /v1/ai/installations/bind` | `ai.installation.bind`, `ai.budget.bind_device` | `ok` (a replay included) or bounded binding refusal | unexpected binding/accounting failures |
| Anonymous generation network admission | `ai.installation.admit` | bounded success, replay, disabled, rate limit or bound refusal | unexpected counter failures |
| Expired network-key sweep | `ai.installation.prune` | committed deletion only | unexpected retention failures |
| `POST /v1/gym/coach/onboarding` | `gym.coach.onboarding.start` | acceptance, replay or bounded refusal | unexpected request/storage failures |
| Anonymous Coach worker | `gym.coach.onboarding.generate` | `completed`, `message_clipped` (a completed reply over 4,000 bytes, kept clipped) or bounded failure outcome | unexpected generation/storage failures |
| Anonymous Coach model boundary | `gym.coach.onboarding.model` | expected refusal and provider rate limits are log-only outcomes | transport, truncation or invalid result failures |
| Anonymous Coach fallback persistence | `gym.coach.onboarding.persist` | bounded terminal persistence failure | unexpected fallback write failures |
| `GET /v1/gym/coach/onboarding/{requestId}` | `gym.coach.onboarding.read` | HTTP status; no routine or credential data | unexpected result read failures |
| Phone Coach turn (`products/gym/coach/TurnService.cpp run`) | `coach_turn` structured line | one line per turn: turn id, seat kind (`anon`/`bound`), terminal state, truncation, code (`coach-busy` when no vendor slot came free within CALL_RESULT_TIMEOUT), model calls, batches, ability calls by name, the gate's refusals by code, the phone's refusals (`phone_refusals`: calls it answered `ok: false`) by code, each code a lowercase slug or `other`, question and answer byte counts, duration; never the question, history, context, results, pictures, token or credential | `coach_turn.open` (allowance read unavailable at admission), `coach_turn.loop` (a model loop that failed outside an expected refusal, or threw, or the allowance read after the turn); a round the allowance refused is this line with its code and no Issue |
| Phone Coach batch (`products/gym/coach/PhoneToolHost.cpp callTools`) | `coach_batch` structured line | one line per batch sent: turn id, batch number, seat kind, calls sent, server-run calls, calls the gate refused, calls the phone answered `ok: false` (`phone_refused`), outcome (`answered`; `refused` when the phone refused every call it was sent; `timeout`, `stopped`), duration; a batch refused by a Stop that landed first is never sent and writes no line | none: a silent phone ends the turn `interrupted`, an expected outcome |
| Phone Coach sweep (`products/gym/coach/TurnService.cpp sweep via platform/application/Heartbeat.h`, every 30 s) | `background.gym-coach-turns` | completion only for a pass that wrote or failed, door `background` | unexpected |
| A dropped turn's Coach message (`products/gym/coach/TurnService.cpp endMessage`) | `gym.coach_turn.interrupt` | door `background`, nested in `background.gym-coach-turns`: DEBUG completion `ok` for a message written; no line for a message that already ended or an `anon` seat; WARN `gym-engine-busy` (the next sweep tries again) or `gym-engine-unavailable`; `failed` is tried again at the next sweep, three sweeps in all, then one WARN `coach_turn_interrupt_abandoned` line with the turn id and the attempts, and the turn goes with its message still `running`. One INFO `coach_turn_interrupted` line per message written, with the turn id and the shared `request_id`. The write sets `state` alone; no line carries text | unexpected, with the exception type, once per failed attempt |
| Phone Coach vendor round (`platform/adapters/llm/AiCallBudget.cpp finish`) | `ai.call.account` | `settled` (actual usage), `unconsumed` (a vendor error before `message_start`: zero usage, the slot opens), `uncertain` (an ambiguous send: the hold stays until it lapses), `cancelled` (the turn was stopped: the input reported and the output streamed so far, booked at once and never above the hold, the slot opens), `released` (the hold lapsed first: nothing is booked) | an accounting transition the ledger refused |
| Phone Coach model round | `ai.call.admit`, `ai.call.account` under operation `turn` | the shared admission and settlement rows; a refused round ends the turn with the refusal's code as an `error` frame | unexpected boundary failures, as for every round |
| Journal Talk vendor round (`products/journal/adapters/llm/OpenAiTranscriber.cpp`) | `journal.transcribe` at door `vendor` under the route's request id, with the `ai.call.account`, `ai.budget.settle` and `ai.usage.record` lines it settles nested under that id; `ai.call.admit` on the route's thread; the `vendor=openai op=transcribe` line; an `ai_usage` row and its `ai_spend` mirror (carrying `audio_seconds`) under operation `transcribe`, priced at the audio duration billed | `journal.transcribe` finishes with the vendor outcome (`ok`, `rate_limited`, `transport`, `schema_invalid`). Admission refusal under the allowance's code (WARN, no audio sent, no `ai_usage` row), including `funding_required` for an account with no Windmill One grant in force. Settlement: `settled` at the audio duration billed (rounded up to whole seconds), or at the take's ceiling for a transcript without duration usage, beside an ERROR `OpenAI transcribe: reply carried no duration usage; the take settles at its ceiling` line; `unconsumed` for a vendor error status or a request that never connected (zero, the slot opens); `uncertain` for a 50 s timeout, a dropped exchange or an unreadable reply (the hold stays until it lapses, beside an ERROR `OpenAI transcribe: unreadable reply` line for the last). Never audio, transcript or account | unexpected boundary failures, as for every round |
| Anonymous Coach result expiry | `background.gym-coach-onboarding-retention` | committed expiry writes only | unexpected retention failures |
| `GET /v1/ai/allowance` | `ai.allowance.read` | HTTP status via access log, WARN for its `ai_allowance_disabled` 503; no balance in telemetry | static failure detail on unavailable accounting |
| `GET /v1/subscription` (`platform/subscriptions/SubscriptionApi.cpp`, read from the entitlement copy) | `subscription.read` | HTTP status via access log, and an ERROR completion `failed` when the copy cannot be read, answered 503 `subscription_unavailable`; no entitlement, store, account or address in telemetry | `failed`: unexpected, with the exception type |
| `POST /v1/subscription/app-store/claims` (`platform/subscriptions/SubscriptionApi.cpp claimAppStore`: a compact JWS of at most 32 KiB forwarded to the service's internal claim door under the session's account by `SubscriptionServiceClient::claim`, an account's claims one at a time on the four `subscription-claim` worker threads, then a wait of at most 5 s for the follower to bring the copy to the claim's seq; an address is held to 20 claims a minute) | `subscription.claim` | one completion per claim, product `platform`, door `rest`: `ok` (INFO), answered 200 from the copy once it holds the claim; `copy_behind` (WARN), answered 202, the service recorded the claim and the wait ran out; the service's refusal code at WARN: `invalid_transaction`, `bound_to_another_account`, `account_erased` (answered 401), `too_large` (its 413, answered 400), and for its 503s `unavailable`, `store_unavailable`, `store_api_unavailable` and `timeout`, the request it gave up on itself; the door's own refusals at WARN, before the service is asked: `http_401` for a caller not signed in, `malformed` for a body that holds no compact JWS of at most 32 KiB, `unconfigured` while the follower is off, `busy` when the account already has four claims taken or the claim's threads take no more, `expired` for a claim still waiting to be taken 25 s on, `stopping` for one waiting when the process is told to stop; `rate_limited` (WARN, 429) from the per-address limit; `unanswered_<answer>` (WARN) when the service gave no answer the contract describes (`timeout`, `unreachable`, `network`, `tls`, `bad-reply`, an HTTP status, `malformed`); `failed` (ERROR) when the copy cannot be read after the claim. Every 503 answers `subscriptions_unavailable`, which the access log reads as a refusal on this route. No line or report carries the signed transaction, a transaction id, an account id or a seq | `failed`: unexpected, with the exception type. `subscription.claim.unanswered` (`answer=<answer>`, `413` for the service's) once per answer per five minutes, under the request id of the claim that met it first. `subscription.claim.seq_unreached` (`cause=past_the_ledger`) once per five minutes when the service answered a seq past the newest event of the ledger a read begun after the claim found the copy caught up with. A full queue also files `worker_pool.saturated` (`pool=subscription-claim`) once per five minutes, as an Issue |
| The paid line at start (`platform/infra/main.cpp`, `SUBSCRIPTIONS_PURCHASABLE_STORES`) | `subscription.paid_line` | one ERROR `subscriptions: SUBSCRIPTIONS_PURCHASABLE_STORES names a store the paid line cannot open; it stays closed` line when the variable names a store outside `app_store` and `play_store`, `paddle` included; the server starts and keeps that store closed. Neither the line nor the report carries the value | one report per start, detail `unknown_store` |
| Coach JSON/SSE allowance refusal | `ask.run` | bounded `subject_exhausted`, `free_day_exhausted`, `free_month_exhausted`, `concurrency_exhausted` or `debt_outstanding` | expected refusals create no Issue |

The pass feature declares its metadata schema and route policy. The shared write observer enforces
bounded labels and reserved fields; the final response boundary applies the route’s `no-store`
policy, including responses sent before a write observation starts.

MCP accepts unprefixed tool aliases; completions use canonical operations
(for example `mcp.roadmap_create_tree`). Process construction/teardown exceptions use `server.lifecycle` or
`process.shutdown` with the same privacy rules.

USD allowance mode adds backend admission, funding, permanent installation binding and owner-email alert
steps. Existing user-visible Coach/tending events continue through `/v1/events`; Coach displays
read the exact USD allowance contract. Dedicated Usage screens remain separate work. Every budget queues 50/80/95% settled-plus-held threshold crossings
atomically to the durable outbox. Alert email contains scope, funding source and numeric totals,
but no account/device identifiers or user content; the configured owner email is never telemetry.
The `ai_usage` Amplitude mirror remains separate from durable admission.
[AI_ALLOWANCES.md](AI_ALLOWANCES.md) lists provider coverage and rollout requirements.

Per-request token estimates can differ from actual usage. Settlement records full actual cost and
absorbs a positive variance without an Issue when every original funding budget can cover it,
including other unresolved holds and bound-device account attribution, with no existing debt.
An unfunded variance retains overrun debt and produces a static `ai.budget.settle` Issue;
settlement replay does not
repeat the report. Neither path logs request content, token-estimator inputs or raw provider data.

## Signed-in Gym routine setup

Coach's `ask.run` observation covers setup admission, model turns and terminal persistence. `gym.ask_setup_details` logs the typed question write with `ok` or `refused`; unexpected storage failures report under that static operation. Its text, choices and IDs never enter logs. Coach's `gym.create_routine` completion covers draft preparation, recovery, replay and the expected catalog, immutable-slot and cap refusals; a draft writes nothing through GymDoor. A generation whose client does not review drafts (`routineReview`) is never offered the tool, and a call to it completes `refused`. Confirmation logs the route's `gym.coach.routine.confirm` line; the save runs on the upload pool under the route's request id, so GymDoor's `gym.server_call` and the engine's `sync.admit` lines carry the same request id, and no `gym.create_routine` line is written. Every confirmation refusal code is on the refusal allowlist and logs without an Issue; an unexpected failure reports once under the request. Stop and later allowance failures retain the existing static operations, pending drafts and factual creation receipts.

Routine setup refuses writes outside its focused tool catalog before any action is persisted. Those attempts retain the tool's static `gym.<tool>` completion with `refused` and create no Issue.

Native setup emits `gym_setup_step` through `/v1/events`, with `screen:coach` and the bounded action labels `shown`, `screenshot`, `describe`, `build_manually`, `clarify`, `drafts_rejected`, `open_routine`, `routines_saved`, `keep_routines`, `photo_selected`, `photo_removed`, `review_routines`, `review_closed`, `save_routines`, `sign_in`, `connect`, or with `screen:receipt` and `action:keep` (the phone's first signed-out receipt). A failed save includes `outcome:failed`. Client validation excludes questions, option values, routine names and allowance amounts. The product-neutral intake stores and forwards the accepted event using its existing batch observation.

Native workout adjustments emit `gym_workout_adjusted` with `screen:workout`, `field:weight|reps` and `outcome:ok|failed`. Movement edits emit `gym_exercise_updated` with `screen:movement`, `action:rename|equipment` and `outcome:ok|refused|failed`. Web, iOS and Android routine confirmation emits `gym_coach_routine_confirm` with `outcome:started|saved|refused|failed`: `refused` when the server answers 4xx, `failed` for a 5xx or no answer. These events contain no exercise IDs, names, entered loads, reps, drafts or user text. Client schemas constrain the labels; the product-neutral intake preserves them and supplies platform attribution.
