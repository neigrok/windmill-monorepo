# Windmill analytics service

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
definitions (`D-n`), invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and roadmap
nodes can cite them.

## §0 Status and scope

**Status:** Approved by the owner on 2026-12-08 and being built. It runs in production while its database's
password is set, holding its lock and checking in to Sentry. It reads the AI service (§3.1) and, while its reader's
password and the owner's time zone are set, the backend's database (§3.2). It judges the rules of `config/rules.toml`,
which ships the eight rules of §5.3, and sends their alerts to the owner while its three Telegram values are set, which
the deploy passes from the repository's secrets (§10.2). While the owner's time zone is set it makes the daily report
(§7) and sends it the same way. The build order and its
owner gates are the roadmap tree **Analytics service · business reports and alerts**
(`t_2d20dd6eb45e8c76`). Until it is built, the services that hold business state report it
themselves: the AI service sends its shared pools' threshold crossings to Sentry
([AI service](ai-service.md) §5.7, R-2).

**Scope:** One service watches Windmill's business parameters. It reads the other services, keeps a
history of what it read, raises an alert when a business rule says something needs the owner, and
sends the owner a periodic report. Its first and only sink is a Telegram bot. Example: the free AI
pools that every free person and anonymous phone shares are about to run out before they reset.

**Out of scope (R-2):**

- Infrastructure: whether a process, a database, a provider, a delivery pipeline or the server is up,
  error rates, technical failures, logs and Sentry. Each service reports its own failures to Sentry
  (AGENTS.md, Observability), this one included (§11). Alerts on them, and the outside watch over the
  host, belong to infrastructure (the dogfood node `observability-noise-ai-unavailable-and-pull-503`).
- Product analytics: what people did, explored by event and funnel, stays in Amplitude through
  `POST /v1/events`.
- Acting on what it sees. It changes no other service's state (P-4).
- Anything about one person. An operator who needs one principal's ledger reads it through the AI
  service's operator door (the `Ops · AI ledger read` workflow).

## §1 Principles

- **P-1 At the edge.** The service depends on every source it reads; nothing depends on it. No
  product, service or client knows its address, holds a credential for it or calls it. Removing it
  changes no other service's behaviour.
- **P-2 The edge pays for the coupling.** A source owes it a read-only way in (§3) and nothing more:
  a source never learns a rule, a threshold or a report. When a source changes what it publishes, the
  analytics service's CI fails in the same pull request (§10.3), and that pull request changes the
  reader too.
- **P-3 Derived state from the deriving domain, stored facts from the database.** A value that a
  service computes from its own rules, such as a pool's limit in force or a fuse, is read through that
  service's door, so the alert and the enforcer never disagree. A fact that is only stored, such as
  when an account was created, is read from the database.
- **P-4 Read, never write.** The service holds no credential that can change another service's state.
- **P-5 Numbers, not people.** What it reads, keeps, logs and sends is counts, amounts, times and
  labels from closed sets. No credential it holds can read a Windmill person's identity or content.
- **P-6 Business parameters only.** (R-2.)

## §2 Vocabulary

- **D-1 Source.** A system the service reads: `ai` (the AI service's budgets door) and `backend` (the
  backend's database). §3 lists what each gives.
- **D-2 Reading.** One read of one source at one instant: the samples it produced, or the cause it
  failed.
- **D-3 Metric.** A named quantity with a unit (`nano_usd`, `count`, `flag`, `ms`) and an optional
  subject from a closed set, such as the pool `free_day` or the provider `anthropic`.
- **D-4 Sample.** One value of one metric for one subject at one instant: the instant of the reading that
  produced it, except a closed day's count, which stands at the instant its day closed in the owner's time
  zone. Rules and the report window day counts by that instant. Values are 64-bit integers.
- **D-5 Rule.** A typed check over recent samples (§5), with its numbers taken from the rules file. It
  answers `firing` with a severity and the facts behind it, `clear`, or `unknown` when it cannot tell.
- **D-6 Alert.** One occurrence of one rule firing for one subject, from the moment it fires until it
  resolves (§6).
- **D-7 Severity.** `critical` or `warning` (§6.1). Anything less goes in the report, not an alert.
- **D-8 Report.** A summary of one period, such as yesterday, built from samples and sent once (§7).
- **D-9 Sink.** Where alerts and reports go. Telegram is the only one (R-1).
- **D-10 Stale.** A source the service has not read successfully for longer than its bound,
  `STALE_AFTER` (§5.2).

## §3 Sources

| Source | Read through | Credential | Read every |
|---|---|---|---|
| `ai` | `GET /internal/v1/budgets` on the AI service's internal listener (`ai:8085`) | the bearer secret `AI_READER_SECRET`, accepted on that route alone | `AI_READ_EVERY` |
| `backend` | functions in the schema `analytics_reader` of the `windmill` database | a new role, `windmill_analytics_reader`, that may only call them | `BACKEND_READ_EVERY` |

A source is read as soon as the process takes the lock, then every `AI_READ_EVERY` or `BACKEND_READ_EVERY`
while it holds it.

### §3.1 The AI service

The budgets door lists the shared budgets (`free_day`, `free_month`, `background_day`,
`background_month`) with each one's period, `limit`, `spent` and `held`; each provider's fuse with its
`spent`, `limit` and `paused`; and the background hour. The shape is the `shared` example in
`packages/api-contract/ai/wire/fixtures.json`, which the AI service checks itself against. Money is an
exact decimal USD string with at most nine fractional digits; the adapter parses it into nano-USD with
no floating point and refuses any other form.

The door lists every period's rows that the ledger keeps, not only the current one's. For each kind,
the adapter takes the one row whose period contains the instant of the read. Two such rows of one kind
leave that kind unread for the reading, with the cause `ambiguous_budget`, since the wire names no pool
beyond its kind: the reading is `partial`, and the other kinds, the fuses and the background hour are
kept. A pool renamed mid-period therefore reads as ambiguous until its period ends, and the analytics
service's CI refuses an AI policy that gives one kind of shared pool two names. A kind with no such row
has not been drawn on in its current period: it reads as nothing spent or held and no limit known, and
no rule fires on it. The background hour's use is its `spent` plus its `held`, as the AI service judges
it. An answer with a fuse missing or repeated, or a period that does not start before it ends, fails
the reading as `decode`.

The `limit` is the limit in force (ai-service.md §5.1), and the period's `end` is when the pool resets.
The analytics service computes neither (P-3).

The door opens to two secrets. The operator secret also opens a principal's ledger and corrects a
call's charge, so this service never holds it. The reader secret, `AI_READER_SECRET`, the AI service's
third beside funding and operating, opens `GET /internal/v1/budgets` alone: only that door's own
credential reads it, and only on that route, so every route that asks for a credential refuses it, a
later one included; the AI service's tests probe each route mounted today (INV-2, INV-3;
[AI service](ai-service.md) §6.5). The `shared` example holds a budget row from a past period
beside the current one of its kind, so the adapter's choice of row is checked in CI.

### §3.2 The backend's database

The service reads the backend's database only by calling functions, so the credential it holds can
never return a row of a table:

- **`windmill_analytics_definer`**, a role that cannot log in, holds `SELECT` on a listed set of
  columns and owns the functions.
- **The functions** live in the schema `analytics_reader`. Each is written in PL/pgSQL, is
  `SECURITY DEFINER` with a fixed `search_path`, waits at most `READER_LOCK_TIMEOUT` for a lock whatever
  its caller set, runs in the owner's time zone (`ANALYTICS_TIME_ZONE`, fixed when the reader is
  provisioned), and returns only counts. `EXECUTE` is revoked from `PUBLIC`.
- **`windmill_analytics_reader`**, the role the service logs in as, may connect to `windmill`, use the
  schema and execute the functions, and nothing else. Its HBA block admits it to `windmill` alone.
  `TEMPORARY` on `windmill` is revoked from `PUBLIC`, so it cannot create even a temporary table; the
  backend's own role owns the database and keeps it. In `windmill`, `PUBLIC` also loses the advisory
  lock functions, where the backend takes its own locks, and the functions that write a large object.
  Its being read-only rests on these privileges, not on `default_transaction_read_only`, which a session
  can turn off.
- **Its limits.** A connection limit of 2, and sessions that start with a `statement_timeout` of
  `READER_STATEMENT_TIMEOUT`, a `lock_timeout` of `READER_LOCK_TIMEOUT` and an
  `idle_in_transaction_session_timeout` of `READER_IDLE_TIMEOUT`. A session may change its own
  defaults, so a reader that holds a transaction open can still keep a backend migration waiting on its
  table; only the functions' lock wait holds whatever the session sets.

The functions, each returning a `bigint` count, `events_counted` and `feedback_kept` one row of a name and its count for
each name they find:

| Function | Counts |
|---|---|
| `accounts_created(day date)` | accounts created on `day` |
| `accounts_active(day date, event_names text[])` | accounts that recorded an event named in `event_names` on `day`, each once |
| `events_cursor(before_at timestamptz)` | the highest `id` of an event a client recorded before the minute `before_at` falls in, or 0; the server's own events, those with a `server_key`, are passed by |
| `events_counted(after_id bigint, through_id bigint, event_names text[])` | for each name in `event_names`, the events of that name with an `id` past `after_id` and through `through_id`, in one scan |
| `one_paying()` | accounts whose production access holds now |
| `one_periods_started(day date)`, `one_periods_refunded(day date)` | paid periods started, or refunded, on `day` |
| `feedback_kept(day date)` | feedback kept on `day`, by what its context says it is: `roadmap-report`, `coach-answer` or `other` |

A `day` runs from one midnight to the next in the owner's time zone. The functions are cut no finer
than they must be, so that no difference of two calls places an account's moment within less than a
day: an account is counted only by the day, and an event's time is told only to the minute, with its
name and never its account. Small counts are given exactly; the owner needs them.

The first columns the definer may read:

| Table | Columns | For |
|---|---|---|
| `users` | `created_at` | accounts created |
| `events` | `id`, `ts`, `name`, `user_id`, `server_key` | active accounts, counted steps and the cursor |
| `account_entitlements` | `production_access_until` | accounts paying in production |
| `period_grants` | `period_start_ms`, `refunded_at_ms` | paid periods started and refunded |
| `feedback` | `ts`, `context` | reports of roadmaps and of Coach's answers, and other feedback |

`events.user_id` is read only inside a function that counts distinct accounts, so no id ever leaves
the database. A feedback's context may name a person's page, so `feedback_kept` answers with its three names alone,
the same as the accounts service's `accounts.feedback` line; no other place decides what a report is.

The functions are the analytics service's, kept with its deployment, never in the accounts service's migrations.
PostgreSQL tracks no dependency from a PL/pgSQL body to a column, so no backend migration fails because
of them; a view would make a migration that drops its column fail. A migration that drops or renames a
column a function reads breaks that function: CI fails first (§10.3), and in production every backend
reading fails and the source goes stale (§5.2) while the backend runs on. A column dropped and added again
is a new column without the definer's grant, so its function fails until `analytics-db` runs again, as it
does on every deploy once the server answers. Provisioning passes by the catalog row a dropped column leaves
behind, and replaces each function in place, keeping its identity, so it can run beside a reading.

Two reads come from `events`:

- **Counted steps** (`events.counted`). The service counts events by `id` past its stored cursor, so a
  count it has recorded never changes when the backend later deletes rows for retention
  (`WINDMILL_EVENTS_RETENTION_DAYS`) or an account's erasure. `ts` is set when the inserting
  transaction starts, so the cursor moves only past client events older than `CURSOR_LAG`, which
  assumes every transaction that inserts a client's events commits within it; the event intake's
  inserts are single short statements. The server records its own events, some late in a long
  transaction that gives them its start as their time, so the cursor passes them by and never moves
  past a client's event on their account. The cursor moves by whole minutes, at most `EVENT_STEP_MAX`
  ids a reading, so a backlog drains over several readings, each one scan. The first reading places it
  and counts nothing. It never moves back: a reading at an earlier instant, after the clock moved back
  or from a second process in the moment both count themselves holders (INV-8), leaves it where it
  stands. A step is kept only while the cursor still stands where the step began, so no event is
  counted twice.
- **Active accounts** (`accounts.active`). Distinct accounts cannot be added up across cursor steps
  without keeping ids, so each closed day is counted once, by one function.

**A restore.** When the backend holds no client event as high as the cursor, its database was restored
from a dump taken before the cursor passed them: the reading places the cursor again where a first
reading would, and counts nothing. The restore procedure (`deploy/README.md`) runs `analytics-db`,
then starts the service and waits for its first backend reading before the server, so nothing recorded
after the restore is lost.

**Closed days.** A reading asks for the `DAYS_BACK` days before the owner's today, as Postgres decides
them in the owner's zone, each with the instant it closed. It counts each day not counted yet once
`DAY_SETTLE` has passed since that instant, so a sign-up still committing at midnight and a paid period
the subscription feed brings late are in the day's count, and the day is counted before `REPORT_AT`. A
day is counted whole by one reading and kept once: `accounts.created`, `accounts.active` by product,
`one.periods_started`, `one.periods_refunded`, and `feedback.kept` by what it is.

**The allowlist.** The service counts only the client event names on its allowlist,
`analytics_domain::Event`: a name that records a change a person made, or a question they put to a
Coach, once the change is written. Each belongs to one product and is the subject of `events.counted`;
`accounts.active` counts an account in a product when it recorded one of that product's names on the
day.

| Name | Product | Records |
|---|---|---|
| `birth` | roadmap | a roadmap planted |
| `roadmap_board_complete` | roadmap | a step marked done |
| `roadmap_board_edit` | roadmap | a step's edit saved |
| `roadmap_coach_turn` | roadmap | a turn asked of the roadmap Coach |
| `journal_line_saved` | journal | a page with text saved |
| `journal_talk_started` | journal | a Talk take begun |
| `gym_session_started` | gym | a workout started |
| `gym_set_logged` | gym | a set logged |
| `gym_session_finished` | gym | a workout finished |
| `gym_routine_saved` | gym | a routine created or updated |
| `gym_bodyweight_saved` | gym | a weigh-in saved |
| `gym_ask_started` | gym | a question put to the gym Coach |

Left out: opening, viewing and navigating; onboarding, signing in and out, the subscription offer,
sync, storage and the app's lifecycle; a name that also records an opening, a cancel or a failure,
which a count by name cannot tell from a save (`roadmap_step_edit`, `roadmap_board_create`,
`roadmap_board_delete`, `gym_setup_step`, `gym_workout_adjusted`, `gym_hidden_workout`, `roadmap_write`,
`roadmap_plant`); a second event for a change another name counts (`gym_activity_set_logged`,
`gym_ask_outcome`, `journal_talk_ended`, `journal_talk_undone`); and the events the server records
itself. A write that records no allowlisted name is not counted: the web journal's, a weigh-in on iOS and
the web (recorded as `gym_action`), a routine saved on the web, and every write through MCP.

### §3.3 Which source is the authority

- **Who is paying** is read from the backend: its copy of the subscription feed. `one.paying` counts
  accounts with production access; it is not `Entitlements::hasWindmillOne`, which also answers for
  owners and for any account a sandbox subscription entitles.
- **The AI money** is read from the AI service, the only AI ledger.
- **What people paid** (price and currency) is held only by the subscription service. No report shows
  revenue until the paid line opens; then a reader of the subscription feed is added, with a token the
  subscription service grants for `GET /internal/v1/feed` alone, on the `internal-doors` network.

## §4 Samples

Each reading writes in one transaction, and only while the lock taken when it began is still held at its
commit; a reading begun under a lock since lost is dropped:

- its samples, at the instant the read began;
- from the backend, each closed day it counted, under that day and once (a day already counted keeps its
  first count), standing at the instant that day closed in the owner's time zone, as Postgres decided it
  on the reader's session;
- and its step over events, with the cursor's move, only while the cursor still stands where the step
  began (§3.2).

Each source keeps when it was last read whole or in part, and when it last failed and why. Money is a
nonnegative integer number of nano-USD, as in the AI service. A projection computes in 128-bit
integers. Metric names and their subjects are enums in the domain, so a rule or a report cannot name
one that does not exist.

The first metrics, each read from one source:

| Metric | Subject | Unit | Source |
|---|---|---|---|
| `ai.pool.spent`, `ai.pool.held`, `ai.pool.limit` | `free_day`, `free_month`, `background_day`, `background_month` | nano-USD | `ai` |
| `ai.pool.resets_at` | the same | ms | `ai` |
| `ai.fuse.paused` | `anthropic`, `openai` | flag | `ai` |
| `ai.fuse.spent` | the same | nano-USD | `ai` |
| `ai.background_hour.used` | none | nano-USD | `ai` |
| `accounts.created` | none | count a day | `backend` |
| `accounts.active` | the product: `roadmap`, `journal`, `gym` | count a day | `backend` |
| `events.counted` | event name from the allowlist | count | `backend` |
| `one.paying` | none | count | `backend` |
| `one.periods_started`, `one.periods_refunded` | none | count a day | `backend` |
| `feedback.kept` | what it is: `roadmap-report`, `coach-answer`, `other` | count a day | `backend` |

Raw samples are kept for `SAMPLE_RETENTION`, counted in whole UTC days. Once a UTC day has ended `DAILY_SETTLE`
ago, its samples become one daily row for each metric and subject: the sum of the day's `events.counted` steps, and the
last value of every other metric. Daily rows, and each closed day's count, are kept for as long as the service runs, so
a report can compare against last month. Retention runs as the lock is taken and every `RETAIN_EVERY` after, in one
transaction on a session of its own, kept only while the lock taken when it began is still held at its commit. A pass
makes the daily rows of at most `SAMPLE_RETENTION`'s days, oldest first, then deletes the samples of the oldest UTC day
that ended by the start of the UTC day `SAMPLE_RETENTION` ago, one day a pass, so a backlog drains a day an hour.

## §5 Rules

### §5.1 Rule kinds

A rule kind is code in the domain, a pure function of the samples it reads and `now`, tested by
table-driven vectors. A rule is one kind with its subject, numbers and severities, from
`config/rules.toml`. The file is parsed strictly at start: an unknown field, kind, metric or subject, a
field its kind does not take, a value a field cannot take, a kind on a metric it cannot watch, or an id
an earlier rule holds stops the service, reported to Sentry as `config.load` with the rule's index, its
id once it parsed, a field by the loader's own name for it and a key it does not know by its line, each
on the line and as a tag, never a key or value written in the file. A sample kept of a metric or subject
this build no longer knows is in no rule's history.

A rule names one metric and a subject of it, or `each`, which watches every subject of the metric
through an alert of its own. A `level` or `runway` rule names its pool by `ai.pool.spent` and reads the
pool's `spent`, `held`, `limit` and `resets_at` itself. A `flag` watches a metric whose unit is flag. A
`count` watches a metric whose unit is count, except `one.paying`, which counts accounts at an instant
and is summed by no window.

| Kind | Fires when | Clears when |
|---|---|---|
| `level` | a pool's `spent + held` reaches a share of its limit, the share the AI service's own thresholds judge; one rule may hold a warning share and a critical share | it falls `LEVEL_MARGIN` below the lowest share for `CLEAR_AFTER` evaluations, or its period resets |
| `runway` | at the rate `spent` grew over its window, the pool reaches its limit at least its lead before the period resets | the projection no longer holds for `CLEAR_AFTER` evaluations, or the period resets |
| `flag` | a flag has held for at least its duration, less `FLAG_TOLERANCE` | the flag is down for `CLEAR_AFTER` readings in a row (R-10) |
| `count` | a counted metric over a window reaches a number | the window no longer holds it |

`held` moves with every call in flight, so a `runway` projects from `spent` alone. It projects only
from samples inside the current period that cover at least half its window, with no gap longer than
a tenth of its window. Otherwise it answers `unknown`, as it does when a `spent` in its window is
negative or the projection is too large to compute. Its window is at least ten readings at
`AI_READ_EVERY`, since the gap rule could not pass with fewer. A pool's reset is the period end its
source gave, never a midnight the service computes. The catalog of §5.3 holds no `runway` now (R-9).

- **Clearing counts readings.** An open `level` alert keeps its severity while `spent + held` lies
  above that share less `LEVEL_MARGIN`. After `CLEAR_AFTER` readings in a row at least `LEVEL_MARGIN`
  below it, critical falls to warning; after `CLEAR_AFTER` in a row at least `LEVEL_MARGIN` below the
  lowest share, it resolves. An open `runway` alert resolves after `CLEAR_AFTER` readings in a row that
  do not project. An open `flag` alert resolves after `CLEAR_AFTER` readings in a row with the flag down,
  and a reading with it up again starts that count over, so a flag flickering at its edge holds one alert
  (R-10). A reading judged again, after a restart or a failed read, counts once, and `unknown` neither
  counts nor restarts the count.
- **A reset resolves.** A pool's period has reset when a reading's instant is at or past the
  `resets_at` the alert last fired with; a `level` or `runway` alert of that period resolves at once. A
  pool whose reading carries no `limit` is not drawn on in its period, and its rules are clear.
- **A flag** has held from the first sample of its run of samples at 1 to the latest reading; a gap in
  the samples is not a fall. It has held for its duration once that span is at least the duration less
  `FLAG_TOLERANCE`, half a reading of the AI source, whose flags alone exist: the wall clock stamps each
  reading, so two readings a period apart may fall a millisecond short of it. A flag of 1 min holds at
  its second reading up, never at one alone.
- **A count** sums the samples whose instant lies inside its window: a step of events at the reading
  that counted it, and a closed day's count at the instant the day closed in the owner's time zone, so
  days a reading counts late never share one window (§12). A closed day's count is first read by the first
  backend reading `DAY_SETTLE` after its day closed, so a `count` of `accounts.created`, `accounts.active`,
  `one.periods_started`, `one.periods_refunded` or `feedback.kept` takes only a window longer than `DAY_COUNT_LAG`: a
  window no longer could pass before any reading holds the day.

### §5.2 Stale sources

A source is stale once no reading has succeeded for `STALE_AFTER`. Every rule that reads it answers
`unknown`, which neither opens nor resolves an alert, and the failed readings are reported to Sentry
as `source.read` with their cause (§11), where infrastructure hears them (R-2, R-8). The daily report
names each source that was stale and for how long (INV-6). No Telegram alert is sent for it.

### §5.3 The first catalog

The owner chose the first five rules (R-4, R-9); the three on `feedback.kept` came with the closing of a reported
roadmap ([roadmap-service.md](roadmap-service.md) §8.5). Each rule is an entry in `config/rules.toml`:

| Id | Kind | Subject | Severity | Why the owner needs it |
|---|---|---|---|---|
| `ai.free_day.level` | `level` | `free_day` | warning 80%, critical 95% | when it runs out, every free person and anonymous phone is refused AI until 00:00 UTC |
| `ai.free_month.level` | `level` | `free_month` | warning 80%, critical 95% | the same until the month ends |
| `ai.background_month.level` | `level` | `background_month` | warning 95% | Echoes stops deriving until the month ends; nobody waits on it |
| `ai.fuse.open` | `flag`, 1 min | each provider | critical | the hourly spending cap is reached: every call to that provider is refused as paused until its hour's spend falls |
| `one.refund` | `count`, 1 a day | none | warning | money was taken back |
| `feedback.roadmap_report` | `count`, 1 a day | `roadmap-report` | warning | somebody reported a public roadmap, and a person has to look at it |
| `feedback.coach_answer` | `count`, 1 a day | `coach-answer` | warning | somebody reported an answer of Coach's, and a person has to read it |
| `feedback.other` | `count`, 1 a day | `other` | warning | somebody wrote to us, and a person has to read it |

No rule warns that a pool will run out before it reaches a share of its limit: a runway waits until real
traffic can tune it (R-9). The background day and the background hour refuse work by design and alert
nothing; the report shows them. A paid period's grant waiting to reach the AI service is a delivery
pipeline the backend already reports to Sentry (`subscription.grant.deliver`), so it is not in the
catalog.

## §6 Alerts

### §6.1 Life of an alert

- **INV-7.** At most one alert is open for a rule and a subject.
- An alert opens when its rule fires, at the severity it fires with. It is `open`, then perhaps
  `acknowledged` while an acknowledgement covers its severity, then `resolved`. A resolved alert stays
  resolved; the rule firing again opens a new one.
- **Severity holds.** An alert's severity rises at once and falls only as a rule clears: after
  `LEVEL_MARGIN` and `CLEAR_AFTER` below the higher share. A value hovering at a share's edge keeps the
  higher severity.
- **Escalation.** An alert records the highest severity it has sent. A rise above it is sent again as a
  new message, even if the alert was acknowledged at the lower severity: an acknowledgement covers the
  severity it was given at. A fall edits the message and sends nothing new, and so does a rise back to a
  severity already sent; for a `critical`, repetition restarts from that edit.
- **Repetition (R-5).** A `critical` alert that is not acknowledged is sent again every `REPEAT_EVERY`
  with the latest reading, until it is acknowledged or resolves. A `warning` is sent once.
- **Acknowledgement.** The Acknowledge button on an alert's message (§8) marks it acknowledged at the
  severity that message last showed, which the service keeps for every message it sent with the button;
  on the alert's current message, at the lower of that and the alert's severity now, since an edit down
  the service could not record may already show less. That covers the severity and the ones below. A rise the owner was not shown leaves the alert open: it is
  sent as new and repeats (R-5), and a press on the older message acknowledges only what it showed. A press
  on a message the service holds no severity for, for an alert it does not hold, on a resolved alert, or
  covered by an earlier acknowledgement changes nothing. An acknowledgement stops repetition and changes
  nothing else; the alert still resolves on its own.
- **A retired rule.** An open alert whose rule the file no longer holds, or whose rule no longer watches its
  kind, metric or subject, resolves as the lock is taken and at its source's next reading, and its
  resolution is sent like any other. An alert of a metric or subject this build no longer knows is
  watched by no rule and resolves as the lock is taken, its messages naming it `unknown`. A stored alert
  the service cannot read at all is left out of every load, and a press on its message is `unknown_alert`.
- **Resolution.** When its rule clears (§5.1), the alert resolves: its message is edited to say so, and
  one quiet message says it resolved and the highest severity it reached.
- `unknown` holds the alert as it is.

### §6.2 Delivery

The service does not queue messages. Each alert records the state and highest severity last sent to the
sink and when it is next due to repeat. A sender compares what each alert is with what was last sent
and sends one message for the difference. While Telegram cannot be reached, changes collapse: an alert
that opened and resolved meanwhile is sent once, as resolved, saying the highest severity it reached.

- **INV-5.** Every alert's latest state reaches the sink at least once. A change is committed before it
  is sent, and the sender retries until the sink takes it. A crash between the sink taking a message
  and the service recording it sends that message again: a message may arrive twice.
- **One sender.** One loop sends, so no two sends race on an alert. A pass tells a chat read as not yet told
  that the service writes to it, ahead of any alert (§8), and reads every alert not yet sent as resolved, oldest
  change first, and gives the sink one message for each alert's difference: a new
  message, an escalation, a repetition, an edit of the message last sent, or a resolution, which edits that
  message and sends one quiet message. Then it sends each report's parts the sink has not taken (§7). A pass
  begins when a reading changed an alert, when an acknowledgement was taken, when a report was made, when a
  write of any of them was cut off and may have landed, at the earliest
  repetition owed while the sink is configured or end of a backoff, and at least once a minute. An instant
  already past is never waited for, and the backoff of an alert no longer owed anything is dropped. The
  door on its lines is the one that woke it.
- **What a refusal stops.** A refusal of one message, any refusal but those below (`too_long`, `parse` and
  `chat_not_found` among them), backs off that alert, the connected message or that report, alone, and the pass
  goes on to the next. A failure of
  the sink itself (`timeout`, `connect`, `decode`, `blocked`, `status_401`, `status_403`, `status_429` or a
  `5xx`) ends the pass and backs off every send. Either is reported as `sink.telegram` with its scope and cause. An edit
  whose message is gone (`message_gone`) is sent as a new, quiet message; a resolution's edit whose message
  is gone, or that is refused for that message alone, is skipped, its `sink.edit` line saying why, and its
  quiet message is still sent.
- Each backoff is `DELIVERY_BACKOFF`: 5 s after the first refusal in a row, doubling, at most 5 min. A
  message the sink took whose record failed, or was cut off and may not have landed, is owed again and backs off what
  it is for as a refusal of it does, on the same count, so the sink is not given it at every retry while the record
  keeps failing. A message the sink takes and the service records ends the backoff of what it is for and the sink's.
- Rendering bounds an alert's message well under Telegram's 4,096 characters: every value in it is a number, an
  instant or a label from a closed set. A report's bound is in §7.
- When the oldest message not yet sent, the connected message and a report's parts included, is older than
  `UNSENT_AFTER`, counted
  from no earlier than the
  instant the sender started with the sink configured, whatever the cause, each pass says so in a
  `sink.unsent` line, and it is reported to Sentry at once, then at most once an hour while it lasts.
- While the sink is not configured, alerts open and resolve and nothing is sent; a resolution in that
  time is recorded as delivered (`sink.send` says `spared`), and so is a report made then, so once the sink is
  configured only what is open is sent.

## §7 Reports

A report is built once for its period, kept with the numbers it showed, and sent once, like an alert. The daily
report is the only kind. It is made while `ANALYTICS_TIME_ZONE`, the owner's time zone, is set and not `malformed`;
the zone is a deployment secret, so it never appears in a public workflow's log, and nothing the service logs or
reports carries it (§11).

**When.** The service never computes a zone itself. Its own database answers, on a session of the clock's own with
the zone a bound parameter, first whether the zone is one the service takes: a name `pg_timezone_names` holds that is
no abbreviation in `pg_timezone_abbrevs`, UTC and GMT aside, which mean the same either way, since Postgres reads an
abbreviation as its fixed offset whatever the season. For any other zone the make fails with cause `zone_unknown` and no
report is made; the deploy's `analytics-db` step fails on the same zone (§10.2). Then, from the instant now: the
latest `REPORT_AT` passed (the owner's 09:00 today once it has passed, yesterday's until then); the owner's date that
report covers, the date before it; that date's first instant and the next date's; and the next `REPORT_AT`. A date of
23 or 25 hours, as daylight saving time starts or ends, is covered whole: the date starts at the local midnight
Postgres gives, so where a fall-back repeats midnight (Atlantic/Azores), the report and the backend's day counts both
start the date at the later midnight. The report's clock is a loop of its own, door `clock`, that acts only while the
lock is held: at each take of the lock, at each `REPORT_AT` and at least once a cycle; makes that fail in a row are
tried again after `DELIVERY_BACKOFF`, until one answers. The report it owes covers the date of the latest `REPORT_AT`
passed; it is owed only while no report of its kind is kept for that date or a later one (`period >=`), so a wall
clock stepped back across `REPORT_AT`, or a zone moved west, never reports an older date after a newer one. While it is
owed, the clock reads what the report reads, assembles it, keeps it on the lock's session, the insert guarded by the
same rule and the first kept for a kind and date standing (INV-8), and wakes the sender. An earlier date whose report
was never made is never reported: a restart at 09:00:30 makes no second report, a service down at 09:00 and started
at 11:00 makes that morning's at 11:00, and a first deploy makes the latest at once.

**What.** An opening line, `Daily report · as of <the instant it was built>`, then four sections, in this order (R-6).
Every value is a number, an instant, a duration, a date or a label from a closed set (INV-3); money is nano-USD,
rendered as an alert renders it, and every instant is UTC with its date, `2026-12-10 01:00 UTC`.

- **AI money · *UTC date* UTC**, over the last UTC day complete at the build, the AI service's periods: each day pool
  (`free_day`, `background_day`) at the day's last reading, `$spent of $limit (NN%)`, or `$spent, no limit read` when
  no limit was read with it; each month pool the same way, as of the day's end, `… this month`; each fuse `closed`, or
  `paused` for the time it was paused, summed over the day's readings with it paused, each counting the time to the
  fuse's next reading and at most the AI's `STALE_AFTER`; and the background hour's peak, the day's largest
  `ai.background_hour.used`. While the AI source was stale for part of that UTC day, the fuses' lines and the peak's
  say `(AI unread <duration>)`, the stale stretches of the day summed, as either may have missed that time.
- **Accounts · *owner date***: `Created: N (7 days: M)`, the seven days being the date and the six before it;
  `Active: roadmap N · journal N · gym N`.
- **Windmill One · *owner date***: `Paying now: N`, the latest `one.paying`; `Periods started: N · refunded: N` on the
  date.
- **Alerts · *owner date***: `Opened: N · resolved: N · open now: N`; then one line for each alert opened or resolved
  on the date or open at the build, the earliest opened first: its rule, its subject, the highest severity it
  reached, when it opened, and when it resolved or `open`; at most `REPORT_ALERTS_SHOWN` of them, then `and N more`.
  Then each stretch of the date a configured source was stale, the earliest first,
  `Stale: ai 25 min from 2026-12-09 03:10 UTC`,
  from a reading's `STALE_AFTER` until the next reading or, when none came, the build; at most
  `REPORT_STALE_SHOWN`, then `and N more stale`; or `Stale: none`.

- **INV-6.** A number from a source whose last reading lies more than its `STALE_AFTER` before the instant the number
  stands for, the UTC day's end for a day's number and the build for one of now, says `(last read <instant>)`. A number
  with no reading says `not read`, as does every number of a source not configured, or configured and not read once by
  the build; a day the backend has not counted says `not counted`; the seven days' sum says `from K days` when it misses
  any. A report never shows a stale value as current.

**Sending.** The sender sends a report after the alerts of the same pass (§6.2), quietly and with no button. A report
longer than one Telegram message is split between sections, never inside one: a part holds at most 4,000 of the
4,096 UTF-16 code units Telegram counts once it has parsed a message's entities, and every section's lists are bounded
so that each section fits one part whatever its values. Each part is recorded once the sink takes it, so a crash sends
again only a part not recorded (INV-5). A refusal of a part backs off that report alone; a failure of the sink backs
off every send. While the sink is not configured a report is recorded as delivered, `spared`. A report whose numbers
this build cannot read is never sent: it is recorded done and its `sink.send` says `undecodable`. Reports are kept for
as long as the service runs.

Later reports (a weekly one with the signup funnel, revenue once the paid line opens) are new kinds of
report with their own rulings.

## §8 Telegram

The service is the only user of one bot, created by the owner (`ANALYTICS_TELEGRAM_TOKEN`), and writes
to one chat (`ANALYTICS_TELEGRAM_CHAT_ID`). It accepts actions from one Telegram user
(`ANALYTICS_TELEGRAM_OWNER_ID`). All three are deployment secrets. The token can post as the bot, so it
is treated as a write credential to a third party.

- **Sending.** `sendMessage` in HTML mode, every value escaped, at most one message a second to the
  chat, and a `retry_after` honoured: a wait of up to 5 s is waited out, and a longer one refuses every
  message at once as `status_429`, so the sender's backoff (§6.2) owns it. A message with no visible text
  is refused as `empty` before any request. The chat is the owner's private chat with the bot. A
  `warning`, an edit sent anew and a resolution are sent without sound (`disable_notification`); a
  `critical`, its escalation and its repetition with sound. An open alert's message carries an Acknowledge
  button whose callback data is the alert's numeric id in the service's own database.
- **Connected.** A chat is told once that the service writes to it. At a take of the lock, after the alerts no
  rule watches are retired, the sender reads whether the chat was told with this token, and the pass after a
  read that finds it not told sends, ahead of any alert, one quiet message with no button: `Connected`, then
  `Alerts from Windmill analytics come to this chat, and are acknowledged here.` It goes through the sender as
  an alert's message does (§6.2): its backoff, its `sink.send` and `sink.telegram` lines with kind
  `connected`, and `sink.unsent`. Once Telegram takes it, the record commits on the lock's session to
  `telegram_connected`, keyed by the chat's digest alone: HMAC-SHA256 keyed by the bot's token over the chat's
  id in decimal, so no chat id is kept and a new token or chat is told once more. A recorded digest is never
  told again; a crash between the send and its record tells the chat twice, as INV-5 allows a message. Alerts
  never wait on it: while its message backs off for its chat alone, or while no read in the term has
  succeeded, alerts are sent first, and the chat is told once its backoff ends or a read finds it not told. A
  read that fails is `store.read` with `what: told`, tried again at the sender's next turn, and never holds
  back the take's retirement.
- **What a message says.** Its first line is what happened (`Warning`, `Critical`, `Rose to critical`,
  `Still critical`, `Resolved`) and the rule's id, its second the metric and subject, then the facts the
  rule fired with, the reading it judged, when it opened and, as they happen, when it was acknowledged,
  which a resolved alert's message keeps, and when it resolved with the highest severity it reached. Every instant is shown in UTC and ends in ` UTC`,
  with its date when it is not today; one still to come also says how far off it is:
  `in 3 h 20 min (14:05 UTC)`.
- **Receiving.** Long polling: `getUpdates` with a 50 s timeout and the offset stored in the service's
  database. The service opens no port for Telegram, needs no webhook route and holds no webhook
  secret. It calls `deleteWebhook` before its first poll and again after a `409`, since a webhook set on
  the bot stops polling. A poll that fails for any cause is reported as `sink.telegram` with scope `poll`
  and backs off by `DELIVERY_BACKOFF` until a poll succeeds. The next offset is one past the highest update id received, even when that is
  below the stored one: after a week without updates Telegram chooses the next id at random.
- **Acknowledging.** A callback from the owner in the owner's chat is answered within what is left of its
  poll's deadline and acknowledges the alert (§6.1). A poll's acknowledgements commit with the offset past
  them in one transaction on the lock's session, so a press is taken once; a poll whose commit fails is
  polled again from the same offset. The sender then edits the message to say when it was acknowledged. A
  repeated callback changes nothing. Any other update is ignored and counted by a closed reason
  (`not_callback`, `other_chat`, `other_user`, `bad_data`); its sender, username, chat and text are never
  logged.
- **The token.** The Bot API carries the token in the request's URL, so no URL of a Telegram request is
  logged or reported: a failure maps to a cause from a closed set, and a test MUST show a failed send
  logs no token. The causes are `timeout`, `connect` (a body cut short included) and `decode` (Telegram's
  JSON or its shape); `message_gone`, `chat_not_found`, `too_long`, `parse`, `empty` and `blocked`,
  matched from Telegram's description and never echoing it; and `status_<code>` for any other refusal.
  The client fails to start as `api_url`, `token` or `tls`.
- **Where it calls.** `https://api.telegram.org`. `ANALYTICS_TELEGRAM_API_URL` points the client at a fake
  Bot API in tests; the deploy never sets it, and it is never logged. It must be `https://`, or `http://` to
  a loopback or private address.
- Telegram keeps an update for 24 hours, so an Acknowledge pressed while the service is down longer than
  that is lost, and the alert keeps repeating until it is pressed again.
- **INV-3** holds for every message: a message is built from typed values and labels from closed sets.
  No string read from a source reaches a message.
- No test in CI calls Telegram. Tests play the Bot API with a fake server.

## §9 Invariants

- **INV-1.** The service listens on no address another container can reach. It opens no listener at all:
  its health check reads a file the service writes.
- **INV-2.** It holds no credential that can write to another service or database.
- **INV-3.** No credential it holds can read a Windmill person's identity or content, and nothing it keeps,
  logs, reports to Sentry or sends names a person: no account id, email, name, token, journal text,
  mood, workout or note name, Coach text or principal id.
- **INV-4.** Money is integer nano-USD from the source's decimal string to the message.
- **INV-5.** Every alert's latest state reaches the sink at least once (§6.2).
- **INV-6.** A report states how old a stale number is (§7).
- **INV-7.** At most one alert is open for a rule and a subject (§6.1).
- **INV-8.** One process acts at a time. It holds a PostgreSQL advisory lock on a dedicated session of
  its own database; a second process waits for it. When that session is lost, the process stops reading,
  evaluating and sending until it holds the lock again. Every write to an alert, a report, the Telegram offset and
  the record of a chat told included, commits on the lock's own session, one at a time and within 2 s, and only in the term of
  holding it began in, so it commits only while this process holds the lock; this rests on that session
  alone, never on how often the session is proven. Work on the session cut off by its deadline or by the
  connection leaves the session's state unknown: the term ends with it, the session is closed and never
  used again, and the lock is taken anew on a new session. Such a write may have landed, so its outcome
  is `unknown`. Every session asks the
  server for TCP keepalives and a 40 s user timeout, so the session of a process that vanished is ended,
  and its lock freed, within about 40 s.

## §10 Structure

### §10.1 The workspace

`services/analytics/` is a Rust workspace beside `services/ai/` and `services/subscriptions/`, with no
crate shared between them.

| Crate | Owns | Depends on |
|---|---|---|
| `domain` | metrics, units, rule kinds, the alert lifecycle, report assembly, the rules file's types; no I/O, no async, no serializer, no database | nothing |
| `sources` | one module per source: the AI door's client and the backend's function calls, each turning what it reads into samples | `domain` |
| `telegram` | the Bot API client and its chat's digest, long polling and rendering an alert, a report or the connected message | `domain` |
| `storage` | the service's database: samples, daily rows, readings, alerts, reports, the Telegram offset, the chats told, migrations | `domain` |
| `service` | the composition root, the binary `analytics`: configuration, the read, evaluate, send and poll loops, the report's clock, health and telemetry | all of the above |

`check-dependencies.sh` fails the build on any other dependency between them. One loop per source
reads it on its interval; after each reading the rules that read the source are evaluated and the alert
changes committed; the sender, retention, the report clock and the Telegram poller run on loops of their own.

### §10.2 Deployment

- **Its database.** `windmill_analytics`, owned by the role of the same name, on the existing
  PostgreSQL cluster, provisioned like `windmill_ai` by the script the other ledgers use, from a
  one-shot `analytics-db` that runs after `ai-db`, once the server has migrated its tables and answers. The service migrates its own database
  at start.
- **Its reader.** The same one-shot creates `windmill_analytics_definer`, `windmill_analytics_reader`,
  the schema and its functions, applies the grants and revokes everything else, each time it runs
  (§3.2). The ledger script makes one role for one database, so the reader's HBA block, admitting it to
  `windmill` alone, is a step of its own. It provisions the reader while `ANALYTICS_READER_DB_PASSWORD`
  and `ANALYTICS_TIME_ZONE` are both set; with either emptied, the reader can no longer sign in. A zone
  that is set is checked first, whatever the password, by the rule the report's clock uses (§7): one it
  refuses fails the reader's step. A reader that cannot be provisioned fails the deploy on its own and
  never keeps the service from starting (P-1); a refused zone reaches the service as it is, and its
  clock makes no report on it.
- **Its container.** `analytics`, on the image `analytics-<sha>` that Backend CI publishes, on the
  compose network `default` (which reaches `db` and `ai:8085`), never on `internal-doors`. No host port,
  read-only root, a small `/tmp`, no Linux capabilities, no privilege escalation, core dumps off, a
  memory limit set from a measurement. A deploy treats it as a unit of its own, as it does the AI
  service. Its working directory is `/srv/analytics`, which holds the image's copy of `config/rules.toml`;
  a file it cannot read or parse stops the start as `config.load`.
- **Its secrets.** `ANALYTICS_DB_PASSWORD`, `ANALYTICS_READER_DB_PASSWORD`, `AI_READER_SECRET` (also
  given to `ai`), the three Telegram values and `ANALYTICS_TIME_ZONE`. The Telegram values are all three
  or none: none leaves the service running with nothing sent, and a partial or malformed set stops the
  start, naming the first variable it cannot use; the service takes a chat id that is a nonzero 64-bit integer
  and an owner id that is a positive one. The deploy passes them from the repository's secrets of the same
  names and checks their form first, so that what it passes the service always takes: the token digits, `:`
  and 20 to 100 of `A-Za-z0-9_-`; the chat a nonzero integer and the owner a positive one, each of at most 18
  digits with no leading zero. Once any is set, a set with one unset or malformed renders all three
  empty, with a `::warning::` naming each variable at fault and never a value, and the rest of the deploy
  goes on, so the service runs and sends nothing. An empty reader credential leaves that source unread,
  which counts as stale. `ANALYTICS_TIME_ZONE` also turns the daily report on: empty, or `malformed`, no
  report is made (§7).

### §10.3 What keeps the coupling honest

The analytics workflow runs on a change to the service and on a change to anything it reads:
`packages/api-contract/ai/**` and `services/accounts/migrations/**`. It:

- parses the AI door's `shared` example, a past period's row among them, with the service's own adapter;
- creates a database from the accounts service's migrations, runs the reader's provisioning on it and calls every
  function as `windmill_analytics_reader` on seeded rows, so a dropped or renamed column fails the pull
  request that caused it; and checks the reader is refused a direct `SELECT` on each table;
- runs the rule vectors and the Telegram suite against the fake Bot API.

CI proves the shape of what is read, not its meaning: a source that changes what a value means without
changing its column or field passes. Such a change names its readers in its own review.

## §11 Observability

The service follows AGENTS.md, Observability.

- One structured line for each write: `source.read` (source, outcome or cause, the samples it kept and,
  from the backend, the closed days it kept, duration); `rules.evaluate` (source, outcome, the subjects
  judged and those that answered unknown, duration); `alert.open`, `alert.escalate`, `alert.fall`,
  `alert.resolve` (alert id, rule, metric, subject and severity, a resolution's being the highest it
  reached, with why it resolved: `clear` or `retired`); `alert.acknowledge` (the severity the pressed
  message showed, and `acknowledged`, `covered`, `resolved`, `unknown_alert` or `unknown_message`);
  `sink.send` and `sink.edit` (alert id, what kind of message at what severity, whether a send rang,
  outcome or cause, duration; the connected message, §8, is kind `connected` and names no alert or severity;
  a report's part is kind `report` with its period and its part from 1, and names no alert or severity;
  a resolution or a report spared says `spared`, a report this build cannot read says `undecodable`, and a message
  the sink took whose record was dropped with the lock says `dropped` with cause `lock_lost`); `samples.retain` (the
  days rolled, the daily rows made, the samples deleted); `report.make` (kind, period once the clock answered,
  outcome: `made` with the parts it renders in, `exists`, `dropped` with cause `lock_lost`, or `failed` or `unknown`
  with its cause, `zone_unknown` for a zone the service does not take; duration);
  `telegram.update` (accepted or ignored). Each carries `product: analytics` and its door: `poll`, `clock`
  or `telegram`. A reading, an evaluation or a retention pass begun under a lock since lost says
  `dropped`.
- A failed backend reading's cause is `timeout`, `connect`, `decode`, or the five-character SQLSTATE the backend
  answered. A failure of the service's own database writes its line with its door and duration: `store.connect`;
  `store.read`, a load that failed, with `what` it loaded (`counts`, `alerts`, `offset`, `history`, `told`, `report` for
  what the report's clock reads, or `reports` for the sender's, which holds back no alert), or a load of alerts or
  reports that left out rows it cannot read (`partial`, cause `decode`, how many); `store.record`, a fenced write that
  failed, a read inside its transaction included, whose outcome is `unknown` when it was cut off and may have landed;
  `store.migrate`, `store.lock` and `store.retain`, whose door is `clock`. A reading's line, written in place of an `ok`
  one, carries its source.
- `telegram.poll` says which call of a poll failed (`get_updates` or `delete_webhook`) and its cause.
- Reported to Sentry under a static name, at once for a cause not reported before, then at most once an hour for each
  name, label and cause while it lasts, the label being a source, a door or a scope: a source that cannot be read
  (`source.read`, with its cause, never the driver's message), its own database (`store.*`, tagged with its door, and a
  load's `what`), a sink refusing (`sink.telegram`, whose scope is `sink`, `message` or `poll`; a `message` line says
  the alert, kind and severity, the kind `connected` alone, or a report's kind, period and part), messages left unsent
  (`sink.unsent`, §6.2, keyed by its name alone, its cause a tag), a zone the report's clock does not take
  (`report.make`, cause `zone_unknown`), a rules file that does not load (`config.load`, tagged with its rule, id, field
  and line, §5.1).
- The service checks in to the Sentry Cron Monitor `analytics-cycle` once a minute, and only when every
  loop has made progress within its own bound: the longest stretch it can go without progress, counting
  `CONNECT_DEADLINE` wherever it connects. A source's loop is bound by its read interval, the longest its
  reading may take and a session of its own database, or by a load and its fenced commit; the report's clock by a
  cycle, its four reads on a session of its own and its fenced commit. The monitor is disabled in Sentry,
  which drops every check-in (R-11), so a missed check-in reaches no one. A dead service is noticed by the
  daily report that does not arrive (§7), up to a day after it stopped, and a reader that stopped reading
  by the stale reading the report names (INV-6). Enabling the monitor in Sentry, with an alert rule on a
  miss, notices a dead service within 3 minutes and a stuck loop 3 minutes after its bound, and changes
  nothing in the service.
- It emits no product event.
- Nothing it logs or reports carries what INV-3 forbids, a secret, a Telegram URL, a chat or user id, a
  message's text or the owner's time zone.

## §12 When something is down

| Down | What happens |
|---|---|
| The AI service | `ai` goes stale after `STALE_AFTER`; its rules hold their alerts as they are; `source.read` reports to Sentry. |
| The backend's database | `backend` goes stale the same way; the backend is never blocked by the service. A closed day first counted after its `count` rule's window has passed raises no alert. Restored from a backup, it is read before the server starts, and the cursor is placed again (§3.2). |
| Telegram | Alerts open and resolve and reports are made; the sender retries, and sends each alert's latest state and each report's parts not taken once Telegram answers (§6.2); `sink.unsent` past `UNSENT_AFTER`. |
| The service's own database | Nothing is read or sent; `store.*` reports to Sentry; check-ins stop, and no daily report arrives. |
| This service | Nothing else changes (P-1). Check-ins stop, and no daily report arrives. A condition that came and went while it was down is not seen. |
| The host | Nothing on it can say so. The outside watch is infrastructure's. |

## §13 Values

| Name | Value |
|---|---|
| `AI_READ_EVERY` | 60 s |
| `BACKEND_READ_EVERY` | 15 min |
| `STALE_AFTER` | `ai` 10 min, `backend` 60 min |
| `READER_STATEMENT_TIMEOUT` | 5 s |
| `READER_LOCK_TIMEOUT` | 1 s |
| `READER_IDLE_TIMEOUT` | 10 s |
| `CURSOR_LAG` | 1 min |
| `EVENT_STEP_MAX` | 100,000 event ids |
| `DAYS_BACK` | 35 days |
| `DAY_SETTLE` | 6 h |
| `DAY_COUNT_LAG` | `DAY_SETTLE` and `BACKEND_READ_EVERY` together: 6 h 15 min |
| `CLEAR_AFTER` | 3 readings in a row |
| `FLAG_TOLERANCE` | half of `AI_READ_EVERY`: 30 s |
| `LEVEL_MARGIN` | 5 percentage points |
| `REPEAT_EVERY` | 30 min (R-5) |
| `UNSENT_AFTER` | 15 min |
| `DELIVERY_BACKOFF` | 5 s after the first refusal in a row, doubling, at most 5 min; the same after a record that did not land, and for the report's clock after makes that failed in a row |
| `CONNECT_DEADLINE` | 10 s |
| `SAMPLE_RETENTION` | 35 days |
| `DAILY_SETTLE` | 1 h |
| `RETAIN_EVERY` | 1 h |
| `REPORT_AT` | 09:00 in `ANALYTICS_TIME_ZONE` (R-6) |
| `REPORT_ALERTS_SHOWN` | 20 alerts |
| `REPORT_STALE_SHOWN` | 3 stale stretches |

## §14 Rulings

| # | Question | Ruling |
|---|---|---|
| R-1 | Where an alert goes | A Telegram bot, to the owner alone. Other sinks are added as rulings of their own. (owner, 2026-12-07) |
| R-2 | What the service watches | Business parameters only. Logging, error handling and alerts on health are infrastructure. (owner, 2026-12-07) |
| R-3 | Which way the dependency points | The service depends on every source and nothing depends on it; it reads the other services rather than being told. (owner, 2026-12-07) |
| R-4 | Which conditions alert | The catalog in §5.3. (owner, 2026-12-08) |
| R-5 | Whether an alert repeats | A critical alert repeats every 30 min until acknowledged; a warning is sent once. (owner, 2026-12-08) |
| R-6 | What the daily report holds, and when | The four sections of §7, daily at 09:00 in the owner's time zone. (owner, 2026-12-08) |
| R-7 | The AI service's own threshold reports | Once the pool alerts are live in production, the AI service stops reporting threshold crossings to Sentry and drops its crossing tables and their outbox, and ai-service.md R-2 says the analytics service hears them. The fuse's Sentry warning stays, as the AI service's evidence of a spend spike. (owner, 2026-12-08) |
| R-8 | Whether a stale source alerts through Telegram | No. A source that cannot be read is a technical failure: it reports to Sentry and infrastructure hears it; the report names it (§5.2). (owner, 2026-12-08) |
| R-9 | Whether the catalog warns early that a pool will run out | Not for now: the catalog holds no `runway`, and the kind stays in the domain and the loader. A 60-min rate projected over the rest of a day warned 7–12 times on an ordinary day for a pool that never ran out, so early warnings wait until real traffic can tune them. (owner, 2026-12-10) |
| R-10 | When a flag's alert clears | After `CLEAR_AFTER` readings in a row with the flag down, as a level's does; a reading with the flag up again starts that count over. A fuse hovering at its cap stays one critical alert that repeats every `REPEAT_EVERY` until acknowledged. (owner, 2026-12-10) |
| R-11 | How a dead analytics service is noticed | Not by the Cron Monitor: `analytics-cycle` stays disabled in Sentry, and no alert waits on routing its misses to the owner. (owner, 2026-12-10) |
