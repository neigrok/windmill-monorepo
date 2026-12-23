# Backend observability

`SENTRY_DSN` enables Sentry Issues for uncaught request exceptions and handled failures reported
through `FailureReporter`, and level-warning events for the expected events filed through
`reportWriteWarning`: never the one failure a request reports, and under a per-minute cap apart from
the failures' cap, so no burst of them drops a failure. The conflicts of a paid period's grant are their
callers.
`SENTRY_ENVIRONMENT` identifies the deployment and `SENTRY_RELEASE` identifies its build. Unexpected
request exceptions carry their compiled exception type and matched route, excluding their raw
messages. Audited application `LOG_*` messages are forwarded separately as structured Sentry Logs; a
log at error level does not by itself create an Issue. The server installs a
privacy-safe exception handler before forwarding, which preserves its JSON 500 response. Framework, vendor and unknown-source log bodies become a
fixed diagnostic; only a bounded filename and line number remain.

Each write boundary emits one `write {…}` completion record with static `operation`, bounded
`product` and `door`, `outcome`, numeric `duration_ms` rounded to 0.01 ms, and an internally generated
`request_id`. Exactly one successful outer door completion is INFO per request; nested successful
writes use DEBUG. Refusals use WARN and failures ERROR at every boundary; a write
that lands nothing completes `unchanged`, at the level `ok` would take, and creates no Issue.
`WINDMILL_LOG_LEVEL` controls emitted levels and `SENTRY_LOG_LEVEL` independently controls forwarding;
both default to INFO. Use DEBUG for inner outcomes and timings. Background runs emit a completion only
after a committed write or failure. Session refresh emits only for a matched UPDATE or failure; its
successful housekeeping completion always uses DEBUG, including authenticated read requests.
HTTP response codes are read without modifying wire objects.
Refusals without a machine code use `http_NNN` or `refused`. Expected refusals (unavailable
configuration, rate limits and every 4xx) never create Issues.
The 503 `anonymous_ai_unavailable` the issue door (`POST /v1/ai/installations`) and the pass door
(`POST /v1/ai/passes`) answer while anonymous AI is off keeps its bounded code on their own routes. Storage failures
and unknown 503 responses remain Issues.
The access log writes one `http …` line per request a handler takes, at the same split: ERROR once the request's write
observation failed or reported a failure, whatever it answered; otherwise INFO for traffic, WARN for every
4xx and for a 5xx its route reads as an expected refusal (`writeHttpOutcome` under the route's static
operation and its policy, a read route's included), ERROR for every other 5xx. Its `caller=` is the account the request
was served as, `anon` for one that sends no credential, or `refused` or `lapsed` for credentials that fail (`SentCaller`,
`platform/adapters/http/Caller.h`), so a refused credential is a WARN line and never an Issue.
A full worker-pool queue answers 503 `unavailable` (the App Store claim door, `subscriptions_unavailable`) and files one
`worker_pool.saturated` Issue per five minutes per pool (`FailureWindow`), the pool named in its detail; a stopping pool files none.
Unexpected exceptions and unclassified 5xx create Issues grouped by static operation and compiled
exception type; the Issue's `tags.request_id` matches its completion. Nested boundaries share the
request state and report its first unexpected failure once.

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
`Heartbeat` covers scheduled work. The server stops its heartbeats, workers and vendor producers before draining logs and
envelopes. `ObservabilityLifetime` preserves producer dependencies, stops producers in reverse order,
then closes and joins the writer, on an exception's exit too. Sentry shutdown cancels its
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
cannot send a network report.

No completion or Issue contains request/response bodies, names, email addresses, cookies, tokens, raw exception
messages, digest values or replica ids. Existing authentication/access diagnostics use
account UUIDs; new completion records use no account identifier. Access paths are matched templates
or `unmatched`. Machine-code allowlists discard arbitrary body strings. Exception messages remain
available only to existing application responses/storage where those contracts require them.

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
named after one only the server records, the six `subscription_*` lifecycle events below, or `ai_spend`, a series
that holds only the server's events, drops alone, and a batch whose session key starts `subscription-` or is
`windmill-backend`, the device keys the server's events are told under, is refused with 400: no client can forge a
server event, write into its series or take its insert ID.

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

The HTTP coverage test enumerates every source registration, rejects alternate registration APIs,
and requires the shared registrar, including handlers in headers and computed method lists. Failure, refusal,
asynchronous correlation, exact JSON preservation and callback
exception cases use capture sinks. Every test source is listed in `CMakeLists.txt`. Process-level
`log_lifecycle` regressions run `windmill_log_lifecycle_probe` through 500 refused writes at EOF and at SIGABRT,
and through shutdown with a permanently stalled stdout.
Queue, heartbeat and session tests cover bounded shutdown/loss accounting, idle ticks,
actual writes, one INFO completion per request id and two-decimal duration serialization.

In the table, **completion** means all six fields above; **unexpected** means a correlated Issue
with static operation and compiled type, excluding expected refusals.

| Path / boundary | Operation | Logged | Sentry Issues |
| --- | --- | --- | --- |
| `POST /v1/auth/magic-link` (platform; rest) | `platform.POST.v1.auth.magic.link` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/verify` (platform; rest) | `platform.POST.v1.auth.verify` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/verify-code` (platform; rest) | `platform.POST.v1.auth.verify.code` | completion; bounded refusal or result | unexpected |
| `GET /v1/auth/google/start` (platform; rest) | `auth.google.start` | completion; bounded refusal or result | unexpected |
| `GET /v1/auth/google/callback` (platform; rest) | `auth.google.callback` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/apple` (platform; rest) | `platform.POST.v1.auth.apple` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/apple/create` (platform; rest) | `platform.POST.v1.auth.apple.create` | completion; bounded refusal or result | unexpected |
| `DELETE /v1/me/sign-in-methods/apple` (platform; rest) | `platform.DELETE.v1.me.sign.in.methods.apple` | completion; bounded refusal or result | unexpected |
| `POST /v1/auth/apple/native` (platform; rest) | `platform.POST.v1.auth.apple.native` | completion; bounded refusal or result. Where the server keeps Apple's tokens, an `authorizationCode` redeemed at Apple writes the vendor line `vendor=apple op=exchange status=…`, and one that brings no token for the signed subject one WARN `apple native: the authorization code granted no token for the signed subject, none is kept (cause=…)` line, the cause a bounded word: `another-subject` for a code granted to another subject, else Apple's answer (`invalid_grant` or another of its error words, `400` for a body that names none, an HTTP status, `timeout` past 3 s, `unreachable`, `network`, `tls`, `bad-reply` for a body that grants no subject to this client, `unsigned` for a key that would not sign); the sign-in answers as without it | unexpected |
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
| `POST /internal/credentials/resolve` (platform; internal; a resolved credential's use stamped beneath it, as `auth.session.refresh` for a session asked about for `app`) | `auth.credentials.resolve` | completion; `ok` whatever the token is, `http_400` (WARN line naming the shape it expected) for a body that is not `{token, audience}`; no token, kind or account on the line. A request without one `Bearer` of a service's `PLATFORM_SECRET` is answered `401` by the internal listener before it is routed: one WARN `internal listener: refused 401` line, no completion | unexpected |
| `PUT /internal/sessions/{sid}/replicas/<service>` (platform; internal), roadmap, gym or journal, each while its `PLATFORM_SECRET` is set | `auth.session.<service>_replica` | completion; `ok`, `unchanged` (INFO, and its `404` access line too) for a session gone, which is no fault, `http_400` (WARN line naming the shape it expected) for a body with no replica id; no session id or replica on the line. Refused `401` before it is routed as the resolve door is; another service's secret is refused `401` once routed, on the same WARN line, naming the service that asked | unexpected |
| `POST /internal/ai-passes` (platform; internal), while `JOURNAL_PLATFORM_SECRET` is set | `ai.server_pass.sign` | completion; `ok`, `unchanged` (INFO, and its access line too) for a person's answer that is not on, `409`, or an account that is gone or closed, `404`; `http_400` (WARN line naming the shape it expected) for another body or feature; no account or pass on the line. Refused `401` as the replica doors are | `503` without `AI_PASS_PRIVATE_SEED`, with a WARN line; anything else unexpected |
| `POST /v1/events` (platform; rest) | `platform.POST.v1.events` | completion; bounded refusal or result | unexpected |
| `POST /v1/feedback` (platform; rest) | `platform.POST.v1.feedback` | completion; bounded refusal or result | unexpected |
| `WorkerPool::post` refused for a full queue (`ai-installation-http`, `ai-pass-http`, `subscription-claim`, `fork-descriptions`, `sign-in-plants`) | `worker_pool.saturated` | none; the caller answers 503 | once per five minutes per pool |
| `platform/application/RetentionSweep.h via platform/application/Heartbeat.h` (background) | `background.retention` | completion; bounded stage outcome | unexpected |
| `platform/application/RetentionSweep.h` (background) | `platform.retention` | completion; bounded stage outcome | unexpected |
| `platform/application/ClosedAccountSweep.h via platform/application/Heartbeat.h` (background) | `background.closed-accounts` | completion only for an erased account or failure | unexpected |
| `platform/subscriptions/UnbindSweep.cpp via platform/application/Heartbeat.h` (background) | `background.subscription-unbinds` | completion only for a pass that failed, as one that cannot read the owed unbinds; each attempt writes its own `subscription.unbind` | unexpected |
| `platform/application/AppleRevokeSweep.cpp via platform/application/Heartbeat.h` (background) | `background.apple-revokes` | completion only for a pass that failed, as one that cannot read the owed revokes; each attempt writes its own `auth.apple.revoke` | unexpected |
| `platform/subscriptions/GrantSweep.cpp via platform/application/Heartbeat.h` (background) | `background.subscription-grants` | completion only for a pass that failed, as one that cannot read the owed grants; each attempt writes its own `subscription.grant.deliver` | unexpected |
| `AuthService::eraseFinalCloses` via `ClosedAccountSweep` (background) | `auth.account.erase` | DEBUG completion per erased account, door `background`, nested in `background.closed-accounts`; one INFO `auth: closed account erased` line per account with the door, the erased account's id and the shared `request_id`; a failed account is an ERROR completion and the pass goes on to the next | unexpected |
| `platform/subscriptions/FeedFollower.cpp follow` (background, on its own thread: at most 5 s apart once caught up, at once when asked to reach a seq, 30 s after a read that made no progress; off while `SUBSCRIPTIONS_INTERNAL_URL` and `SUBSCRIPTIONS_INTERNAL_TOKEN` are unset, which one INFO line says at start) | `subscription.follow` | one completion per page read, door `background`: `ok` for a page applied, its cursor moved in the same transaction; `rebuilt` (WARN) when a restored ledger, read whole from zero, replaced the copy in one transaction, after one WARN `subscription follow: the ledger was restored (…)` line naming the cause; `unavailable` (WARN) when the feed could not be read, beside one WARN `subscription follow: the feed is unavailable (…)` line naming a bounded answer (`timeout`, `unreachable`, `network`, `tls`, `bad-reply`, an HTTP status, `malformed`, `out-of-order`, `epoch-changed`, `behind` for a rebuild that met an empty page short of the ledger); `behind` (WARN) for an empty page while the ledger reports newer events; `failed` (ERROR) for a page that could not be applied and rolled back whole, read again at the next attempt. A read that finds the copy caught up writes no line. No line or report carries an account id, a seq, an epoch, a body or the bearer secret | `failed`: unexpected, with the exception type. `subscription.follow.restored` (`cause=epoch` or `cause=latest_seq_below_cursor`) when a page starts a rebuild, and `subscription.follow.stalled` (`cause=behind` or `cause=failed` with `behind=N`, how far the ledger's newest seq is past the cursor, or `cause=unavailable answer=…`) when the cursor has not moved for 60 s while the ledger reports newer events or the feed cannot be read, beside one WARN `subscription follow: the cursor has stalled (…)` line naming that cause, which the report does not carry; each at most once per 5 minutes and under a request id of its own, apart from the read's completion. `subscription.follow.unknown_word` once per word per process, under a request id of its own, when an entry that still applied carries an event type, store or offer the contract does not name yet, beside one WARN `subscription follow: the feed names a word the backend does not know (field=word)` line; a word that is not 1–64 of `a-z0-9_` reads `(not a word)` |
| `platform/subscriptions/PgLifecycleEvents.cpp consume` (background, in the follower's page transaction, per lifecycle entry) | `subscription.record` | DEBUG completion per lifecycle entry, door `background`, nested in the page's `subscription.follow`: `ok` when recorded in the page, its forward waiting on the page's commit; `unchanged` when its key was recorded before (a page read again, a rebuild). Other entries write no line. No line carries an account id, a subscription id or a key | `failed`: unexpected, with the exception type, under the page read's request id; the page rolls back and is read again |
| `platform/subscriptions/UnbindSweep.cpp deliver` via `OwedSweep.h attempt` (background, on its own thread: a pass as soon as an erasure commits, 10 s after start, then every minute, each attempting at most 20 owed unbinds, the longest owed first; off while `SUBSCRIPTIONS_INTERNAL_URL` and `SUBSCRIPTIONS_INTERNAL_TOKEN` are unset, when one INFO line at start says the unbinds wait and each erasure that commits meanwhile writes one WARN `subscriptions: an erased account's unbind is owed to the subscription service and waits, since the unbind sweep is off …` line) | `subscription.unbind` for the unbind a deleted account owes the subscription service, recorded in `owed_subscription_unbinds` by the trigger on every delete of a `users` row, an erasure's or a fold's, in the deleting transaction (subscriptions.md §6.4) | one completion per attempt, door `background`, under a request id of its own: `ok` (INFO), the service answered 204 and the owed row is deleted; `owed` (WARN) for any other answer or none, a 404 included, with the service's bounded answer as its `code` (`timeout`, `unreachable`, `network`, `tls`, `bad-reply` or an HTTP status), its attempt counted and the next due after a wait that doubles from one minute to at most an hour, at the first pass past it, beside one WARN `subscription unbind: an erased account's unbind is still owed to the service (answer=… attempt=N)` line; `failed` (ERROR) when the owed row could not be kept or deleted, which ends the pass. No line or report carries an account id, a body or the bearer secret | `owed`: an Issue at level error under `subscription.unbind`, outcome `owed`, tagged with `code` (the answer), `attempt` and the attempt's `request_id`, once the unbind has been owed five minutes and then at most once an hour for each owed account, so a restart shorter than five minutes raises none. `failed`: unexpected, with the exception type; a pass that cannot read the owed unbinds fails `background.subscription-unbinds` |
| `platform/application/AppleRevokeSweep.cpp deliver` via `OwedSweep.h attempt` (background, on its own thread: a pass as soon as an erasure commits, 10 s after start, then every minute, each attempting at most 20 owed revokes, the longest owed first; on only while the server keeps Apple's tokens, both the Sign in with Apple key and `APPLE_TOKEN_SEAL_KEY` set, when one INFO `apple tokens: kept=yes, a deleted Apple door's revoke is repeated until Apple takes it, every 60 s, and given up after 30 days` line says so at start; otherwise one INFO `apple tokens: kept=no client_id=set|unset sign_in_key=set|unset seal_key=set|unset` line, and a revoke owed meanwhile waits) | `auth.apple.revoke` for the revoke a deleted Apple door that held a refresh token owes Apple, recorded in `owed_apple_revokes` by the trigger on every delete of such a `user_identities` row, an erasure's or a removal's, in the deleting transaction (AUTH.md, Apple's tokens) | one completion per attempt, door `background`, under a request id of its own, with Apple's bounded answer as its `code`: `ok` (INFO), Apple answered 200 (`revoked`) or `invalid_grant` and the owed row is deleted; `owed` (WARN) for any other answer or none (`invalid_client` or another of Apple's error words, `400` for a body that names none, an HTTP status, `timeout`, `unreachable`, `network`, `tls`, `bad-reply`, `unsealable` for a token the seal key cannot open, `unsigned` for a key that would not sign), its attempt counted and the next due after a wait that doubles from one minute to at most an hour, beside one WARN `apple revoke: a deleted Apple door's revoke is still owed to Apple (answer=… attempt=N)` line; `failed` (ERROR) when the owed row could not be kept or deleted, which ends the pass. The hourly retention sweep deletes a revoke owed 30 days, whether or not this sweep runs, and counts it on its INFO `retention: removed …` line as `apple revokes given up after 30 days owed`; a pass that gave
any up also writes one WARN `retention: gave up N apple revokes Apple did not take in 30 days owed, their authorizations
left to Apple` line, which reaches Sentry as a Log. Each call to Apple also writes its vendor line, `vendor=apple op=revoke status=…`. No line or report carries an account id, a subject, a token, the client secret or a body | `owed`: an Issue at level error under `auth.apple.revoke`, outcome `owed`, tagged with `code` (the answer), `attempt` and the attempt's `request_id`, once the revoke has been owed five minutes and then at most once an hour for each, so a restart shorter than five minutes raises none; an `unsealable` one only once, since every attempt answers alike until its seal key is back. `failed`: unexpected, with the exception type; a pass that cannot read the owed revokes fails `background.apple-revokes` |
| `platform/subscriptions/GrantRecorder.cpp consume` (background, in the follower's page transaction, per event of a production period, after the copy and the lifecycle events; a rebuild being one page holding the whole ledger) | `subscription.grant.owe` for the grant each paid period owes the AI service, one row of `period_grants` (docs/foundation/ai-service.md I-7, subscriptions.md §6.3) | one completion per statement it records, door `background`, under a request id of its own, written once the page commits, so a page that rolls back writes none: `ok` (INFO), a grant recorded, or one that comes to want something else, owed unless what is known of the service is what it now wants; `unchanged` (INFO), a statement that leaves what the grant wants as it was, or one no later than the row's in the same epoch; `no_account` (WARN), a period of an account the backend no longer holds, which records nothing; `conflict` (WARN), a recording under another account than its grant's, which records nothing; `failed` (ERROR, at once, no report of its own) with `code` `read` or `write`, which fails the page. A sandbox period, an event the contract does not name, and a period with no row whose entry would fund nothing write no line. No line or report carries an account id, a period id, a price or a body | `conflict`: a Sentry event at level warning under `subscription.grant.owe`, outcome `conflict`, tag `event`, once the page commits. A failure is the page's Issue under `subscription.follow` as it rolls back |
| `platform/subscriptions/GrantSweep.cpp deliver` via `OwedSweep.h attempt` (background, on its own thread: a pass soon after a page that left a grant owed commits, 10 s after start, then every minute, each taking at most 20 grants under the sweep's lock: those owed and due, every running period's grant among them once after the first apply of `db/schema.sql`'s step `period_grants_owed_for_ai_grant_starts`, which the `migrate` one-shot logs as a `NOTICE` reading `period_grants: N grants of running periods owed to the AI service again`, then, with room left, those of a running period settled 24 h ago or more, whatever the service answered, every Close before any Fund, then by period start and the statement that recorded the grant; a pass ends between attempts once the server is told to stop, and the door ends the call in flight. With `AI_INTERNAL_URL` and `AI_FUNDING_SECRET` unset one INFO `subscriptions: the AI service's grants door is off (…)` line says so at start, and set one INFO `subscriptions: each paid period's grant is brought to the AI service until it takes it, every 60 s` line) | `subscription.grant.deliver` for an attempt at the AI service's grants door: the grant claimed (nothing known of the service until its answer is written), then Fund, Reopen where it answers `replay`, or Close at the earliest of the period's end, its refund and its account's erasure; and `unattempted` for a pass that can attempt nothing | one completion per attempt, door `background`, under a request id of its own, labelled `step` (`fund`, `reopen`, `close`) with the door's answer as its `code` (`ok`, `replay`, `conflict`, `not_found`, `400`, `401`, a 5xx, `timeout`, `unreachable`, `network`, `tls`, `malformed`, `stopping`, `reference`): `funded`, `closed` (INFO) and `unchanged` (INFO, a close of a reference the service funded nothing under, asked again each day while the period runs), the answer written whatever the row became; `conflict` (WARN), the service holds the period's reference under another account or period and funded nothing, asked again each day; `moved` (WARN), the answer written while a page made the row want something else, which stays owed and is due at once; `held` (WARN, `code` `held`), the grant's row held by a page past a 500 ms wait, or a deadlock with one, left to the next pass; `owed` (WARN) for an answer that says nothing of the service, its attempt counted and the next due after a wait that doubles from one minute to at most an hour, beside one WARN `subscription grant: a paid period's grant is still owed to the AI service (step=… answer=… attempt=N)` line, the pass ending where the door gave no answer; `failed` (ERROR) with `code` `claim` or `write`, which ends the pass; `unattempted` (WARN, `code` `door_off` or `locked`, label `owed`, the count) when the door is off or another session holds the lock and grants have been owed five minutes, then hourly, beside one WARN `subscription grant: no grant can be brought to the AI service (cause=… owed=N)` line. An erased account's grant is removed once the service has taken its Close. No line or report carries an account id, a period id, the funding secret or a body; the period id travels only in the request's path | `conflict`: a Sentry event at level warning under `subscription.grant.deliver`, outcome `conflict`, tag `step`, the first time a grant meets it. `owed`: an Issue at level error under `subscription.grant.deliver`, outcome `owed`, tagged `step`, `answer` and `attempt`, once the grant has been owed five minutes and then at most once an hour. `unattempted`: an Issue tagged `cause` and `owed`, on the same pace. `failed`: unexpected, with the exception type; a pass that cannot read the owed grants fails `background.subscription-grants` |
| `AuthService::revalidate` (every request a session serves) | `auth.session.refresh` | DEBUG completion only for actual session UPDATE; ERROR on failure | unexpected |
| Sign-in (link, code, Google, Apple, account link) meeting a close past its grace | `auth.account.erase` | DEBUG completion, door `server-origin`, nested in the sign-in route's INFO completion, before the new account is made; one INFO `auth: closed account erased` line with the door, the erased account's id and the route's `request_id` | unexpected |
| `AmplitudeClient::forward` | `amplitude.forward` | completion after all retries; `ok`, `http_NNN`, `rate_limited`, `failed` | unexpected transport/5xx |
| `PgLifecycleEvents` marking `events.forwarded_at` after confirmed initial Amplitude delivery (bounded 250 ms `StatementLimits` deadline so slow Postgres never blocks Amplitude's event loop) | `events.mark_forwarded` | ERROR completion `failed` only when the update throws or times out, door `background`, under a request id of its own; a successful mark writes no line, and a failed mark leaves `forwarded_at` null for `events.resend` to recover with the same `insert_id`. No event props, user id, email, key or API key | unexpected storage failure |
| `platform/application/ServerEventResender.cpp pass` (background, on its own thread: 30 s after boot, then every 60 s, up to 50 due unforwarded server events at least 30 s old per pass; transient failures back off per row 2 min–60 min and trip the pass breaker after 3 consecutive transient failures; non-429 4xx rejections back off per row 1 h–24 h without tripping the breaker so newer rows keep delivering; off while `AMPLITUDE_API_KEY` is unset, which one INFO line says at start) | `events.resend` | one completion per pass that finds due unforwarded work or fails, door `background`, carrying bounded numeric `sent`, `failed` and `rejected` counts and `duration_ms`: `ok` (INFO) when every event in the batch was confirmed and marked forwarded; `partial`, `unavailable` or `rejected` (WARN) when one or more deliveries failed transiently or were rejected with 4xx; `stopped` (INFO) when shutdown cut a pass after sending at least one event; `failed` (ERROR) when reading, marking or backing off the store threw. A pass that finds no due unforwarded rows writes no line. No event props, user id, email, key or API key | `failed`: unexpected storage failure under `events.resend`, with the exception type. `events.resend.failed` (`failed=N`) once per five minutes (`FailureWindow`) when transient resend failures persist for at least five minutes, cleared once a pass completes with zero transient failures. `events.resend.rejected` (`rejected=N`) at most once per hour (`FailureWindow`) when a pass encounters non-429 4xx rejections |
| `POST /v1/ai/passes` | `ai.pass.sign` | one completion, including the durable address admission; bounded `client`, configured `use`, positive `version`, principal kind and plan; no pass or identifier | `ai-pass` for unexpected authentication, entitlement, counter or signer failures; ordinary refusals, including a full pass queue, are log-only |
| `POST /v1/ai/installations` | `ai.installation.issue` | bounded issue or rate-limit outcome | unexpected storage/credential failures |
| `GET /v1/ai/installations/current` | `ai.installation.read` | HTTP status via access log; a read that fails answers 503 `ai_accounting_unavailable` with an ERROR completion `failed` and an ERROR access line; no credential, balance or identifier | unexpected read failures |
| `POST /v1/ai/installations/bind` | `ai.installation.bind` | `ok` (a replay included) or bounded binding refusal | unexpected binding failures |
| `GET /v1/me/ai-services` (`platform/ai_consent/AiConsentApi.cpp get`) | `ai.consent.read` | ERROR completion `failed` only, door `rest`; a read that does not fail leaves no line, and a failed one answers 503 `ai-services-unavailable`; no answer, account or time | unexpected read failures, with the exception type |
| `PUT /v1/me/ai-services/{feature}` (`platform/ai_consent/AiConsentApi.cpp put`, `AnswerAiFeature`) | `ai.consent.answer` | one completion per request, product `platform`, door `rest`: `ok` for an answer stored; `unchanged` for one given no later than the answer stored, which the reply carries; the door's refusals at WARN, nothing written: `unauthenticated` (401), `unknown-feature` (404), `malformed` (400). Once the body is read the line carries `feature` (`coach`, `talk`, `echoes`) and `answer` (`on`, `off`); no line carries an account id or a time | `failed`: unexpected, with the exception type |
| Expired network-key sweep | `ai.installation.prune` | committed deletion only | unexpected retention failures |
| `GET /v1/subscription` (`platform/subscriptions/SubscriptionApi.cpp`, read from the entitlement copy) | `subscription.read` | HTTP status via access log, and an ERROR completion `failed` when the copy cannot be read, answered 503 `subscription_unavailable`; no entitlement, store, account or address in telemetry | `failed`: unexpected, with the exception type |
| `POST /v1/subscription/app-store/claims` (`platform/subscriptions/SubscriptionApi.cpp claimAppStore`: a compact JWS of at most 32 KiB forwarded to the service's internal claim door under the session's account by `SubscriptionServiceClient::claim`, an account's claims one at a time on the four `subscription-claim` worker threads, then a wait of at most 5 s for the follower to bring the copy to the claim's seq; an address is held to 20 claims a minute) | `subscription.claim` | one completion per claim, product `platform`, door `rest`: `ok` (INFO), answered 200 from the copy once it holds the claim; `copy_behind` (WARN), answered 202, the service recorded the claim and the wait ran out; the service's refusal code at WARN: `invalid_transaction`, `bound_to_another_account`, `account_erased` (answered 401), `too_large` (its 413, answered 400), and for its 503s `unavailable`, `store_unavailable`, `store_api_unavailable` and `timeout`, the request it gave up on itself; the door's own refusals at WARN, before the service is asked: `http_401` for a caller not signed in, `malformed` for a body that holds no compact JWS of at most 32 KiB, `unconfigured` while the follower is off, `busy` when the account already has four claims taken or the claim's threads take no more, `expired` for a claim still waiting to be taken 25 s on, `stopping` for one waiting when the process is told to stop; `rate_limited` (WARN, 429) from the per-address limit; `unanswered_<answer>` (WARN) when the service gave no answer the contract describes (`timeout`, `unreachable`, `network`, `tls`, `bad-reply`, an HTTP status, `malformed`); `failed` (ERROR) when the copy cannot be read after the claim. Every 503 answers `subscriptions_unavailable`, which the access log reads as a refusal on this route. No line or report carries the signed transaction, a transaction id, an account id or a seq | `failed`: unexpected, with the exception type. `subscription.claim.unanswered` (`answer=<answer>`, `413` for the service's) once per answer per five minutes, under the request id of the claim that met it first. `subscription.claim.seq_unreached` (`cause=past_the_ledger`) once per five minutes when the service answered a seq past the newest event of the ledger a read begun after the claim found the copy caught up with. A full queue also files `worker_pool.saturated` (`pool=subscription-claim`) once per five minutes, as an Issue |
| The paid line at start (`platform/infra/main.cpp`, `SUBSCRIPTIONS_PURCHASABLE_STORES`) | `subscription.paid_line` | one ERROR `subscriptions: SUBSCRIPTIONS_PURCHASABLE_STORES names a store the paid line cannot open; it stays closed` line when the variable names a store outside `app_store` and `play_store`, `paddle` included; the server starts and keeps that store closed. Neither the line nor the report carries the value | one report per start, detail `unknown_store` |

The pass feature declares its metadata schema and route policy. The shared write observer enforces
bounded labels and reserved fields; the final response boundary applies the route’s `no-store`
policy, including responses sent before a write observation starts.

Process construction and teardown exceptions use `server.lifecycle` or `process.shutdown` with the same privacy rules.

## Gym setup and workout events

Native setup emits `gym_setup_step` through `/v1/events`, with `screen:coach` and the bounded action labels `shown`, `screenshot`, `describe`, `build_manually`, `clarify`, `drafts_rejected`, `open_routine`, `routines_saved`, `keep_routines`, `photo_selected`, `photo_removed`, `review_routines`, `review_closed`, `save_routines`, `sign_in`, `connect`, or with `screen:receipt` and `action:keep` (the phone's first signed-out receipt). A failed save includes `outcome:failed`. Client validation excludes questions, option values, routine names and allowance amounts. The product-neutral intake stores and forwards the accepted event using its existing batch observation.

Native workout adjustments emit `gym_workout_adjusted` with `screen:workout`, `field:weight|reps` and `outcome:ok|failed`. Movement edits emit `gym_exercise_updated` with `screen:movement`, `action:rename|equipment` and `outcome:ok|refused|failed`. These events contain no exercise IDs, names, entered loads, reps, drafts or user text. Client schemas constrain the labels; the product-neutral intake preserves them and supplies platform attribution.
