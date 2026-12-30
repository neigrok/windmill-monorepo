# Operating the AI service

The [architecture](ARCHITECTURE.md) explains ownership and recovery. The
[contract](../../docs/foundation/ai-service.md) defines every refusal and wire shape. Production
provisioning, image pins, proxy routes and backups belong to the
[deployment runbook](../../backend/deploy/README.md).

## Build and local checks

Run from `services/ai`. Rustup reads the pinned toolchain. Tests use simulated providers and never
need a provider key. Set `AI_TEST_DATABASE_URL` to a disposable PostgreSQL cluster whose test role
may create databases before running the complete suite. Use TCP with password authentication, as CI
does, so fault-proxy checks also cover credentials. The database cases create separate test
databases; the full suite requires PostgreSQL.

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --locked --bin windmill-ai
python3 tests/operations/process_review.py --binary target/debug/windmill-ai -v
```

Bound the complete run with the test runner's timeout; CI also has job deadlines. For checks that
need no database, run `cargo test -p ai-domain -p ai-providers --locked`. The process probes also
need `psql`, `pg_dump` and `openssl` on the path.

The load probe signs its passes, starts the service and measures an honest caller's allowance read
and text call while idle, then starts an attacker in a process of its own: it reads the allowance
of 20,000 installations once each, so the rate counters hold that many principals, then holds 1,000
keep-alive connections of one more pass on `GET /v1/allowance` while 64 more keep reading the
20,000 allowances again, each at most once a second. It checks that the honest caller is never
refused and that both medians stay within twice their idle latency or 2 ms above it, whichever is
larger, and stops measuring once a refusal or a majority of slow samples decides the outcome. The
counters retire principals at their first rotation, at least 60 s after launch, and under the
hammer the attacker's readings refill them slowly, so the probe fails a measurement that ends after
that. Run it against a release build, as production runs; a debug build spends the
machine on pass verification:

```sh
cargo build --locked --release --bin windmill-ai
python3 tests/operations/load_review.py --binary target/release/windmill-ai
```

Build and probe the shipping image from the same directory:

```sh
docker build -t windmill-ai:local .
bash tests/operations/image_smoke.sh windmill-ai:local
```

The image probe creates and removes its own network and containers, publishes no host port, and
keeps caller admission closed. CI runs this same script.

The rules that keep every other role out of `windmill_ai` in production are checked from the repository
root, with Docker: `python3 backend/test/deploy/ai_db_test.py -v`.

The wire corpus and pass vectors live in `packages/api-contract/ai`. From the repository root, run
`python3 packages/api-contract/ai/passes/generate.py --check`,
`python3 packages/api-contract/ai/wire/generate.py --check` and
`python3 packages/api-contract/ai/check.py`. The checker validates states and required fields
separately from serialization tests.

## Start locally

Create a separate `windmill_ai` database and login role; do not point the service at the product or
subscription database:

```sh
createuser -h /tmp windmill_ai
createdb -h /tmp -O windmill_ai windmill_ai
```

`AI_DATABASE_URL` is then `postgresql:///windmill_ai?host=/tmp&user=windmill_ai`. Migrations run before the
listeners open. Store local configuration in the ignored `.env.local`, load it into the environment, then run:

```sh
cargo run --locked -p ai-server --bin windmill-ai
```

| Variable | Meaning |
|---|---|
| `AI_ENVIRONMENT` | `development` locally; `production` on the host |
| `AI_DATABASE_URL` | The AI role's PostgreSQL URL |
| `AI_PUBLIC_ADDRESS` | Public listener, default `0.0.0.0:8084` |
| `AI_INTERNAL_ADDRESS` | Internal listener, default `0.0.0.0:8085` |
| `AI_PASS_KEYS` | JSON object mapping key IDs to unpadded base64url Ed25519 public keys; `{}` admits nobody |
| `AI_CARRY_KEY` | Unpadded base64url encoding of 32 random bytes |
| `AI_FUNDING_SECRET` | A secret of at least 32 characters for grant operations |
| `AI_OPERATOR_SECRET` | A different secret of at least 32 characters for inspection and correction |
| `AI_READER_SECRET` | Optional third secret of at least 32 characters, distinct from the other two, that opens `GET /internal/v1/budgets` alone; empty opens nothing |
| `AI_ANTHROPIC_KEY` | Optional service-owned text provider key |
| `AI_OPENAI_KEY` | Optional live transcription key; the deploy renders it from the repository secret `OPENAI_API_KEY` |
| `AI_ANTHROPIC_URL`, `AI_OPENAI_URL` | Provider endpoints; production defaults are built in |
| `SENTRY_DSN`, `SENTRY_RELEASE` | Reporting destination and source revision |

Unencrypted provider endpoints are accepted only on loopback in development. Do not put a private
signing key in the server environment. Only the offline signer needs `AI_PASS_PRIVATE_KEY`; its
input is the exact JSON payload on stdin and its argument is the key ID:

```sh
cargo run --locked -p ai-pass-signer --bin pass_signer -- test-local < payload.json
```

The signer prints a credential: consume it locally, never paste it into logs, issues or reports.
The published development key in the pass corpus cannot open production, including under an alias.
A dark local service needs no signing or provider key. Both `/health` routes should return
`{"status":"ready"}`; an unauthenticated public call returns `pass_missing`. An internal path on
the public port returns 404.

## Investigate a call

Use the internal listener over the container network. Supply the operator bearer through a secret
environment or a private client configuration, never in a shared command transcript. In production,
**Ops · AI ledger read** runs the reads in steps 1 to 3 and the budgets door inside the `ai` container,
one page per dispatch, and seals the answer (backend/deploy/README.md, Read the AI ledger). Public
requests use passes; neither internal bearer works as a public pass.

1. Start with the caller's `callId`. Read `GET /internal/v1/calls?callId=<callId>` with the operator
   secret. If `nextBeforeId` is non-null, pass it as `before` on the next request. Match the
   principal only within this protected response; logs intentionally contain neither identifier.
2. Read `GET /internal/v1/calls/<id>` using the service's numeric ID. It reports the pinned tier,
   model, price version, reservation, usage, state and charge. Find the completion log by this ID.
   A live session cut `went_away` says how there: `closed` when its connection closed or dropped,
   `unread` when a write of one message to it did not finish within 2 s, `unanswered` when it
   answered no ping, `quiet` when it sent nothing for `LIVE_QUIET` after its first audio frame. A
   `quiet` line's `late_frames` counts the audio frames and messages that still arrived after the
   cut, until the caller closed or 3 s after the last message. 0 means nothing arrived then: the
   caller had gone, or was still stalled. More means it was still sending, as a stalled phone is and
   as one is that had already given the session up and is bridging. A cut the phone did not expect
   shows only on the phone's side, as a take the service ended with `went_away`.
3. Read `GET /internal/v1/principals/<kind>/<id>` for that principal's budgets, grants, bindings and
   calls. Use `GET /internal/v1/budgets` for the free and background pools and provider fuses.

A storage Issue's `cause` tag says what failed, and what to do:

- `connection`: the database was unreachable or dropped the connection (SQLSTATE class 08). Check
  the database container and its network; the service reconnects by itself.
- `restarting`: the database is shutting down or starting (57P01 to 57P03). Wait; if it lasts,
  read why the database container restarts.
- `saturated`: the database refuses new connections (53300). Find the client holding them in
  `pg_stat_activity` before raising `max_connections`.
- `pool_timeout`: none of the service's pooled connections came free within the acquire timeout.
  The database is slow or every connection is busy; read `pg_stat_activity`.
- `statement_timeout`: one statement ran past the statement timeout (57014). Find it in the database
  log; a missing index or a heavy table is the usual cause.
- `lock_timeout`: a statement waited past the lock timeout (55P03). Find the holder in `pg_locks`;
  a migration or a manual session usually holds it.
- `serialization`, `deadlock`: two transactions collided (40001, 40P01). One is harmless, its
  request answered `accounting_unavailable`; a stream of them is a bug to file.
- `read_only`: the database accepts no writes (25006): `AI_DATABASE_URL` reaches a replica or a
  database in recovery. Point it at the primary.
- `deadline`: a ledger call outlived the service's five-second client deadline. Alone, it means the
  network to the database is stalling. A `ledger.admit` deadline is followed by a `call.withdraw`
  line: `withdrawn` means the admission committed late and its call was released, `none` that it
  did not commit.
- `lock_not_held`: the service lost its writer session or its advisory lock. The maintenance task
  tries to take it again every second; if it stays lost while the database answers, another session
  holds the lock: find it in `pg_locks` under `locktype = 'advisory'`.
- `stale_route`: the tier or model that served a call changed between its count and its admission,
  as when the principal's tier changes during an upload of up to `BODY_DEADLINE`. Now and then is
  expected; a steady stream is a bug to file.
- `invariant`, `row_not_found`: stored rows contradict each other or a row the ledger expected is
  missing. Read the call through the internal door; it needs a fix, not a wait.
- `decode`, `protocol`: the code and the stored rows or the driver disagree, usually a deploy that
  does not match its migrations. It needs a fix, not a wait.
- `configuration`: the database URL or its options are invalid. Fix the deployment's environment.
- `migration`: a migration did not run at start, and the service stays down. Read the start log.
- A five-character SQLSTATE (`42P01` is a missing table, `23505` a broken unique constraint): the
  code disagrees with the schema. It needs a fix, not a wait.
- `other`: an error the driver does not classify. Read the service log at the report's time.

A `ledger.withdraw` Issue means an admission whose ledger write answered `accounting_unavailable`
could not have its call withdrawn either. If that admission had committed, the call holds its
reservation and a place in flight until the next sweep ends it unconsumed, within a minute, and its
call ID is spent; until then, asking again for that call ID answers `accounting_unavailable`.

A `ledger.settle` Issue with code `call_unknown` names, by its `id`, a call whose row was gone when
its settlement was written. A withdrawal deletes only the call its own admission attempt wrote, so
the row was deleted by hand or by a bug. The settling task gave up the call's place and answered a
null charge; if the call had been dispatched, what the provider billed for it is in no budget.
Compare the provider's usage at the report's time and file the bug.

A `sweep.end` Issue other than `assumed` names a call the sweep could not end, by its code and, for
`accounting_unavailable`, its cause; its log line carries the call's numeric `id`. The sweep went on
to the other ownerless calls. A failure of the session itself, as a lost connection, stops the sweep
instead and is reported as `ledger.sweep` with its cause; the calls after it wait for the next
sweep. With `decode`, the row holds a label this build cannot read, as a provider a later build no
longer knows: the call stays open and holds its reservation until a build that reads the label is
deployed, and the sweep then ends it.

A `policy.load` Issue's `cause` names the tier or price rule the configuration broke;
`tiers_unreadable` and `prices_unreadable` have no cause and mean the file is missing or unreadable.

A `request.refused` line counts refusals by code each second. A `busy` count names its `reason`:
`process` when the process's calls, live sessions or held pictures are full, `draining` while it
stops, `arrivals` when one principal brings too many new calls or pictures at once, `waiting` when
too many of its requests wait on one call ID, `bodies` when the process's arriving bytes are spent,
`share` when one principal's arriving bodies hold its share of them, and `answers` when the answers
being read hold `ANSWERS_TOTAL`. A steady `share` or `arrivals` count is one client holding bodies
open; a steady `bodies` count is many principals sending bodies at once, whether a burst of real
traffic or a spread attack. A steady `answers` count is more long answers at once than the process
holds; a call refused that way is refused before admission, writes no call and leaves its call ID
free, so the client's retry of the same call ID is admitted once there is room. Raising
`ANSWERS_TOTAL` means measuring the memory limit again ([Memory limit](#memory-limit)).

A text call's line, or a text refusal line after its count, carries `count_door` when the
provider's counting door did not count it at the first ask: `retried` when a 429 was waited out and
the second answer counted it, and when it fell back to one token a byte of text, `rate_limited`,
`paced`, `deadline` or `unavailable` (spec §8.1). A `busy` or `rate_limited` refusal after the
count and before admission has no line, only the per-second refusal counts, so its `count_door` is
not seen; one refused after admission, for `draining`, has its call's line. A fallback
reserves several times the counted input of text, and a call that fits no budget only under it is
refused as `provider_unavailable` with its `count_door`, never as an exhausted budget. A steady
`rate_limited`
stream means the organization's counting limit is below the service's pace: read it on the
console's rate limits page, then ask for a higher one or lengthen `COUNT_PACE` in the adapter. A
steady `paced` stream means more principals ask for a count at once than the line serves before
their deadlines, 121 places at `COUNT_PACE`, or one principal asks for several at once; shorten
`COUNT_PACE` only as far as that limit allows. A steady `deadline` stream means the provider takes
longer than `COUNT_ROOM` to answer a count.

A refused call has no ledger row. Investigate its bounded refusal code and time window instead.
`subject_exhausted` names the principal's own allowance; `free_day_exhausted` and
`free_month_exhausted` name shared budgets; `funding_required` means the effective tier lacks the
capability. `paused` names an open provider fuse. A positive allowance does not mean a particular
request's reservation fits. A `paused` line names its `ceiling`, `fuse` or `background_hour`. A
background call's refusal line carries `tier: background`: there `subject_exhausted` names the
account's background month and `background_exhausted` the shared background month or day. The
budgets door shows the background hour's trailing spend, what open background calls hold and its
limit.

`reserved` has not been sent. `dispatched` may have reached the provider. `settled` uses measured
usage; `unconsumed` costs zero; `assumed` spends the reservation. A null charge in a streamed answer
means the settlement response window expired, so read the durable call again after storage recovers.
Never send a new call ID merely to retrieve an answer already paid for: use the result route. A
410 result means the in-memory answer expired or was lost; it does not refund or replay the call.

## Correct an assumed call

List `GET /internal/v1/calls?state=assumed&since=<epoch-ms>` and follow all pages. Establish the true
cost from the provider's accounting using the protected provider request ID. Do not infer a refund
from a missing transcript or a disconnected caller.

Send `POST /internal/v1/calls/<id>/correct` with `{"charged":"<exact USD>"}` and the operator
secret. Read the call and its budgets again. The original charge remains visible; only the
difference moves through the original pinned budgets; a call drawn from more than one grant moves
it through its legs in the order they were drawn. Repeating the same correction is safe.
Funding credentials cannot use this route. Do not repair sums with direct SQL.

## Fund, close and reopen

The funding bearer can use only the grant routes. Fund with
`PUT /internal/v1/grants/<reference>` and
`{"accountId":"<opaque id>","plan":"one","period":{"start":<ms>,"end":<ms>}}`.
Keep the funding reference stable on retries. A Fund of a new reference funds its whole period as
sent, beside any other grant of the account. A call draws across the grants in force, the one that
expires soonest first, each giving what it has left, and the allowance shows what they have left
together ([ai-service.md](../../docs/foundation/ai-service.md) §5.5). Read each grant's period, close
and sums with `GET /internal/v1/principals/account/<id>` under the operator secret. `replay` confirms
the account and period the reference was first funded for. `conflict` means the reference was first
funded for another account or period: it funds nothing and needs investigation at the funding
source. An account refused `subject_exhausted` while its allowance shows a positive `remaining` made
a call whose least reservation is more than its grants in force hold together.

Close with `POST .../<reference>/close` and `{"closedAt":<ms>}`; a grant already closed keeps the
earlier instant. Reopen with `POST .../<reference>/reopen`. An unknown reference returns
`not_found`. Closing capacity never moves what an admitted call reserved into another grant; a live
session draws its next slice from the grants in force then, or ends `funding_required` when none is
in force. These routes manage subscription grants; owner grants are created only by verified owner
access under the monthly cap. Grants change only through Fund, Close and Reopen: never edit
`ai_grants` or a grant's budget with SQL.

A grant stored before `0004_grant_requested_start_and_legs.sql` can hold a later start than its paid
period's, and a period refused then as an overlap holds no grant. The paid hours before such a
start, and the refused period, are not in force until the backend's Fund of that period arrives: a
replay of such a grant takes the start sent, and the refused period's Fund answers `ok`. The accounts
service's daily re-check sends each running period's grant again within 24 h. Each Fund that records
such a grant's start answers `replay` and logs `grant.fund` with `recorded_start`. Count the
subscription grants of running periods whose start is still unrecorded, read-only:

```sh
psql "$AI_DATABASE_URL" -c "SELECT count(*) FROM ai_grants WHERE source='subscription' AND requested_start IS NULL AND period_end > (extract(epoch FROM now()) * 1000)::bigint"
```

A count above 0 a day after the backend's deploy is a grant whose Fund has not arrived, or named
another account, another end or a later start and answered `conflict`.

## Change policy or rotate credentials

Change tier limits, model mappings and prices through a reviewed configuration diff. Record the
source and date for every rate and provider count bound, advance the price version when rates
change, run the policy and accounting tests, then build a new image. A price is per token or per
minute as its field states; do not paste a per-million-token price into a per-token field. A changed
limit decides calls and allowance reads, and shows in the budgets and principal doors, from the
restart on. A pool's threshold crossings are judged against it when money next moves on the pool, as
a call is admitted there or settles, and a raised limit reports each crossing again as the pool
reaches it. A budget whose period has ended keeps the limit it last admitted a call under. A lowered
limit refunds nothing: a budget left above it refuses new calls as exhausted, and the calls it
admitted still settle. A grant keeps the amount it was funded with.

Rotate a pass key by pinning the new public key before the issuer signs under it. Keep the old
public key through its last pass's expiry, then remove it. Production rejects `test-` key IDs and
every published test-key fingerprint. Treat every production private signing key as spending access.

The reader secret opens `GET /internal/v1/budgets` and no other route: the shared budgets of every
period the ledger keeps, the provider fuses and the background hour, never a principal, a grant or a
call. Every other route treats it as a wrong secret; the internal doors answer `401` `pass_signature`. Rotate it in
the repository secret `AI_READER_SECRET`, then run Deploy to VPS: the deploy writes the new value
into the host's `.env`, and compose recreates each container that reads it. The door accepts one
reader secret at a time, so a read sent with the old value is refused until its sender holds the
new one; a refused read writes no log line. Empty the repository secret and deploy to revoke it: the
door then opens to the operator secret alone.

Rotate a provider key only in this service's secrets, then restart on the reviewed configuration.
An empty provider key leaves its capability unavailable. Transcription has no second provider:
while OpenAI is down or its fuse is open, transcription is unavailable. Changing the carry key makes
earlier carry unreadable; callers' visible message parts remain usable, subject to the provider
accepting rebuilt history.

## Roll back

The migrator refuses to start a binary when the database holds a migration the binary does not
carry: it reports `ledger.connect` and exits with `database_unavailable`. Once
`0005_threshold_limits.sql` has run, an image built before it does not start, so the
oldest image a rollback can return to is the one that added that migration. Roll back to that image or a
later one, and never loosen the migrator or delete a row from `_sqlx_migrations` to start an
older image.

## Shutdown, recovery and acceptance

SIGTERM closes admission, cuts live sessions through their normal accounting close and waits for
each to send its last message, and allows text calls to finish for `DRAIN`. Existing result reads remain available during the drain. Container stop
grace must exceed `DRAIN`; CI checks that relationship. A forced kill loses memory-only results and
leaves the next startup sweep to settle abandoned calls conservatively.

When PostgreSQL is unavailable, new work fails closed. Existing provider reads continue, and their
accounting owners retry settlement. Losing the advisory-lock session disables mutations until
ownership is restored. A second process cannot serve while another holds that lock. Restore the
AI database independently using its own backup; no product database join is needed.

Text and live transcription have each been compared with a real provider bill
([the spec's §8.2](../../docs/foundation/ai-service.md) states the transcription rule). Before
admitting people beyond the owner, complete the roadmap's remaining acceptance gates: production
health, isolation, logs and Sentry, and delivery of the owner's critical alerts. Local
simulated-provider tests establish no claim about a bill or production alert delivery.

Configure alerts for `budget.threshold`, `background.hour`, `provider.fuse`, assumed accounting,
reservation excess, owner funding refusal, provider credential refusal, `provider.text`
`answer_bound`, `tool_depth`, `tool_id_length` and `tool_name`, and `provider.failing`.
`answer_bound` is an answer that passed a bound its `max_tokens` sets: a degenerate answer, such as
a run of whitespace, or a bound that needs measuring again ([Memory limit](#memory-limit)). The tool
codes are an answer holding a tool call the next request would refuse: an input nested deeper than
58 levels, an id empty or over 128 bytes, or a name outside `^[A-Za-z0-9_-]{1,64}$`; the caller
gets `provider_failed` and runs none of that answer's calls. Each settles from the usage the provider
stated and does not count toward `provider.failing`.
The last reports when, of the calls to one provider that ended in the last five minutes, at least
five ended and at least half of them ended `provider_unavailable` or `provider_failed`; it reports
again at most once every five minutes while that lasts. Its line counts `failed` and `calls`. The
terminal lines of that provider's calls say what failed in `http_status` and `failure_kind`: a 429
or 529 is the provider busy, another 5xx, a failed connection or a timeout is the provider down or
unreachable, and a protocol or provider error is a stream the provider broke. `background.hour`
reports at most once an hour while background work
meets its hourly ceiling. Database errors use static `ledger.*` operations and are reported at most
once per operation per minute. Test each with harmless controlled fixtures and confirm delivery
with the owner. Never include a prompt, pass, principal ID or provider key in
the acceptance record.

## Memory limit

Production runs the container under `mem_limit: 1280m` (`backend/deploy/docker-compose.yml`). The
service holds four bounded sets of bytes: bodies still arriving (`ARRIVING_BYTES`, at most
`ARRIVING_SHARE` a principal), lingering results (`LINGER_TOTAL`), held pictures (`PICTURES_TOTAL`)
and the answers being read (`ANSWERS_TOTAL`). A text call's answer has two bounds, set by the
`max_tokens` it is sent with. Its stream is read up to `max_tokens` × `ANSWER_BYTES_PER_TOKEN` +
`ANSWER_BYTES_BASE` bytes and never more than `MAX_PROVIDER_RESPONSE`; it passes through and most of
it is framing. What the service keeps of it — the text, reasoning and tool input, a tool's input
counted also by the parsed form it becomes, 64 bytes for each `[`, `{`, `,` and `:` outside a string
— is held to `max_tokens` × `ANSWER_CONTENT_BYTES_PER_TOKEN` + `ANSWER_CONTENT_BASE`: 528,384 bytes
at the highest `output_ceiling`, 16,000 tokens, and 80,384 at the anonymous tier's 2,000. The call
reserves that kept bound out of `ANSWERS_TOTAL` before it is admitted and gives it back once its
answer is in its lingering result or the call fails, so 24 MiB holds `CALLS_IN_FLIGHT_MAX` answers
at 2,000 tokens or 47 at 16,000. A call the total cannot hold is refused `busy` with reason
`answers` before admission and writes no call.

`tests/operations/memory_probe.py` drives a release build to every bound at once and reports its
peak resident size (`VmHWM`). It reads the bounds from the source, so it measures the tree it runs
in. It uploads pictures of just under `MAX_PICTURE` until `PICTURES_TOTAL` is full (136 from 34
principals), takes one answer at its kept bound from each of 171 principals so the lingering
results fill `LINGER_TOTAL`, holds answers at their kept bound in flight until `ANSWERS_TOTAL` is
full (47 at 16,000 tokens and one at 9,856) and sees the next one refused, holds 16 bodies of
`MAX_TEXT_BODY` one byte short of their end and sees a seventeenth refused, then lets the answers
end at once. Its stub provider fills each answer with plain text in 32 KiB deltas up to its kept
bound. From `services/ai`:

```sh
python3 tests/operations/memory_probe.py --docker 3
```

builds the runtime image from the `Dockerfile`, adds Python and PostgreSQL to a copy of it, and runs
the probe three times on Linux. On a Linux machine with a disposable cluster,
`AI_TEST_DATABASE_URL=… python3 tests/operations/memory_probe.py --binary <release build>` runs it
once.

On 2026-12-05, in Docker Desktop's Linux on Apple silicon (linux/arm64, Debian trixie, glibc 2.41),
the probe peaked at 799, 814 and 817 MiB with `ANSWERS_TOTAL` at 24 MiB; the limit stands 57% above
the highest peak. The pictures held 347 to 360 MiB, the lingering results 255 to 267 MiB more, the
48 answers in flight 21 to 31 MiB, the bodies 149 to 166 MiB and the answers ending at once 5 to 15
MiB. The adapter keeps one copy of an answer while it streams, seals the carry from it and moves its
text into the finished message, and the `ended` event is written once from that message, only while
its result is still held. A lingering result holds its answer three times: its deltas, and its
`ended` event's text and sealed carry. The probe's 32 KiB deltas each hold about what
`LINGER_TOTAL` counts of them; a provider sends a token or a few a delta, and such an event holds
about twice what it counts (its 48-byte place among its result's events and its smallest
allocation, against its text and 32 bytes), so lingering results of real answers may hold up to
about twice `LINGER_TOTAL`, unmeasured. The load held no live session; up to `LIVE_SESSIONS_MAX` of
them come on top of it, unmeasured. An amd64 host was not measured.

`backend/test/deploy/ai_infrastructure_test.py` holds the limit, these bounds, `LINGER_PER_PRINCIPAL`,
`CALLS_IN_FLIGHT_MAX`, `LIVE_SESSIONS_MAX`, `MAX_PROVIDER_RESPONSE`, `ANSWER_BYTES_PER_TOKEN`,
`ANSWER_BYTES_BASE`, `ANSWER_CONTENT_BYTES_PER_TOKEN`, `ANSWER_CONTENT_BASE` and each tier's
`output_ceiling` at the values the limit was measured with, and fails when one of them changes, for
the limit to be measured again with the probe.

At the limit the kernel kills the process as `kill -9` would, and Docker starts it again under
`restart: unless-stopped`. No drain runs, so it ends as a forced kill does, not as a restart
([spec §11](../../docs/foundation/ai-service.md#11-when-something-is-down)). Every caller's connection
drops, and until the new process answers, Caddy answers the public AI routes with 502. Live sessions
are cut. Lingering answers and held pictures are lost, so a caller asking for its `callId` again is
answered `result_gone`. The new process's startup sweep settles each call that was in flight: one
not yet sent to its provider ends `unconsumed` and costs nothing; one already sent ends `assumed`
and costs its reservation, to be corrected as in [Correct an assumed call](#correct-an-assumed-call).

To see it:

- **The sweep.** The restarted process logs one `sweep.end` line for each call it settled, with its
  outcome, and each `assumed` one reaches Sentry under `sweep.end`. The killed process reports
  nothing.
- **The restart count.** `docker inspect --format '{{.RestartCount}} {{.State.StartedAt}}' "$(docker
  compose ps -q ai)"` counts the restarts. `State.OOMKilled` reads `true` only until Docker has
  started the container again.
- **The kill itself.** `docker events --filter event=oom` reports each kill as it happens, and the
  kernel log holds `Memory cgroup out of memory: Killed process <pid> (windmill-ai)`.
- **How close it runs.** The Ops · VPS disk workflow (`ops-disk.yml`, mode `report`) prints each
  container's memory against its limit.
