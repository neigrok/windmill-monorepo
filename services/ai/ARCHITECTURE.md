# AI service

The [service contract](../../docs/foundation/ai-service.md) defines the wire, accounting rules and
limits. This workspace implements that contract independently of the accounts service. Existing product
callers still use the backend; their migration is outside this service.

## Boundaries

| Crate | Owns | Runtime dependencies within this workspace |
|---|---|---|
| `ai-domain` | Exact money, periods, tier and price policy, accounting decisions | None |
| `ai-storage` | PostgreSQL snapshots, transactions, migrations and recovery | `ai-domain` |
| `ai-providers` | Provider request validation, counting, streaming and sealed continuation data | No storage or server dependency |
| `ai-server` | Pass verification, public and internal listeners, task ownership, results and telemetry | Domain, storage and providers |
| `ai-pass-signer` | Offline signing tool | Never linked into the server |

`check-dependencies.sh` checks normal and build dependencies. Domain tests may use test libraries;
the production domain has no I/O, async runtime, serializer or database dependency. Providers and
storage cannot depend on one another.

The server owns its listener and telemetry modules. A separate implementation keeps AI's detached
provider calls, long drain and content restrictions independent of the subscription service's
request lifetime. It does not introduce a shared runtime crate between the services.

In `server/src`, `lib.rs` holds the service and both routers. `text.rs`, `live.rs` and
`pictures.rs` are the call kinds, each with its handler and its pipeline, which the public router
mounts. `doors/` holds what each door shares (authentication, the reads and the request log) and
the internal door's grant and correction writes. Each internal handler takes its credential as its
first argument, an extractor that refuses any other bearer: `Funder`, `Operator` or
`BudgetsReader`. `BudgetsReader` admits the operator, and the reader secret only on the route it
matched being `GET /internal/v1/budgets`, so a handler mounted anywhere else refuses the reader even
when it asks for `BudgetsReader`. `maintenance.rs` is the pass the process runs every second: it takes
a lost ledger lock back, sweeps when one is due or the lock was just retaken, and reports the
outboxes. `telemetry.rs` names once, as types, each
operation its reporters send to Sentry: `Failure` for errors, each ledger operation among them, and
`Warning` for warnings.

## Accounting

Money is a checked, nonnegative integer number of nano-USD. HTTP amounts are exact decimal strings.
Neither parsing, reservation nor settlement uses floating point. The tier and price files are
startup inputs; a missing rate or unsupported model configuration prevents startup and is reported
as `policy.load`.

A budget whose limit comes from the tier table, an own budget or a shared pool, takes the limit of
the table the running service loaded wherever it is read: admission and the allowance decide under
it, the operator doors show it and threshold crossings are judged against it. One domain rule,
`TierTable::limit_in_force`, names that limit while the budget's period is open, and storage passes
every budget row it reads through `Accounting::in_force`, which applies it, taking a pool's name
from the row's budget key; a key that does not parse names no pool. A budget whose period has ended
keeps its stored limit, the one it last admitted a call under, and a grant's budget keeps the amount
it was funded with. An allowance read runs in a read-only snapshot on a pooled connection and counts
a budget not yet stored as unused; only admission writes a budget, inside the transaction that
decides. Loading a table writes no stored limit, so a pool's crossings under a lowered limit are
judged when money next moves on it. `ai_thresholds` keys a crossing by the limit it was reached
under, so each crossing fires once for each limit.

PostgreSQL holds only accounting metadata. A call records its provider, model, price version and
rate snapshot, budget pins, usage counts, state and charge, and the token of the admission attempt
that wrote it. Threshold crossings and the sweep's ends wait in outbox tables
(`ai_threshold_outbox`, `ai_sweep_outbox`), written in the transaction that made them, until
`drain_events` reports them. Changing a price file does not reprice an existing call. The database
holds no request or response JSON.

The ledger holds a dedicated PostgreSQL session's advisory lock. Short mutation transactions run
on that same session under a mutex; losing the session prevents another mutation from committing
under an unrelated pooled connection. Provider I/O never holds the writer. Other connections serve
reads, the allowance among them. A request verifies its pass without the database. A read passes
the read rate before it touches the ledger; a request that brings a call passes the principal's
gate of `PUTS_PER_MINUTE` before it does, and its exact call-start rate is checked once the
allowance has named its tier. `rate_limited` and `busy` answer without reading the ledger.
The rate counters live in memory, split by a hash of their key into 64 shards, each with its own
lock and two generations. A check locks only its key's shard, moves the counter into that shard's
current generation and drops the counter's hits older than a minute. Once a minute the cleanup
timer retires each shard's older generation, whose principals made no request for at least a
minute, stamps the rotation inside the shard's lock, after every hit it retires, so a retired hit
is a minute old before the next rotation drops it, and frees the retired generation outside the
lock. A shard holds a 64th of the active principals, so a check
waits on a 64th of the work when a generation grows or is replaced, and on nothing outside its
shard.
Statement, lock and transaction timeouts bound database work, the statement timeout and the pool's
acquire timeout below the five-second client deadline each server database boundary has, so a slow
statement or a full pool is reported as itself. Every writer operation ends by waiting for the
session to answer, which also sends the rollback of any transaction the operation dropped on a
failure, so the writer never sits idle in a transaction holding row locks until
`idle_in_transaction_session_timeout` ends it and the lock with it. A writer operation abandoned at
that deadline marks the writer session, and the next use of the session reads the abandoned reply to
its end first and then rolls back whatever transaction the abandoned operation had opened. An
admission abandoned there may have committed, so before it answers, the door withdraws its call on
that session (`Ledger::withdraw`): it waits behind the admission's reply, finds the call by the
token that attempt wrote if the commit landed, ends it unconsumed and deletes its row. The call
then holds no reservation or place in flight past its answer, unless the withdrawal fails too: it
holds both until the sweep ends it. Until it is withdrawn, a request asking again for that
`reserved` call, which has no answer in memory, is answered `accounting_unavailable` rather than
`result_gone`. Shutdown starts its budget at the signal and never waits for a database-held lock
before closing admission.

The ledger holds no policy. `Accounting` in the domain holds the tier table and the price book, and
each ledger operation loads rows, has the domain plan, then persists the plan. Admission asks
`Accounting::needs` which budgets and identity facts its scope reads, loads them, builds the `Scope`
from them, and writes the reservation and pins that `Accounting::admission` plans in one
transaction. The allowance's code is the first refusal, in admission's order and with its codes,
that does not depend on the call: the first refusal `admission_gate` gives a text call, else the
first of its budgets with nothing left. A call can still be refused, or refused with an earlier
code, when a budget or the background hour has less room than its least reservation, or when its
provider's fuse is open. A separate conditional update changes `reserved` to
`dispatched`. The provider adapter is called only after that update succeeds. Before admission, a
text call reserves the bytes its answer may keep (`AnswerBound::new(max_tokens).content`) from
`Service::answers`, a semaphore of `ANSWERS_TOTAL` bytes, gives back what its admitted `max_tokens`
does not keep, and holds the rest until its last event is in its lingering result; a call the
semaphore cannot hold is answered `busy` before admission and writes no call. The adapter fails an
answer whose stream passes `AnswerBound::stream` or whose kept bytes pass `AnswerBound::content`; a
tool's input counts, before it is parsed, 64 bytes for each `[`, `{`, `,` and `:` outside a string
in its JSON, and its `toolCall` event borrows the parsed input instead of copying it. Past either
bound it drops what it kept and reads the rest of the stream only for the usage and stop reason, so
the call settles from its usage. A tool call the next request would refuse ends the answer the same
way before its `toolCall` event: an input nested past `ToolCall::MAX_INPUT_DEPTH`, read from its
bytes before they are parsed, or an id or name `ToolCall::fault` refuses, the check
`TextRequest::validate` makes of an echoed call. A frame nested deeper than a tool's input can sit
is not parsed. When it starts a `tool_use` block, read from its event name and its block's type, it
counts as such an input; any other ends the answer the same way as a protocol fault, which counts
toward `provider.failing`. It seals the carry from the kept blocks and then moves their text
into the finished message, and `Results::push` serialises an event once, only while its entry is
kept and outside its lock, which it takes again to store the event if the entry is still kept. A
repeated caller ID attaches to the existing call; it never dispatches another request within call
retention.

Text and live share one prelude in `server/src/admission.rs`, in this order: the gate of
`PUTS_PER_MINUTE`; the caller ID's form; the binding and owner grant, so an account sees the calls
of the installation its pass names; the lookup, where a known ID attaches whatever new calls the
principal is bringing; then the claim. A claim holds the ID under its own principal and, for an
account's pass, the installation the pass names (`Identity::named_principals`), whatever account
that installation is bound to, since the lobby reads no binding. Installations bound to the account
that its pass does not name are reached by the lookup but not claimed, and a pass naming an
installation bound to another account can make that account wait on the same ID. A request for an ID
claimed under one of its principals waits for that claim and then looks the ID up again, so
simultaneous first requests attach to one call; at most eight wait for one principal, each for at
most `WAITING_BOUND`. A principal holds at most four claims at once, background work's counted
apart, and a claim held under two principals counts once, against the one that brings it. The load,
the tier, the call-start rate, the writer lock, the capability and the allowance's code follow. The
body is read last, before the call takes a process place. Its bytes are charged as they arrive, to a
process-wide budget that picture uploads share and to the principal's share of it, and given back
once the body is read whole, refused or dropped; a declared length holds nothing. A body still
arriving when shutdown begins answers `busy` at once. Each `busy` is counted with its reason.

Settlement changes a call's state and every pinned budget together. Repeating it returns the stored
outcome; `Call::settlement` decides which. An uncertain text call spends its reservation. An
operator correction changes the original pinned budgets and retains the earlier charge. Grant
operations are ordered and idempotent; Close and Reopen do not commute. Subscription and owner
references have separate namespaces. Each grant keeps the period it was funded for. `GrantsInForce`
in the domain holds an account's grants in force at an instant, ordered by expiry, start and
reference; storage loads them and hands them to it. A call draws on them as one group. Their
`Balance` sums what each has left, and resets with the soonest subscription grant among them, or
the soonest grant without one; the allowance reads it, and admission fits a text call's output cap
to it. `GrantsInForce::draw` fills the grants in order with the reservation, each giving what it has
left and the next the rest, and `GrantsInForce::pins` turns that draw into the call's pins, one for
each grant's share, which storage writes. A pin records where in the call's reservation its grant's
leg begins (`reserved_before`). Every move of a call's money, from admission to correction, goes
through `Legs`, which fills the legs in order, so each part of the reservation is charged once, to
the grant that gave it, and a cost above the reservation to the last leg.

Installation bindings are permanent. Separate monthly aggregates retain the installation's held
and spent amounts independently of call-row retention. A free account counts its bound installations'
current month and every bound call still in flight. Those costs never move into a paid grant.

A pass whose client is `server` is background work, decided before the plan is read. The tier
table's `[background]` section is parsed into a row of the `background` tier, and every call row
records that tier. Such a call pins the account's background month and the shared background month
and day, never an allowance, a grant or a free pool. Its calls in flight are counted apart from the
person's by that tier, and its rate counters are keyed apart. Admission also fits its reservation
under the background hour: the configured amount less what background calls spent over the trailing
hour and what open background calls hold. That refusal is the internal code `background_hour`, sent
as `paused`. Its standing has no wire form, so its refusals and answers carry a null allowance.

Live transcription reserves another slice before forwarding audio that would exceed its reserved
billable duration. Billable seconds are the sum of each turn rounded upward, including the current
turn; rounding only the total byte count would underreserve many short turns. Incremental charges
make running sessions visible to the provider fuse. Final settlement applies only the remaining
difference. Each slice is drawn from the grants in force when it is reserved, so a session open
across the end of one grant takes its next slice from the others, and a slice can span two grants.
Storage hands the domain the grant of the call's last leg (`LiveCapacity::last_leg`), and a slice's
first share on that grant extends the leg rather than pinning a new one.

## Task and content lifetimes

A service-owned task retains each admitted call after its HTTP reader disconnects. The provider
adapter follows no redirect. Its counts wait in one line that sends them a pace apart, one place to
a principal, and turns away at once a count whose turn would leave no room for the answer; a count
dropped while it waits gives its place back. It retries nothing but a count the provider
rate-limited, once, when its `retry-after` leaves that room before the count's deadline (spec
§8.1). A malformed
or oversized provider stream is drained with content discarded, bounded by the call deadline. Only
known unconsumed work releases a reservation.
Live provider writes have a one-second deadline; cancellation drops the unfinished transport write.
Attempted audio remains accounted even when that write times out. A ping from the provider is
answered by the session's next read or write rather than a write of its own, so a read that loses
its `select!` branch drops nothing. Unsent pongs are held to 1 MiB: past it, an unanswered pong is
replaced by the newest one, so a provider that pings and does not read cannot grow the session,
and the session's own writes stay bound by their deadline. A live session hands each
message to its connection's writer in order and waits for room rather than dropping one; a write of
one message to the caller that does not finish within two seconds ends the session as gone, and a
hand-over waiting on that writer fails at once.

An admission and its in-memory owner registration share a lifecycle lock with orphan recovery.
The sweep cannot mistake a newly committed call for an abandoned one. The same coordination closes
admission when shutdown begins. The startup sweep runs before the listeners open.

Settlement retries retain accounting evidence, not the provider answer. The caller receives a null
charge if settlement cannot finish within its response window; the owner continues trying. A call
without an owner is ended by the sweep, each in a transaction of its own that also writes the end,
the call's ID and the state it ended in, to `ai_sweep_outbox`. `drain_events` reports the outbox
every second as it reports threshold crossings, reading no other table, so an end and its report
commit together and a sweep cut by its deadline loses neither.
A row the build cannot read stays open, keeps its reservation held and is reported as `sweep.end`
with its cause, and the others still end. A cause that ends the session (`Cause::ends_session`)
stops the sweep, which answers it. A restarted process cannot replay content: the durable call
remains readable, but its result is gone.

Content types implement neither `Debug` nor `Display`. Provider boundaries turn errors into fixed
codes and never retain vendor error text. The provider receives no principal identifier. Signed
passes are verified before their payload is parsed, and production rejects published test keys
under every key ID.

Results live only in bounded memory. A new reader replaces the previous one. Active results count
toward the same bounds as ended results; eviction never cancels accounting or provider draining.
A principal cannot evict another principal's result.
Uploaded JPEG/PNG pictures live in a separate principal-keyed memory cache: 2 MiB each, 8 MiB per
principal, 256 MiB total including entry metadata, oldest first evicted. They expire 30 minutes after upload or last reference,
with a timer pruning idle entries. An idempotent upload keeps the first bytes and its original expiry.
The text boundary snapshots each unique picture under the cache lock, counts every reference and
inline image against the 8 MiB provider request limit before renewing entries, then encodes each
unique picture outside the lock. The provider checks the exact serialized body limit with a bounded
byte counter before counting and reservation;
a missing reference answers `picture_gone` without a call row, so the caller can repair it under the
same call ID. Uploads consume the read rate and make no provider call. A timer removes expired results even without
new traffic. Audio and transcript buffers are bounded separately from socket buffering.
The producing task owns a result guard. If it exits before a terminal event, the guard clears its
unfinished content and wakes readers immediately, independently of ledger recovery.

## Observability

Picture uploads emit one `picture.upload` line with a bounded outcome and duration, without picture IDs or bytes.
The service emits no product events. Calling surfaces own those events; accounting is read from
the ledger. Logs and Sentry carry fixed operation names, bounded policy labels, technical outcomes,
durations, counts, amounts and the service's numeric call ID. They never carry caller IDs, principal
IDs, passes, keys, prompt text, transcripts, tools, images, audio, provider error text or request URLs.
Write lines identify `product: ai` and their static door: `public` for every call, background
work's included, `internal` for the internal doors and `background` for the sweep. Terminal call
lines use the state actually settled, including a usage calculation that became assumed.

The tracing subscriber allows service targets only. Dependency tracing cannot expose HTTP headers
or WebSocket frames. Panic reports contain location and stack, without the panic payload. Container
core dumps are disabled.

| Signal | Level |
|---|---|
| Admission, withdrawal or settlement storage failure | Error |
| Assumed call or reservation excess | Error |
| Provider key or account refusal | Error |
| Answer past its bound, `provider.text` `answer_bound`; the call settles from its usage and is not counted toward `provider.failing` | Error |
| Answer holding a tool call the next request would refuse, `provider.text` `tool_depth`, `tool_id_length` or `tool_name`, and `tool_fault` on the call's line; the call settles from its usage and is not counted toward `provider.failing` | Error |
| Contradictory installation binding or owner funding cap | Error |
| Free or background pool threshold, one Issue per pool kind | Warning |
| Open provider fuse, conflicting Fund | Warning |
| Background hour refusing, `background.hour` | Warning at most once an hour |
| Unreadable threshold crossing, `ledger.drain_events` | Error |
| Call the sweep cannot end, `sweep.end` with its code and cause | Error |
| Invalid tier or price file at start, `policy.load` `policy_invalid` with the broken rule as `cause`; an unreadable one, `tiers_unreadable` or `prices_unreadable` with no cause | Error |
| `provider.failing`: at least half of at least five calls to one provider that ended in five minutes failed at the provider | Warning at most once every five minutes |
| Ordinary budget, capability, concurrency and request refusals, background work's included | Structured log only |

Shared-pool crossings are recorded transactionally with an outbox and reported with the pool's kind
and the limit they were reached under, as `limit_nanos` on the line and as a tag on the Issue; a
crossing that does not read is reported and the others still are. A `paused` refusal line names
its `ceiling`: `fuse` or `background_hour`. A live session's terminal line cut `went_away` names how
in `went_away`: `closed`, `unread`, `unanswered` or `quiet`, and a `quiet` one counts its
`late_frames`. A text call's terminal line, and a text refusal after its count, names in
`count_door` a count the provider's first answer did not give: `retried`, `rate_limited`, `paced`,
`deadline` or `unavailable`. A background call's terminal line and its refusal
lines carry `client: server` and `tier: background`, except an `accounting_unavailable` refusal,
whose line has no tier. Pre-authentication refusals, rate refusals and `busy` refusals,
background work's included, are aggregated by code, `busy` also by its reason, with no tier or
client, and the counts are written once more after the listeners close at exit. The public listener never
mounts an internal route, and funding, operating and reading use distinct bearer secrets.
Storage classifies a database error where it is raised (`crates/storage/src/error.rs`): a ledger
call either refuses with a code or is unavailable for a `cause`, a fixed label or the
five-character SQLSTATE, never the driver's message, the statement or a value. The server assigns
two causes of its own: `deadline` when a ledger call outlives the client deadline (`database` in
`server/src/ledger.rs`), and `lock_not_held` for `ledger.lock` when the writer session does not answer.
A database Issue carries that `cause` as a tag and in its fingerprint, and every `ledger.*` and
`sweep.*` report is limited to one per operation, code and cause a minute, so a missing table still
opens its own Issue during an outage and a sweep meeting one refusal on many calls opens one. Either door
reports an open fuse as `provider.fuse` once a minute for each provider. A live slice the ledger
refuses for a fault reports `ledger.extend_live` with the call's numeric ID, the reason and its
cause, once a minute for each. Storage refusals still reach their callers, and settlement keeps
retrying after its response deadline. Usage the price book cannot price is refused as
`unpriced_usage`, and the settling task then ends the call `assumed`; any other refusal ends it
`assumed` after `SETTLE_REFUSALS` refusals. A call whose row is gone, as a withdrawn one, is refused
`call_unknown`: the settling task reports it once as `ledger.settle` with the call's ID, answers a
null charge and releases the call's place at once.

The [runbook](RUNBOOK.md) covers local operation, investigation, correction and rotation. Live
provider billing checks and delivery of production alert rules are deployment acceptance gates;
simulated-provider tests do not establish them.
