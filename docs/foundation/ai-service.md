# Windmill AI service

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, definitions (`D-n`),
invariants (`INV-n`), integration decisions (`I-n`) and rulings (`R-n`) are numbered so reviews, code
and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Implemented in [services/ai](../../services/ai/ARCHITECTURE.md), with product integrations
still outside the build. The C++ backend continues to hold its AI allowance ledger
([USD AI allowances](../../backend/AI_ALLOWANCES.md)), provider keys and existing product calls.
The service's default deployment has no pinned pass key and admits nobody. Production acceptance
and provider-billing evidence are tracked in the AI service roadmap tree, which the dogfood tree
(`t_9362d9bc883e0a1e`) opens from the node `windmill-ai-service`.

**Scope:** One service makes every hosted AI call Windmill pays for. It decides who may make a call
and what the call may cost, sends it to the provider, streams the answer back and settles the money.
It serves two capabilities: text (a model round) and transcription (live speech to text).

**Out of scope:** Text to speech; Windmill has none. Prompts, tools, agent loops and conversations
belong to whoever calls. Identity and entitlement stay with the backend; what an account bought
stays with the [subscription service](subscriptions.md). How each existing feature moves onto this
service is not designed here: §12 holds the decisions those moves start from, and each move is
designed once the service is built.

## §1 Why a separate service

Provider spend is the one cost of Windmill that a stranger can drive. The service is kept apart so
that:

- it holds the only provider keys, so a call that is not metered cannot be made, by structure and not
  by convention;
- a call is sent and settled by one process, which reads it to its end whatever happens to its
  caller, so a deploy or crash elsewhere leaves no call unaccounted;
- no call waits on another service: a caller is verified offline, and between a caller's request and
  its answer the service asks nothing of the backend or the subscription service (INV-15);
- it holds its own database, which no product code can join against, and no content at all (INV-13);
- the code that decides what a call may cost is small enough to review whole.

It is written in Rust. It runs as one process in its own container on the production host beside
`server` and `embedder`, as the subscription service will, with its own image, workflow and health
check.

## §2 Vocabulary

- **D-1 Principal.** Who pays for a call: one installation or one account, named by the opaque id the
  backend gives it. The service knows no email, name or address for either.
- **D-2 Pass.** A short-lived statement signed by the backend that names a principal and what the
  backend knows about it (§4). It is the only credential a caller presents.
- **D-3 Plan.** What an account holds, as its pass states it: `none` or `one`. A later paid plan adds
  a value.
- **D-4 Tier.** The row of the tier table (§3) a call is admitted under: `anonymous` for an
  installation; `one` for an account whose plan is `one` while a grant is in force for it, an owner
  grant included (§3); `free` for every other account. A background call (§3) is admitted under
  none of the three and is recorded as `background`.
- **D-5 Capability.** What a call asks a provider to do: `text` or `transcription`.
- **D-6 Model class.** The name a caller uses for a text model: `large`, `medium` or `small`. The tier
  table maps a class to a provider's model, so no caller names a provider or a model id.
- **D-7 Call.** One request the service sends to a provider, or one live session it holds with
  one, for one principal. Its caller names it
  with a `callId`; the service gives it an `id` of its own that is unique across principals.
- **D-8 Price book.** The provider's list price of every model the tier table names, as data: each
  rate explicitly, by token or by minute of audio as the provider bills it, with the page and the
  date it was read on, under a version every call records.
- **D-9 Allowance.** A principal's own budget for one period: an installation's for its lifetime, a
  free account's for a UTC calendar month.
- **D-10 Free pool.** A budget every `anonymous` and `free` call shares: one for the UTC calendar
  month and one for the UTC day.
- **D-11 Grant.** Capacity funded for one account over one period `[start, end)`, with its source
  (`subscription` or `owner`), its amount and the funding reference that makes it unique.
- **D-12 Reservation.** The ceiling the service computes for a call's cost before it admits the call,
  held in every budget the call draws on until the call ends. A live session's grows a slice at a
  time.

Instants are epoch milliseconds, UTC. Money is integer nano-USD inside the service and an exact
decimal USD string on every wire (INV-11).

## §3 Tiers

The tier table is data the service loads at start. A row holds everything that differs between
tiers, so adding a tier adds a row and a plan value and no code.

| | `anonymous` | `free` | `one` |
|---|---|---|---|
| Own budget | allowance of $0.25 for the installation's lifetime | allowance of $0.50 a UTC calendar month | the grants in force: $7 a funded period each |
| Shared budgets | free month $100, free day $5 | free month $100, free day $5 | none |
| Calls in flight | 1 | 1 | 2 |
| Calls started a minute | 30 | 30 | 60 |
| Text classes served | `medium` (also for `large`), `small` | `large`, `medium`, `small` | `large`, `medium`, `small` |
| Output ceiling of a text call | 2,000 tokens | 16,000 tokens | 16,000 tokens |
| Transcription | no | no | yes |

**Background work.** A call under a pass whose `client` is `server` is work nobody waits on (I-6).
It is admitted under no tier above, whatever the account's plan, and is recorded as `background`.
The tier table holds its values in a section of its own:

| | Background |
|---|---|
| Own budget | `BACKGROUND_MONTH`: $2 for each account, a UTC calendar month. Windmill's own cost |
| Shared budgets | background month $30, background day $3, across all accounts. Windmill's own cost |
| Hourly ceiling | `BACKGROUND_HOUR`: $1, below `HOURLY_FUSE`, so background work never opens the fuse people's calls depend on (§5.7) |
| Calls in flight | 1 an account, counted apart from the person's |
| Calls started and reads a minute | 30 and `READS_PER_MINUTE`, on counters of its own, apart from the person's |
| Text classes served | `medium` (also for `large`), `small` |
| Output ceiling of a text call | 16,000 tokens |
| Transcription | no |

- A background call draws on its account's background budget and the two shared background budgets
  and on nothing else: no allowance, no grant, no free pool.
- A server pass states `sub` as an account, `plan` `none`, and no `ownerGrant` or `installation`. Any
  other pass whose `client` is `server` is `pass_malformed`. The service decides background before it
  reads the plan, so such a call funds no owner grant and records no binding.
- Its refusals, and the `ended` and `failed` events of its answer, carry a null `allowance`, and
  `GET /v1/allowance` under a server pass is `invalid_request`. A person's own `GET /v1/allowance`
  says nothing of background work.
- An exhausted background budget refuses as `subject_exhausted`, a shared one as
  `background_exhausted`, and the hourly ceiling as `paused`.
- The shared background budgets report their crossings as the free budgets do (§5.7), and the
  budgets door (§6.5) lists them with the background hour.
- The backend's pass door signs that `client` for no outside caller; the backend signs it for itself
  by a path the door cannot reach.

[Echoes on the AI service](echoes-on-ai-service.md) is its first caller.

The amounts, the calls in flight and the anonymous row's model are the backend's policy as it stands
([USD AI allowances](../../backend/AI_ALLOWANCES.md)); `large` is `claude-opus-5` and `medium` is
`claude-sonnet-5`, the models the backend calls, and `small` is `claude-haiku-4-5`. The output
ceilings, the calls a minute and `OWNER_GRANTS_MAX` are set here. (R-4)

- A class a tier serves as another is not refused: the call runs on the class served, and its answer
  says which.
- An account whose plan is `one` with no grant in force, as in a payment grace period, is `free` in
  every respect. A capability its tier lacks refuses it as `funding_required`, so transcription
  never draws on a free pool. (R-5)
- A pass that states `ownerGrant` (§4) opens an owner grant. Whenever the service resolves such an
  account's tier, for a call or for `GET /v1/allowance`, and the account has no grant in force, it
  first funds one grant of the `one` amount for the current UTC calendar month, source `owner`, in a
  transaction of its own. An account receives at most one a month, and at most `OWNER_GRANTS_MAX`
  accounts receive one in a month; beyond that the account stays `free` and the refusal to fund is
  reported, so a fault in whoever signs passes cannot mint unbounded capacity.
- The table also lists the labels a caller may give its calls (§6.1), and for transcription the
  model and its delay setting. The shipped labels are `coach`, `talk`, `echoes` and `other`; the live
  transcription delay is `low`. Labels are reporting data, never policy.
- **INV-1.** Every model the tier table names has a rate in the price book for every count its
  provider can report, or the service refuses to start. No call is priced by a guess.

## §4 The pass

A pass is `wm-pass.v1.<kid>.<payload>.<signature>`, at most `PASS_MAX_LENGTH` characters. `kid` names
one of the issuer's keys in 1 to 32 characters of `a–z 0–9 -`. `payload` is the unpadded base64url
of a JSON object. `signature` is the
unpadded base64url of an Ed25519 signature, verified strictly, over the ASCII bytes of
`wm-pass.v1.<kid>.<payload>`.

| Claim | Meaning |
|---|---|
| `aud` | `ai`. |
| `env` | `production` or `development`: the deployment the pass is for. MUST equal the service's own. |
| `iat`, `exp` | When it was issued and when it ends. |
| `sub` | `{"installation": id}` or `{"account": id}`: the principal (D-1). |
| `plan` | `none` or `one` (D-3). On an account's pass only, where it is required. |
| `ownerGrant` | `true` when the account is funded as owner access is (§3). Only with `plan: one`. |
| `installation` | On an account's pass: the installation this device was before it signed in, when the issuer holds that binding (§5.6). |
| `client` | `ios`, `android`, `web` or `server`: who is calling. `server` makes the call background work (§3); the others are for reporting only. |

The service verifies the signature before it reads the payload, and believes a pass only when all of
these hold. Otherwise it answers 401 with the code beside the rule and admits nothing:

1. The request carries one — `pass_missing`.
2. It has the prefix and its three parts within the length bound, and `kid` names a pinned public
   key under which the signature verifies — `pass_signature`.
3. The payload is a JSON object whose `aud` is `ai` and whose `env` is the service's —
   `pass_audience`.
4. It holds the claims above and no others, in a combination the table allows, and `exp − iat` is at
   most `PASS_MAX_LIFETIME` — `pass_malformed`. This code means the issuer is at fault, and a caller
   that meets it stops.
5. The clock is no earlier than `iat` less `PASS_SKEW` and is before `exp` — `pass_expired`. A
   caller fetches a new pass and asks once more.

A pass is read once, when a request arrives; a call outlives the pass that admitted it. The public
keys are configuration, a set keyed by `kid`. An issuer rotates by having the service pin the new key
before it signs under it, and drop the old one after its last pass has expired.

- **INV-2.** Nothing revokes a pass. What a pass states is believed until `exp` and no longer, so a
  change to an account takes effect here within `PASS_MAX_LIFETIME`, and for a live session it
  admitted, within `MAX_SESSION`.
- **INV-3.** A key whose private half is public never opens production. The service carries the
  fingerprint of every key the vectors and `pass_signer` publish, and such keys carry a `kid` starting
  `test-`. With `env` `production` it refuses to start while a pinned key matches a fingerprint or
  that prefix, under any `kid`.

The format's golden vectors belong in `packages/api-contract/ai/passes/`: for each, the payload's
exact bytes, a `test-` key and the pass it MUST produce, and one example of every refusal above. An
issuer in any language proves itself against them. `tools/pass_signer` signs passes for local use
and for checks against a deployment; it is never linked into the service.

## §5 The ledger

### §5.1 Budgets

A call draws on budgets, each with a limit and a period, and each holding two sums: `spent` and
`held`.

| Tier | Budgets a call draws on |
|---|---|
| `anonymous` | the installation's allowance, the free month, the free day |
| `free` | the account's allowance for the month, the free month, the free day |
| `one` | the grants in force, the soonest-expiring first (§5.5) |
| `background` | the account's background month, the background month, the background day |

A budget takes its limit from the tier table the running service loaded, except a grant's, which
keeps the amount it was funded with. A changed tier amount or pool limit governs every existing
budget the table sets from the start of the service that loads it, not from the budget's next
period: an installation's lifetime allowance, an account's allowance for the month, its background
month and each pool's current period among them (R-13). The internal doors (§6.5) show that limit,
and a pool's threshold crossings (§5.7) are judged against it when money next moves on the pool. A
budget whose period has ended keeps the limit it last admitted a call under: the doors show that
one, and a call that settles there after the period is judged against it. A budget whose new limit
is below what it has spent and holds keeps both sums, and nothing is refunded or moved:

- every new call that would draw on it is refused, with its exhaustion code where no earlier check
  of §5.3 applies, until a raised limit leaves room for a call or, for a budget with a period, the
  period ends;
- an allowance (§6.3) whose principal draws on it has a `code` other than `ok`, and when the budget
  is the principal's own, shows the new `limit`, `used` and `reserved` as they are, and `remaining`
  `0`, never less;
- a call it already admitted still ends and settles under §5.4, so its cost may take the budget
  further above its limit.

- **INV-4.** A call is pinned to the tier and budgets it was admitted under, and to every grant its
  reservation drew on, at admission or with a further slice of a live session (§5.5, §6.6). Its cost
  lands in those budgets whenever it ends; a later period or another grant never funds what was
  reserved under them.
- **INV-5.** A call that draws on grants draws on nothing else, and no other tier's call draws on a
  grant.

### §5.2 A call's life

```text
reserved ──► dispatched ──► settled      its cost is known
    │             ├───────► unconsumed   the provider did no work; costs nothing
    │             └───────► assumed      the provider may have worked and did not say; costs its
    │                                    reservation
    └─────────────────────► unconsumed   never sent
```

- **INV-6.** Every request a provider bills belongs to exactly one call, which is committed as
  `dispatched` before the first byte of it is sent.
- **INV-7.** A call is dispatched at most once. The mark is conditional on the call being `reserved`,
  the adapter makes no retry of a dispatched request and follows no redirect, and a `callId` its
  principal has used attaches to the existing call (§6.4).
- **INV-8.** The service ends a dispatched call only at the provider's last event or at its
  `CALL_TIMEOUT`. Nothing a caller does after admission ends it sooner, since a provider bills work
  stopped part-way without stating its cost. A live session is the one exception: it is billed by
  the audio the service forwards, so it may end early, in the ways §6.6 lists.
- **INV-9.** Every call ends in exactly one of `settled`, `unconsumed` or `assumed`, and holds
  nothing afterwards. A call no running task owns is ended by the sweep (§5.8), in a running process
  as at start, once the build can read its row. (R-1)

### §5.3 Admission

A call's reservation (D-12) is computed before admission:

- **Text.** The input is the provider's own count of the request exactly as the adapter will send
  it, plus `COUNT_MARGIN`. The adapter paces its counts and waits out a rate limit only within
  `COUNT_DEADLINE` (§8.1). When no count arrives within it, the input is taken as one token for every
  byte of that request other than its images' data, plus the provider's largest count for each image
  (§8.1 shows it bounds an image whatever its encoded size) and its stated overhead for tools, plus
  `COUNT_MARGIN`. A call that fits no budget only under that ceiling is refused as
  `provider_unavailable`, never as an exhausted budget, since nothing showed that it does not fit. A
  counting door that refuses the request refuses the call as `provider_rejected`. The input is
  priced as a cache write when the call caches (§6.2) and the whole output cap as output, both at
  the rates that apply to a prompt of that size.
- A text request states `maxTokens` and MAY state `minTokens`, which defaults to `maxTokens`. A
  `maxTokens` above the tier's ceiling is taken as the ceiling. Admission picks the largest output
  cap between the two that every budget of the call, for a `one` account the grants in force
  together (§5.5), and for background work the background hour, can hold, sends that cap to the
  provider, and refuses when `minTokens` does not fit. A `minTokens`
  above `maxTokens` or above the ceiling is `invalid_request`.
- **Transcription.** A live session reserves one `LIVE_SLICE` of audio at the model's rate, and one
  more before it forwards audio beyond what it has reserved. Each further slice is drawn from the
  grants in force at that instant, as §5.5 says; one that finds no grant in force, or less left
  among them than the slice, ends the session (§6.6).

Admission is one database transaction that locks the principal's budgets and every shared budget the
call draws on. It refuses with the first code that applies:

| Order | Check | Refusal |
|---|---|---|
| 1 | The principal has used this `callId`: answer as §6.4 says | the existing call, or `conflict` |
| 2 | The installation is known as bound to an account (§5.6) | `device_bound` |
| 3 | The tier lacks the capability | `funding_required` |
| 4 | The principal's calls in flight are at the tier's limit, background work's and a person's counted apart | `concurrency_exhausted` |
| 5 | The reservation fits the principal's own budget, for a `one` account the grants in force together (§5.5) | `subject_exhausted` |
| 6 | It fits the free month, or for background work the background month | `free_month_exhausted`, `background_exhausted` |
| 7 | It fits the free day, or for background work the background day | `free_day_exhausted`, `background_exhausted` |
| 8 | For background work, it fits the background hour (§5.7) | `paused` |

Admission writes the call as `reserved` with its pins, its reservation, the price book's version and
a token of its own attempt, and adds the reservation to `held` in each budget. A second transaction
marks it `dispatched`; only then is it sent. A call refused at admission leaves no row, and its
`callId` may be used again. An admission whose transaction does not answer within the service's
five-second database deadline may still commit after it, so before the service answers
`accounting_unavailable` it withdraws the call that attempt wrote, found by its token, on the session
the admission used and so after that transaction has ended: a call it finds still `reserved` is
ended `unconsumed` and its row deleted, and a call another attempt admitted under the same `callId`
is never touched. Past the answer it holds no reservation and no
place in flight, and its `callId` may be used again. When the withdrawal cannot be written either,
the call holds both until the sweep ends it `unconsumed` (§5.8), and its `callId` is spent. A call
that cannot be marked `dispatched` answers `accounting_unavailable` and ends `unconsumed`; its
`callId` is spent.

- **INV-10.** An admission, and each further slice of a live session, never takes a budget's
  `spent + held` above its limit. A budget is above its limit only by a settlement's excess (§5.4),
  which is reported, or by a limit lowered below what it had spent and held (§5.1).

### §5.4 Settlement

A call that ends `settled` costs what the provider's usage statement comes to under the price book
version the call recorded. The cost moves from `held` to `spent`, and the rest of the reservation is
released.

A cost above the reservation means the provider billed more than it counted. The whole cost is still
written as `spent`, the excess is reported (§10), and nobody is locked: a budget left above its limit
refuses its next call as exhausted. (R-8)

A live session ends `settled` at the price of the audio the service forwarded, by its own count:
each turn's audio rounded up to a second, summed, at the model's rate a minute, the product rounded
up to a nano-USD. Its reservation, in whole minutes, stays the ceiling (§8.2).

A call whose reservation was drawn from more than one grant (§5.5), at admission or with a live
session's further slices, moves its money through its legs, each the part of the reservation one
grant gave, in the order they were drawn: what it spent fills each leg up to what that leg reserved,
what it holds fills what each has left, and the last leg takes the rest. Every part of the
reservation is so charged once, to the grant it was drawn from, and the same order carries an
`assumed` call's reservation and an operator's correction of one.

A call that ends `unconsumed` releases its reservation. A call that ends `assumed` moves its whole
reservation from `held` to `spent`: the service was not told less, so it counts the most. An operator
who learns the true cost corrects it through the internal door (§6.5), which keeps both amounts. A
correction above the reservation is written whole, as a settlement's cost is, and its excess is
reported (§10).

A settlement that cannot be written is tried again for as long as the process lives, by the task
that owns the call, which keeps the provider's counts and nothing else of the answer. After
`SETTLE_RETRY` the caller is answered with `charged` null. A settlement the ledger refuses is
reported once; usage it cannot price ends the call `assumed` at once, and any other refusal does so
after `SETTLE_REFUSALS` refusals. A call whose row is gone, as a withdrawn one, is refused
`call_unknown`: its task stops at once, answers the caller `charged` null and gives up its place in
flight. Only a call no task owns is ended by the sweep. Every write that
ends a call is conditional on the state it leaves.

- **INV-11.** Every sum is integer nano-USD from the price book's rates, and every amount on a wire
  is its exact decimal string. No step uses floating point, and a reservation that would overflow is
  refused at admission as `invalid_request`.

### §5.5 Grants

An account can hold more than one grant at the same instant: two subscriptions, as two Apple
Accounts bound to one Windmill account can ([subscriptions R-8](subscriptions.md#11-rulings)), a
renewal the store dated before the period it renews ended, or an owner grant beside a subscription.
Each grant keeps the period it was funded for, as sent.

A grant is in force at an instant `t` while `start ≤ t < min(end, closedAt)`, its `closedAt` counting
only when set; that bound is its expiry. The grants in force are ordered by expiry, then by start,
then by reference compared bytewise. Together they are what a call draws on:

- A reservation fills them in that order. Each grant gives what it has left, its
  `amount − spent − held` or nothing for a grant past its amount, and the next takes the rest. So
  the grant that expires soonest is spent first, and one call can draw on two grants or more. Each
  grant's share is a leg of the call, in the order drawn (§5.4).
- A text call reserves its whole `maxTokens` when the grants in force hold it together, and
  otherwise the largest output cap they hold, down to its input and `minTokens` of output (§5.3).
- When grants are in force and together they have less left than the call's least reservation,
  the call is refused `subject_exhausted`. When none is in force, the account is `free` (§3).
- A live session draws each further slice the same way, at the instant the slice is reserved, so
  one slice can span two grants (§6.6). A slice whose first share is on the grant of the
  session's last leg lengthens that leg; every other share starts a leg.
- The allowance sums what every grant in force has left (§6.3), which is the most a call can
  reserve.

Owner grants follow the same rule. Its cases are `packages/api-contract/ai/grants/allocation.json`,
which this service's tests pass.

Three operations, each idempotent, reached through the internal door (§6.5). None moves money:
what was spent and held stays on the grant it was drawn on, and capacity a grant has left at its
expiry is gone.

- **Fund** `{reference, accountId, plan, period}` creates one grant of that plan's amount, source
  `subscription`, for that period, and answers `ok`, whatever other grants the account holds. A
  Fund of a reference that holds a grant answers `replay` when it names that grant's account and
  period, and `conflict` otherwise, changing nothing. A grant stored before migration `0004` holds
  the start it was funded from, which can be later than its period's; a Fund naming its account and
  end and a start no later than the stored one moves the grant's start to the one sent, records it,
  and answers `replay`, and from then on only that period replays (I-7).
- **Close** `{reference, closedAt}` sets `closedAt`; a grant already closed keeps the earlier
  instant. Closing a reference that funded nothing answers `not_found` and changes nothing.
- **Reopen** `{reference}` clears `closedAt` and answers `ok`, or `not_found` for a reference that
  funded nothing, so its caller can fund the period instead.

These are ordered operations, not an unordered event set: Close before Fund returns `not_found`,
and Reopen after Close restores the period. Replaying an operation is idempotent; reordering the
operations of one reference can change the result, and reordering those of different references
cannot.

This is this service's rule alone. Until the backend's ledger retires (I-8), an account with two
subscriptions at once is funded differently in the two ledgers: the backend's funds a renewal dated
inside a running period only from that period's end, and refuses an overlap.

### §5.6 An installation that became an account

A free account's month counts what its device spent before it signed in. When an account's pass
names an `installation`, the service records that binding the first time it resolves such a
pass's tier or looks one of its `callId`s up (§7). From then on:

- the installation's calls pinned to the current UTC month count toward the account's allowance for
  that month, held and spent alike, and its calls in flight count as the account's;
- the installation is admitted for nothing more (`device_bound`), and the account reads and asks
  again for the installation's calls as its own (§6.4);
- a later pass naming the same installation under another account changes nothing and is reported,
  since the issuer is the authority on bindings and has contradicted itself.

Binding mints no allowance and moves no cost into a grant.

### §5.7 Guards

- **Fuse.** For each provider the service keeps the sum of what its calls settled and assumed over
  the trailing hour, computed from the ledger so that a restart forgets nothing. Above `HOURLY_FUSE`
  it refuses that provider's calls as `paused` until the sum falls, and reports while it stays open.
- **Background hour.** A background call is admitted only while its reservation fits under
  `BACKGROUND_HOUR` less what background calls settled and assumed over the trailing hour and what
  background calls in flight hold, computed from the ledger as the fuse is. Otherwise it is refused
  as `paused`, and reported at most once an hour while it refuses.
- **Rate.** Each principal may start at most its tier's calls a minute (§3), and make at most
  `READS_PER_MINUTE` other requests, a call asked for again among them. Background work counts on
  counters of its own. Beyond either a request is refused as `rate_limited` before its body is read.
  Every request that brings a call, asked again or new, a live session's opening among them, first
  passes the principal's gate of `PUTS_PER_MINUTE`, before the service reads the ledger; no client
  inside both rates meets it, and beyond it the request is refused as `rate_limited`.
- **Load.** The process carries at most `CALLS_IN_FLIGHT_MAX` calls, and each principal brings at
  most `ARRIVALS_PER_PRINCIPAL` new calls from its pass to admission at once, background work's
  counted apart. Beyond either a new call is refused as `busy`. The process's load is checked before
  the body is read and the call takes its place at admission, so a body still arriving holds none.
  A request bringing a `callId` claims it under its own principal and, for an account's pass, the
  installation the pass names (§5.6), whatever account that installation is bound to. A request for
  a `callId` another request has claimed under one of those principals waits for that claim, so a
  pass naming an installation bound to another account can make that account wait; at most
  `WAITING_PER_PRINCIPAL` of a principal's requests wait at once, each for at most `WAITING_BOUND`,
  and beyond either a request is refused as `busy`. A claim counts once, against the principal
  whose request brings it. Bodies arriving across the process hold at most `ARRIVING_BYTES`,
  and one principal's arriving bodies and pictures at most `ARRIVING_SHARE` of them. A body is
  charged as its bytes arrive, so it holds only what it has brought, and it gives them back once it
  is read whole, refused or abandoned. A body whose next bytes do not fit is refused as `busy`. A
  picture upload takes from the same bytes, and each principal brings at most
  `ARRIVALS_PER_PRINCIPAL` pictures at once. A text call's answer is bounded twice by the
  `max_tokens` it is sent with (§8.1): the provider's stream at `max_tokens` ×
  `ANSWER_BYTES_PER_TOKEN` + `ANSWER_BYTES_BASE` bytes, never more than `MAX_PROVIDER_RESPONSE`, and
  what the service keeps of it at `max_tokens` × `ANSWER_CONTENT_BYTES_PER_TOKEN` +
  `ANSWER_CONTENT_BASE`, never more than its stream. The answers being read keep at most
  `ANSWERS_TOTAL` of their kept bounds together, enough for `CALLS_IN_FLIGHT_MAX` answers at 2,000
  tokens or 47 at 16,000: a call reserves its kept bound before it is admitted, gives back at once
  what a lower admitted `max_tokens` does not keep, and gives the rest back once its answer is read
  and handed to the caller and its lingering result, or the call fails. A call the total cannot
  hold is refused as `busy` before admission, as a full process is: no call is written and its
  `callId` stays free, so asking again once there is room admits it.
- **Thresholds.** When a free or background pool's `spent + held` first crosses 50%, 80% and 95% of
  its limit in a period, the crossing is written in the transaction that caused it and reported once
  for each limit it is reached under, naming the pool's kind and that limit (§10), so a raised limit
  warns again as the pool nears it and its report says which limit it crossed. (R-2)

### §5.8 The sweep

One task runs at start and every `SWEEP_EVERY`:

- a call left `reserved` by a task that is gone ends `unconsumed`;
- a call left `dispatched` by another process instance, or by a task that is gone, ends `assumed`,
  a reservation drawn from more than one grant moving through its legs in the order they were drawn
  (§5.4);
- a call's row is deleted `CALL_RETENTION` after the call ended; the budgets keep their sums. (R-9)
  A withdrawn call's row is not kept: the withdrawal deletes it at once (§5.3), as a refused
  admission leaves none.

It ends each call in a transaction of its own, which also writes the end to the sweep's outbox;
the end is reported from there (§10), so an end that a sweep cut short has committed is still
reported once. A call whose row the build cannot read, as one that names a provider or a label the
build no longer knows, stays as it is, its reservation still held, and is reported under its cause
(§10) at every sweep until a build that reads it ends it; the sweep still ends the others, and a
starting process goes on to serve. A failure of the database session itself, as a lost connection,
a restarting or read-only database or the lock's session gone, stops the sweep at that call: it
answers that cause, the calls after it wait for the next sweep, and a starting process exits rather
than serve.

The service holds a database advisory lock for as long as it runs and takes it before its first
sweep, so two processes never serve at once and a starting process never ends calls a live one owns.
A service that loses the lock's session stops admitting until it holds the lock again.

## §6 Doors

The service listens on two ports. The public port is the only one the proxy forwards to, so an
internal route cannot be exposed by a path rule.

### §6.1 Public: what a caller reaches

The public routes are served on Windmill's API origin. The proxy forwards exactly `/v1/calls/*`,
`/v1/pictures/*` and `/v1/allowance` to the service's public port, ahead of the backend's own `/v1/*` rule, and removes
the `Cookie` and `X-Windmill-Installation` headers, so no credential of the backend reaches the
service. It passes WebSocket upgrades on those paths through and logs no header. Every route takes
the pass as `Authorization: Bearer <pass>`, the WebSocket as §6.6 says, and answers
`Cache-Control: no-store, no-transform`.

| Route | Body in | Answer |
|---|---|---|
| `PUT /v1/calls/{callId}/text` | `TextRequest` (§6.2) | an event stream (§6.2) |
| `GET /v1/calls/{callId}/transcription` | a WebSocket carrying audio (§6.6) | transcript events (§6.6) |
| `GET /v1/calls/{callId}` | | `{callId, capability, state, stop, code, served, charged, endedAt}` |
| `GET /v1/calls/{callId}/result` | | the call's answer again, while it lingers (§6.4) |
| `PUT /v1/pictures/{pictureId}` | a picture's bytes (§6.7) | 204 |
| `GET /v1/allowance` | | `AllowanceResponse` (§6.3) |

- `callId` is minted by the caller from a cryptographic random source: 22 to 64 characters of
  `A–Z a–z 0–9 _ -`. Every public read is keyed by the principal and the `callId` together, and a
  `callId` that is absent or another principal's answers the same 404 `call_unknown`.
- Each call takes `?label=<label>`, naming what the caller is doing. A label the tier table lists is
  recorded as given and any other as `other`, so the labels in the ledger and the logs are a bounded
  set. The service decides nothing by a label.
- **INV-12.** The service names no product. It accepts any prompt and any tool list, and enforces
  only what §3 to §5 say about money.

### §6.2 The wire

`TextRequest`:

```json
{
  "model": "large",
  "system": ["You are…"],
  "tools": [{"name": "…", "description": "…", "input": {"type": "object"}, "strict": true}],
  "messages": [
    {"role": "user", "parts": [{"text": "…"}, {"image": {"mediaType": "image/jpeg", "data": "…"}}]},
    {"role": "assistant", "parts": [{"text": "…"}, {"toolCall": {"id": "…", "name": "…", "input": {}}}], "carry": "…"},
    {"role": "tool", "results": [{"id": "…", "content": "…", "isError": false}]}
  ],
  "output": {"maxTokens": 2000, "minTokens": 1024, "schema": null},
  "effort": "high",
  "cache": true
}
```

- A field this section does not name is refused, so nothing a caller writes passes to a provider
  unread. Also refused as `invalid_request`: a provider-hosted tool, a document or file part, an
  image by URL, a sampling parameter, a forced tool choice, more than `MAX_IMAGES` images or one that
  is not JPEG or PNG, a body nested deeper than `MAX_JSON_DEPTH`, a tool or `toolCall` name outside
  `^[A-Za-z0-9_-]{1,64}$`, a `toolCall` id empty or longer than 128 bytes, and a `tool` message
  that does not answer every `toolCall` of the assistant message before it and nothing else.
- An image part holds the picture's bytes as above, or `{"picture": "<pictureId>"}`, naming a
  picture the caller uploaded (§6.7).
- `tools[].input` is a JSON Schema. `tools[].strict`, default `true`, sends the tool to the provider
  in strict mode, where its calls match the schema; `false` sends it without, for a caller whose
  tools together pass what the provider's strict mode compiles. A model may call several tools in
  one answer. A tool's result is text.
- `carry` is an opaque string the service returned with that assistant message, sealed with a key
  only the service holds. A caller that continues a conversation SHOULD send each assistant message
  back with its `carry` unchanged: it holds what the provider needs to continue its own reasoning,
  which no caller reads. A message whose `carry` is absent, or whose seal does not verify, is rebuilt
  from its `parts`; a provider that will not continue from a rebuilt message refuses the call, which
  then costs nothing.
- `output.schema`, when present, constrains the answer to a JSON Schema.
- `effort` is `low`, `medium`, `high`, `xhigh` or `max`, default `high`. It is a hint the adapter
  applies as the served model allows. A model's reasoning tokens are output tokens and count against
  the output cap.
- `cache`, default `true`, lets the adapter place cache breakpoints (§8.1). A caller that will not
  repeat the request's beginning within minutes sends `false` and is not charged for a cache write.

A text answer is `text/event-stream`. Each event has an `id`, counting from 1, and
the service sends a comment line after every `HEARTBEAT` without one.

| Event | Data |
|---|---|
| `started` | `{callId, served, maxTokens}`: the class serving the call and the output cap admission chose |
| `text` | `{delta}` |
| `toolCall` | `{id, name, input}`, whole, once its input is complete and parses, for a call the next request can carry back |
| `ended` | `{stop, message, charged, allowance}` |
| `failed` | `{code, charged, allowance}` |

- `stop` is `completed`, `tool_calls`, `truncated` (the output cap was reached) or `declined` (the
  provider refused to answer).
- A caller acts on a tool call only after `ended` with `stop: tool_calls`. A `toolCall` event before
  that says what the model is doing and promises nothing.
- The service delivers only a tool call the next request can carry back: its id and name are ones
  a request takes, and its input nests at most `MAX_JSON_DEPTH` − 6 levels, the six the next request
  holds it in. An answer holding any other tool call, whole or cut short by the output cap, sends
  no event for that call or after it and ends `failed` with `provider_failed`, settled from its
  usage (§7).
- `message` is the assistant message to append, with its `carry`. It holds whole parts only: a tool
  call the output cap cut short is left out.
- `charged` is what the call cost its principal, and null when the settlement could not be written
  before the answer was due (§5.4).
- `failed` carries `provider_rejected` when the provider refused the request as malformed,
  `provider_unavailable` when it was unreachable or busy, and `provider_failed` when the provider
  began and its answer did not arrive whole, stopped for a reason §8 does not map, passed a bound
  (§8.1) or held a tool call the service does not deliver.

An answer that breaks, or arrives without a `code`, as an answer cut by the network edge does, means
one thing to a caller: ask for the same `callId` again (§6.4).

### §6.3 Refusals and the allowance

A request refused before dispatch answers a status and `{code, allowance}`; a live session's
refusals arrive as §6.6 says. `allowance` is null when
the service cannot know it, on a 401 and on `accounting_unavailable`; on `rate_limited` and `busy`,
and on `invalid_request` for a `callId` of the wrong form, which it answers without reading the
ledger; and on every refusal of background work (§3), which has none. A caller branches on `code`,
never on the status.

| Status | Codes |
|---|---|
| 400 | `invalid_request`, `provider_rejected` |
| 401 | `pass_missing`, `pass_signature`, `pass_audience`, `pass_malformed`, `pass_expired` |
| 403 | `funding_required`, `device_bound` |
| 404 | `call_unknown` |
| 409 | `conflict` |
| 410 | `result_gone`, `picture_gone` |
| 413 | `too_large` |
| 429 | `subject_exhausted`, `free_month_exhausted`, `free_day_exhausted`, `background_exhausted`, `concurrency_exhausted`, `rate_limited` |
| 503 | `busy`, `paused`, `accounting_unavailable`, `provider_unavailable` |

The provider codes can arrive before admission when the counting door rejects the request or its
credentials, when a text call fits no budget only under the byte ceiling of a failed count (§5.3),
or when the selected capability has no configured provider. Such a refusal has no
call row and spends nothing.

`AllowanceResponse` is `{tier, period, limit, used, reserved, remaining, resetsAt, budgetResetsAt,
code, capabilities}`:

- `period` is `lifetime`, `calendar_month_utc` (a free account, and an owner grant) or
  `billing_period` (a subscription grant); `resetsAt` is null for a lifetime.
- A `one` account's allowance reads every grant in force (§5.5): `limit`, `used` and `reserved` are
  their sums, and `remaining` sums what each grant has left, its `amount − spent − held` or 0 for a
  grant past its amount. So `remaining` is `limit − used − reserved` plus `spent + held − amount` for
  each grant past its amount, and a grant a settlement's or a correction's excess took past its
  amount hides no room another grant has. Its `code` is `subject_exhausted` exactly when
  `remaining` is 0.
- A `one` account's `resetsAt` is the expiry of the soonest-expiring subscription grant in force, or
  of the soonest-expiring grant when none in force is a subscription: the instant something comes
  back, a renewal or the next owner grant, since no owner grant is funded while a grant is in force.
  `period` is that grant's.
- `code` is `ok`, or the first refusal, in admission's order and with its codes, that does not
  depend on the call: a gate the principal fails, else the first budget with nothing left. A call
  can still be refused, or refused with an earlier code, when a budget has less room than its
  reservation or its provider's fuse is open. `budgetResetsAt` is when the budget that code names
  returns: the end of the UTC day or month for a free pool, the end of the principal's own period
  for its own budget, `resetsAt` for a `one` account's grants, and null for every other code.
- `capabilities` is `{text: {large, medium, small}, transcription}`: for each class, the class that
  would serve it, and whether the tier has transcription.
- A positive `remaining` does not promise that a given call fits; its least reservation may be
  larger. A `one` account's call draws across every grant in force (§5.5), so it is refused
  `subject_exhausted` only when it needs more than they hold together.
- No answer states a shared budget's amounts. The output cap admission chose is the one thing a
  caller can infer from: it is never more than the budgets held.

### §6.4 Asking again

A caller that lost an answer asks for the same `callId` again. While the answer lingers it is
returned without a second charge. A live session is the exception, and §6.6 says what its caller
does.

- A `PUT` for a `callId` the principal has used is answered from the existing call when it names the
  same capability, and with `conflict` otherwise. Its body is not read. It bypasses the fuse, the
  call-start rate and the principal's new calls arriving (§5.7), and is counted against the separate
  read rate.
- `GET /v1/calls/{callId}/result` answers the call's result in its original form: the event stream
  from `?after=<id>` on. While the call is still running, the stream continues live. A call has one
  live reader: a new one takes the place of the last.
- A result lingers in memory for `RESULT_LINGER` after its call ends. Each principal's lingering
  results are bounded by `LINGER_PER_PRINCIPAL` and all of them by `LINGER_TOTAL`, oldest first out,
  so one principal cannot push out another's. After that, and after a restart, the answer is 410
  `result_gone`: what the call cost was paid, and its answer is lost. The call's state, cost and
  failure code stay readable at `GET /v1/calls/{callId}`.
- A call still `reserved` whose answer the service does not hold, as one whose admission is being
  withdrawn (§5.3), was never sent and costs nothing. Asking for it again answers
  `accounting_unavailable`, and the caller asks again under a new `callId`.
- A reader of a result that is slow or gone never slows the read from the provider (INV-8). A live
  session's caller can (§6.6).
- **INV-13.** Prompts, messages, tool inputs and results, images, audio, transcripts and every
  provider answer live in the service's memory only. A request's content is dropped once it is sent;
  an answer's, when its linger ends; a picture a caller uploaded, when its hold ends (§6.7). None is written to the database, a log line, a Sentry report, a
  core file or any other store, and none is sent anywhere but to the provider that counts or serves
  the call.

### §6.5 Internal: the ledger's doors

Reached only on the container network. Each route opens to the bearer secrets its row names and to
no other. Funding and operating take different secrets, so whatever funds grants cannot correct a
call. The reader secret, `AI_READER_SECRET`, opens the budgets door alone, so whatever reads the
shared budgets can neither read a principal's ledger nor move money; it is optional, and unset or
empty it opens nothing. The backend's grant sweep holds the funding secret and is the grant routes'
one caller (I-7); the reader secret is for the [analytics service](analytics-service.md) (§3.1).

| Route | Secret | Purpose |
|---|---|---|
| `PUT /internal/v1/grants/{reference}` | funding | Fund (§5.5). |
| `POST /internal/v1/grants/{reference}/close` | funding | Close. |
| `POST /internal/v1/grants/{reference}/reopen` | funding | Reopen. |
| `GET /internal/v1/principals/{kind}/{id}` | operator | The principal's budgets, grants, bindings and calls. |
| `GET /internal/v1/calls/{id}` | operator | One call by the service's own `id`, with its principal. |
| `GET /internal/v1/calls?state=&since=&callId=&before=` | operator | The calls that ended in a state since an instant, or that carry a caller's `callId`. |
| `GET /internal/v1/budgets` | operator or reader | The shared budgets of every period the ledger keeps, each provider's fuse and the background hour. |
| `POST /internal/v1/calls/{id}/correct` | operator | State what an `assumed` call really cost, up or down. The budgets it was pinned to move by the difference; a call drawn from more than one grant moves it through its legs in order (§5.4). |

Fund takes `{"accountId":"…","plan":"one","period":{"start":0,"end":1}}`, with epoch
milliseconds for the period. Close takes `{"closedAt":0}`; Reopen has no body. Their response is
`{"outcome":"ok"}`, `replay`, `conflict` or `not_found`. Correct takes an exact decimal string,
`{"charged":"0.01"}`, and returns the call's `state`, `charged` and whether it was a `replay`.

Call lists return at most 1,000 rows in descending service-ID order. `nextBeforeId` is null at the
end, otherwise pass it as `before` to fetch the next page. Principal inspection uses the same
pagination for its `calls`; its budgets, grants and installations are returned independently of
that cursor. `before` is a positive service call ID; `since` is epoch milliseconds.

The shapes of both doors are golden fixtures in `packages/api-contract/ai/`, one example per state
a caller must handle. The service checks itself against them, and so does every caller.

### §6.6 The live transcription door

Transcription is live: the caller streams a microphone and reads text while the person is still
speaking. `GET /v1/calls/{callId}/transcription` is a WebSocket of the subprotocol `wm-live.v1`. The
pass travels as `Authorization` or, from a client that cannot set that header on a WebSocket, as a
second offered subprotocol. Both at once, or a pass without `wm-live.v1`, is `pass_malformed`. The
service answers `wm-live.v1` alone.

A pass that fails is refused with its status before the upgrade (§4). Every other refusal comes
after it: once the pass verifies, the service accepts the upgrade, runs steps 2 to 5 of §7, checks
the fuse and admits the call with its first slice (§5.3). A refusal is then its first message,
`failed`, followed by a close. Its `code` is `invalid_request` for a `callId` of the wrong form,
`conflict` for one already used, `rate_limited`, `busy`, `accounting_unavailable`,
`funding_required`, `concurrency_exhausted`, `subject_exhausted`, `paused`, or
`provider_unavailable` when no provider is configured. After `concurrency_exhausted`, `subject_exhausted`, `funding_required` or `paused`,
nothing was admitted and the `callId` may be offered again. After any other first failure the
caller uses a new `callId`, whatever `charged` says: the call may have been admitted and its
`callId` spent, as when it could not be marked `dispatched`, or when an admission that outran its
deadline could not be withdrawn either (§5.3). A browser cannot read why an upgrade was refused, so
a caller whose connection does not open fetches a new pass and tries once more. An admitted call is
marked `dispatched`, the service opens one session with the provider within `LIVE_OPEN`, and it
sends `started`.

| From the caller | Meaning |
|---|---|
| a binary frame | Audio: 16-bit little-endian PCM, mono, 24 kHz, a whole number of samples, at most `MAX_AUDIO_FRAME` |
| `{"type": "context", "keywords": […]}` | Before the first audio: words likely to be said |
| `{"type": "commit"}` | The person paused: finish this turn |
| `{"type": "end"}` | The session is over |

A caller sends one of these at least every `LIVE_QUIET` from its first audio frame until its `end`.
A session that has received a first audio frame and then none of these for `LIVE_QUIET` of time in
which the service was ready to read is cut `went_away`. Before the first audio frame only `LIVE_IDLE`
and the heartbeat apply, and a control message does not start the clock. The service is not ready to
read while a frame waits for its slice or for `LIVE_BURST`, while it writes to the provider, and
while it waits to hand a message to the caller's connection; that time does not count, and after a
frame's wait the caller has the whole of `LIVE_QUIET` again.

`LIVE_QUIET` is tied to the caller's own check. A caller that checks its connection once every
interval, and gives the session up when a check has had no answer by the next one, has given a
stalled session up within two intervals. `LIVE_QUIET` is longer than twice Journal Talk's
`LIVENESS`, so the phone gives up first, and the AI contract's check fails when it is not.

Every message the service sends is a JSON text frame with a `type` and the fields beside it:

| To the caller | Fields |
|---|---|
| `started` | `{callId, remainingSeconds}`: the audio the budget can hold now |
| `text` | `{turn, delta}`: words of a turn, as the person speaks them |
| `turn` | `{turn, text}`: the final text of a finished turn |
| `ended` | `{stop, code, text, seconds, charged, allowance}` |
| `failed` | `{code, text, seconds, charged, allowance}` |

The service sends its messages in order and drops none. It queues up to 32 for the caller's
connection; once 32 are waiting it waits for room, and reads nothing more from the caller or the
provider meanwhile. A write of one message to the caller that does not finish within 2 s ends the
session `went_away`.

Turns:

- The caller detects pauses and commits; the model does not. A commit with no audio since the last
  is dropped, and one with less than `MIN_TURN` of audio waits until that much has been forwarded. A
  turn that reaches `MAX_TURN` of audio is committed by the service. Turns are numbered in the order
  they were committed, and a `turn` message may arrive after text of the next turn has begun.
- Any other frame, a field this section does not name, an empty or odd-length audio frame, and one
  above `MAX_AUDIO_FRAME` end the session as `failed` with `invalid_request`.
- A WebSocket ping from the caller is answered with a pong and counts for nothing: it is not audio
  and keeps no session open. The service answers a ping when it next reads the socket. It reads
  nothing while a frame waits for its slice or for `LIVE_BURST`, while it writes to the provider and
  while it waits to hand a message to the caller, so a ping sent then waits with it. Once the session stops taking audio, after `end` or a cut, the service reads and
  discards every frame until it has sent its last message and the caller has closed, or for at
  most 3 s after that message, so pings are answered there too, nothing it reads is forwarded, and
  the connection closes without a reset.

Money:

- The service counts the audio it forwards, by its bytes, and forwards none beyond what the call has
  reserved. A frame that would cross into a slice not yet reserved waits for that reservation; the
  service reads nothing more from the socket meanwhile.
- A further slice is drawn from the grants in force at the instant it is reserved (§5.5), and only
  while the provider's fuse is closed. A session open when its grant expires, is closed or runs out
  of room goes on while other grants of the account have room: its next slice draws on them, one
  slice spanning two grants where the first holds only part of it, and the call is pinned to each
  grant a slice drew on, while what earlier slices reserved stays with the grants it came from
  (§5.4). A session whose next slice finds no grant in force, as at the end of the last funded one,
  ends `funding_required`; one whose grants in force together have less left than the slice ends
  `subject_exhausted`. With each slice the session's cost so far is written as `spent`, so the
  ledger and the fuse see a long session as it runs and not only at its end.
- The service forwards no more audio than the time since `started` plus `LIVE_BURST`, and reads no
  faster. A recording cannot be pushed through at many times its speed.
- `seconds` on `ended` and `failed` is the audio forwarded, which is what `charged` pays for. Audio
  the caller sent after that was not transcribed.

How a session ends. `stop` is `completed` when the caller sent `end`, and `cut` otherwise, with the
reason in `code`:

| `code` | The session was cut because |
|---|---|
| the refusing check's code, as `subject_exhausted` or `funding_required` | the next slice could not be reserved |
| `paused` | the provider's fuse opened |
| `session_limit` | it reached `MAX_SESSION` |
| `idle` | no audio arrived for `LIVE_IDLE`, or `LIVE_SILENT` of audio produced no text |
| `went_away` | the caller closed or its connection dropped, a write of one message to it did not finish within 2 s, it sent nothing for `LIVE_QUIET` after its first audio frame, or it answered no ping within `LIVE_PONG` |
| `restarting` | the service was told to stop |

The service then commits what it forwarded, waits up to `LIVE_CLOSE_WAIT` for the last turns, closes
the provider's session, settles (§5.4) and sends `ended` with the whole transcript in turn order. A
turn whose final text did not arrive in time is given as the words received for it.

A session ends as `failed` instead:

- with `busy`, `accounting_unavailable` or `conflict`, when the admitted call could not be marked
  `dispatched`; the call ends `unconsumed`, so `charged` is `0`, and its `callId` is spent;
- with `provider_unavailable`, when the provider's session did not open; the call ends `unconsumed`,
  so `charged` is `0`, and its `callId` is spent;
- with `provider_failed`, when that session broke, or a committed turn's final text did not arrive
  within `TURN_WAIT`;
- with `accounting_unavailable`, when the next slice could not be written within `LIVE_EXTEND`, or
  the ledger refused it for a reason other than the checks the table above names, which is
  reported.

In the last two the call ends `settled` at the audio forwarded, and `text` holds what arrived.

Afterwards:

- A live session cannot be resumed, and a second connection for its `callId`, open or ended, is
  `conflict`. Its last message lingers as any answer does (§6.4): `GET /v1/calls/{callId}/result`
  returns it once the session has settled and stored it, and answers `conflict` until then. A
  caller that lost the connection, or closed it before the last message, reads it there and starts
  a new call to go on. Only a caller that waits for `ended` or `failed` before it closes is sure to
  receive the last message on the socket.
- The service pings the caller after every `HEARTBEAT` in which it sent nothing.
- A live session holds one of its principal's calls in flight while it is open. The process carries
  at most `LIVE_SESSIONS_MAX` of them, counted apart from `CALLS_IN_FLIGHT_MAX`; beyond that a new
  one is `busy`.

### §6.7 Pictures a caller uploads

A conversation that holds a picture sends it in every round. So that a device uploads it once, the
service holds a picture for a short time. (R-12)

`PUT /v1/pictures/{pictureId}` takes the pass, a `Content-Type` of `image/jpeg` or `image/png`, and
the picture's bytes, at most `MAX_PICTURE`. The caller mints `pictureId` as it mints a `callId`. The
answer is 204. A `pictureId` the principal already holds answers 204 and keeps the bytes it has.

- A picture is held in memory, keyed by the principal and the `pictureId`, until `PICTURE_HOLD` has
  passed since it was uploaded or last named by a call. Each principal's pictures are bounded by
  `PICTURES_PER_PRINCIPAL` and all of them by `PICTURES_TOTAL`, oldest first out. A restart loses
  them all. None is written anywhere (INV-13).
- A text request names one in an image part (§6.2). It counts toward `MAX_IMAGES` and toward the
  reservation as a picture sent inline does.
- A request that names a picture the service does not hold is refused before admission as 410
  `picture_gone`. It costs nothing, and its `callId` may be used again: the caller uploads the
  picture and sends the request once more.
- An upload calls no provider and costs nothing. It counts as a read (§5.7), and is refused as
  `too_large` above `MAX_PICTURE`, as `invalid_request` when it is not a JPEG or a PNG, and as
  `rate_limited` or `busy`.
- A picture is read only by the principal that uploaded it.

## §7 One call, in order

A call is a fixed pipeline. Each step either passes or ends the request with one code. A live
session runs steps 1 to 5 and then §6.6.

1. Read the headers within `HEADER_DEADLINE`. Verify the pass (§4).
2. Pass the principal's gate of `PUTS_PER_MINUTE` (§5.7). Check the `callId`'s form; one of the
   wrong form is refused as `invalid_request` without reading the ledger.
3. Record a binding (§5.6) and open an owner grant when one is due (§3). Look the `callId` up for
   the principal: a known one leaves the pipeline here (§6.4). An unknown one is brought to
   admission, first waiting for another of the principal's requests that is still bringing the same
   `callId` and then looking it up again (§5.7).
4. Check the load (§5.7).
5. Resolve the tier and check the call-start rate (§5.7). Check that the tier has the capability and
   that the principal's allowance does not already answer a refusal (§6.3). Nothing of the body has
   been read.
6. Read the body within `BODY_DEADLINE`, in the bytes arriving bodies share (§5.7). One that
   declares more than `MAX_TEXT_BODY` is refused as `too_large` before any of it is read, and one
   that grows past it as it arrives. One that does not arrive whole is refused as
   `invalid_request`. One still arriving when the service begins to stop is refused as `busy`.
   Validate it (§6.2).
7. Build the provider's request. Count its input and compute the reservation (§5.3).
8. Check the provider's fuse (§5.7) and reserve the answer's kept bound among the answers being read
   (§5.7).
9. Take the call's place in the process (§5.7) and admit (§5.3), which looks the `callId` up again
   under its lock.
10. Mark the call `dispatched` and send it.
11. Stream each event to the caller and into the call's lingering result.
12. At the provider's last event, settle from its usage (§5.4), then send `ended`.
13. Write the call's log line (§10).

Where a dispatched call ends:

| What happened | End | The caller sees |
|---|---|---|
| The provider answered, with usage the price book can price | `settled` | `ended` |
| No byte of the request was written, or the provider answered an error status before any event | `unconsumed` | `failed`: `provider_rejected` for a refused request, else `provider_unavailable` |
| The answer arrived whole and its usage is missing or cannot be priced | `assumed` | `ended`, charged its reservation |
| Anything else: the stream broke, the reply could not be read, the time ran out | `assumed` | `failed`, `provider_failed` |
| The provider stopped for a reason §8 does not map, or the answer passed a bound (§8.1) or held a tool call §6.2 does not deliver, and the rest of its stream stated its usage | `settled` from its usage | `failed`, `provider_failed` |
| The settlement could not be written within `SETTLE_RETRY` | `settled` once the database returns | `ended`, `charged` null |
| The ledger refused the settlement `SETTLE_REFUSALS` times | `assumed` | `ended`, charged its reservation |
| The service stopped mid-call | `assumed`, by the sweep | the connection closes |

A call is never sent twice, so a caller that wants another attempt mints a new `callId`. A live
session's ends are §6.6's.

On `SIGTERM` the service refuses new calls as `busy`, a body still arriving among them, goes on
serving results, ends each live session (§6.6) and waits for it to send its last message, and lets
the other calls in flight finish for `DRAIN`, which is longer than every `CALL_TIMEOUT`. The
container's stop grace is longer than `DRAIN`, and a check in CI holds the two together, so a
deploy cuts no request short.
A live session it ends pays only for the audio it carried.

## §8 Providers

Each provider is one adapter that turns a call into that provider's request and its answer into
events and a usage statement. The keys are the service's alone, and once the backend's are deleted
(I-8) no other process can reach a provider. An adapter sends a provider nothing that names a
principal.

### §8.1 Text: Anthropic

- The adapter sends `POST /v1/messages` with a pinned API version, streaming. The input count of
  §5.3 comes from `POST /v1/messages/count_tokens` on the same request. Read on Anthropic's
  documentation on 2026-11-14: a count is not billed, has a rate limit of its own, and is an estimate
  that can differ from the billed input by a small amount, which `COUNT_MARGIN` and §5.4 cover. Read
  on 2026-12-04: that rate limit is the organization's, 5,000 requests a minute on the lowest
  standard tier, and may be enforced over intervals as short as a second; a 429 may carry
  `retry-after` in seconds.
- Each count has `COUNT_DEADLINE` from its start, and within it the adapter, in this order:
  - lines counts up and sends them one at a time, no closer together than `COUNT_PACE`, which keeps
    the service under the lowest standard tier's limit. A count takes a place in the line only when
    its turn leaves `COUNT_ROOM` before its deadline for the answer, and a principal holds one
    place; any other count falls back at once. A count abandoned before its turn gives its place
    back. The principal is held in memory for its place and never sent;
  - on a 429, holds every count not yet sent until its `retry-after`, at most `COUNT_HOLD_MAX`, and
    asks once more through the same line when that still leaves `COUNT_ROOM`;
  - otherwise falls back to the byte ceiling of §5.3, the last resort. Text keeps one token a
    byte; a tighter ceiling for text is used only once a proof that it holds for any UTF-8 input is
    written here.
- The byte ceiling leaves out an image's base64 data and adds the model's `image_token_ceiling`
  instead, because an image's tokens are bounded whatever its encoded size. Read on Anthropic's
  vision documentation (platform.claude.com/docs/en/build-with-claude/vision, "Resolution and token
  cost") on 2026-12-05: an image costs ⌈width / 28⌉ × ⌈height / 28⌉ visual tokens, counted after it
  is downscaled to fit its model's long-edge and visual-token limits, which are 2,576 px and 4,784
  tokens for Claude 4.7 and later models and 1,568 px and 1,568 tokens for all others. The cost
  depends on the pixels the model sees and not on the bytes that carry them, so the data adds no
  text tokens. `claude-opus-5` and `claude-sonnet-5` are later than Claude 4.7 and their profiles
  hold 4,784; `claude-haiku-4-5` is not and its profile holds 1,568. Read on the token-counting
  documentation the same day: a count takes images sent as base64, the only form the adapter sends.
  The adapter sets no `transformations` on an image and sends images only in user turns, so the
  provider downscales an oversized image rather than rejecting it, and the image block's other
  bytes stay counted one token a byte.
- A count that did not come from the first answer is named on its request's line as `count_door`
  (§10): `retried` when the second answer counted it, and for a fallback `rate_limited` (a 429 with
  no `retry-after`, a hold that leaves no room before the deadline, or a second 429), `paced` (no
  place in the line with room before the deadline, or a principal's second place), `deadline` (no
  answer before the deadline) or `unavailable` (any other failure).
- An answer is read up to two bounds its `max_tokens` sets, and one that passes either fails as
  `provider_failed`. Past a bound the adapter drops what it kept and keeps nothing more of the
  answer, but reads the rest of its stream, a frame at a time within `MAX_PROVIDER_FRAME`, for its
  usage and stop reason, so the call settles from its usage (§7). Its stream is read up to
  `max_tokens` × `ANSWER_BYTES_PER_TOKEN` + `ANSWER_BYTES_BASE` bytes, never more than
  `MAX_PROVIDER_RESPONSE`, and what is kept of it — each block's start, its text, a tool's input,
  reasoning and its signature — up to `max_tokens` × `ANSWER_CONTENT_BYTES_PER_TOKEN` +
  `ANSWER_CONTENT_BASE` bytes, never more than the stream's bound. A tool's input is counted twice,
  by its bytes as they arrive and, before it is parsed, by the form it is parsed into: each `[`,
  `{`, `,` and `:` outside a string counts 64 bytes, twice the 32 bytes of a parsed value, since an
  array may hold twice its length; a member, opened by `{` or `,` and again by `:`, counts 128 for
  the 56 bytes its key and value take in a map's node, which may be half empty. Read on Anthropic's
  streaming documentation (platform.claude.com/docs/en/build-with-claude/streaming) on 2026-12-05:
  text, thinking and a tool's input arrive in `content_block_delta` events, its raw example sends
  one token an event, its other examples write the same events with a space after each colon and
  comma, and a stream may hold any number of `ping` events. The largest frame, an `input_json_delta`
  at a three-digit index in the spaced form, is 139 bytes, so one token an event at 256 bytes leaves
  117 bytes for the token's text, JSON-escaped, twice for a tool's input. The base covers the events
  that carry no token: the message's start, its blocks' starts and stops, its last delta and stop,
  pings and an error. Most of a stream is framing the service drops; what it keeps is the tokens'
  text. A token is about 3.5 English characters (Anthropic's glossary, read 2026-12-05, fewer on the
  tokenizer of Claude 4.7 and later), code and a tool's input are ASCII text alike, and a CJK
  character is 3 bytes of UTF-8 and an emoji 4, so an answer keeps well under 8 bytes a token. 32 a
  token is four times that, and the 16 KiB base holds the blocks' starts beside a short answer.
- A tool call is judged by §6.2's rule when its block stops, its input by its bytes before they are
  parsed. A frame nested deeper than a tool's input may be, plus the event and its `content_block`
  around it, is not parsed; the adapter reads only its event name and the type of the block it
  starts. A `content_block_start` of a `tool_use` block, whose input is the one thing that nests
  that deep, is read as a call past the bound. Any other such frame is one the provider broke: the
  answer fails `provider_failed` as a protocol fault and counts toward `provider.failing` (§10).
  From a call the service does not deliver, or past a frame it does not parse, the adapter keeps
  and passes on nothing more of the answer and reads the rest of its stream for its usage and stop
  reason, as past a bound.
- With `cache` on, it places a five-minute cache breakpoint after the tools and system prompt and one
  at the end of the conversation so far, and no other kind.
- Each model in the tier table has a profile saying how it takes reasoning and effort; the adapter
  shapes the request by it. Reasoning blocks travel only inside `carry`, and a `carry` whose seal
  verifies is sent as it is whatever model serves the call.
- Usage is read from the stream: input and cache counts from `message_start`, the output count from
  the last `message_delta`. Each count is priced at its own rate in the price book. A cache read's
  rate is not one fraction of the input rate across models, and some models charge a long prompt at
  a higher rate, so the book states each.
- `stop_reason` maps to `stop`: `end_turn` to `completed`, `tool_use` to `tool_calls`, `max_tokens`
  to `truncated`, `refusal` to `declined`. A declined call is settled like any other. The adapter
  asks the provider for no fallback model, since a fallback changes the price.
- An error status read before any stream event ends the call `unconsumed`: 400, 413 and 422 as
  `provider_rejected`, every other as `provider_unavailable`. A 401, 402 or 403 from the provider is
  reported at once, since the key or the account is at fault.

### §8.2 Transcription: OpenAI

Transcription runs live on `gpt-live-transcribe`, called at OpenAI. No language is named to it: the
model decides what it hears (R-6). Read on OpenAI's documentation on 2026-11-14:

| Model | Door | Billed by | Shutdown |
|---|---|---|---|
| `gpt-live-transcribe` (this service) | a Realtime transcription session | audio duration: $0.017 a minute | none published |

The provider documents no idempotency key, no way to read one past request's cost, and nothing on
what a request costs when its caller disconnects (INV-7, INV-8).

Transcription, as the provider documents it:

- The adapter opens `wss://api.openai.com/v1/realtime?intent=transcription` with the service's key
  and configures a transcription session on `gpt-live-transcribe`, with the delay setting the tier
  table names. Audio is appended as it arrives and a turn is finished by a commit. The model detects
  no turns itself. Text arrives while audio is still being appended, and a turn's final transcript
  after its commit; final transcripts of different turns may arrive out of order.
- A session accepts 24 kHz mono 16-bit PCM and lasts at most 60 minutes. `MAX_SESSION` ends one
  sooner.
- The price is by audio duration, and the provider's bill states the rule its pages do not: the
  audio a session forwards, each committed turn rounded up to a whole second, silence included. The
  service's own count (§5.4) is that rule, so its charge is the bill. On 2026-12-05 nine production
  sessions came to 177 s: a short turn, eighteen turns over a minute, twelve one-second turns, 30 s
  of silence, a session ended without a commit, a dropped connection and three languages. OpenAI
  billed them $0.0501499997, and the ledger charged $0.050150002. A turn is never shorter than
  `MIN_TURN`, and the reservation is in whole minutes.
- The session accepts no compressed audio, so a caller sends about 48 kB a second.
- A list of expected languages is an optional hint, and the adapter sends none. The provider's pages
  do not say how well a language nobody announced, or a change of language within a session, is
  recognised; that is found out by speaking to it (R-6).
- The provider recommends, and does not require, an identifier of the end user on a session; the
  adapter sends none. It keeps what a Realtime session carried for 30 days for abuse monitoring and
  does not train on it. Zero data retention exists for the account and is not arranged (R-11).

There is no fallback provider (R-6). While the provider is down or its fuse is open, transcription
is unavailable and Talk says so.

## §9 Structure

```text
services/ai/
  Cargo.toml              the workspace
  ARCHITECTURE.md         what is built, the dependency rule and how it is checked
  config/
    tiers.toml            the tier table (§3)
    prices.toml           the price book (D-8)
  crates/
    domain/               D-1…D-12, the reservation, admission, settlement, grants, the fuse; no I/O,
                          no async
    providers/            one module per provider: its request, its count, its stream, its usage
    storage/              Postgres: calls, budgets, grants, bindings, threshold crossings
    server/               the composition root: both listeners, pass verification, the lingering
                          results, the sweep, configuration
  tools/
    pass_signer/          signs passes; never linked into the service
  migrations/
  tests/
    vectors/              admission and settlement stories with the budgets they must leave
```

`domain` depends on no other crate. `providers` and `storage` depend on `domain` and not on each
other. The clock, each provider's base URL and the pass keys are constructor arguments, so the whole
pipeline runs in tests against a provider the test plays, with no network.

Storage is a database of its own, `windmill_ai`, in the host's Postgres with its own role, which no
other service's role can read. It holds ids, labels, counts, instants, money, each call's `callId`
and each call's provider request id, and nothing else (INV-13). A provider request id leads to what
the provider itself kept of the call; it is deleted with the call's row.

Content never reaches a place that prints. The types that hold it implement neither `Debug` nor
`Display`; an error crossing a boundary carries a code and never a message built from a request;
Sentry is given static names and no request, header or URL; and the container writes no core file.
One test plants a marker in every content field of every door, and in the `callId`, and searches the
logs, the Sentry envelopes and a database dump for it; only the `callId` column may hold it.

- **INV-14.** Every call records the tier it was admitted under, the class asked for, the model that
  served it, the price book's version, the provider's counts and request id or, for a live session,
  the seconds of audio forwarded and the number of turns, and its cost, with the earlier amount when
  an operator corrected it. A `settled` charge can be recomputed from them.
- **INV-15.** Between a caller's request and its answer the service makes no request to the backend
  or the subscription service, and its public door holds no credential of either. With both down it
  admits, sends and settles as before, for as long as callers hold passes.

Configuration, with the values the service ships with:

| Name | Value | Name | Value |
|---|---|---|---|
| `PASS_MAX_LIFETIME` | 10 min | `CALL_TIMEOUT` | 600 s |
| `PASS_SKEW` | 60 s | `DRAIN` | 660 s; container stop grace 720 s |
| `PASS_MAX_LENGTH` | 2,048 characters | `HEARTBEAT` | 15 s |
| `HEADER_DEADLINE`, `BODY_DEADLINE` | 10 s, 60 s | `RESULT_LINGER` | 10 min |
| `MAX_TEXT_BODY`, `MAX_AUDIO_FRAME` | 8 MiB, 64 KiB | `LINGER_PER_PRINCIPAL`, `LINGER_TOTAL` | 16 MiB, 256 MiB |
| `MAX_IMAGES`, `MAX_JSON_DEPTH` | 8, 64 | `SETTLE_RETRY`, `SWEEP_EVERY` | 30 s, 60 s |
| `COUNT_MARGIN` | 2% and 64 tokens | `HOURLY_FUSE` | $20 a provider |
| `CALLS_IN_FLIGHT_MAX`, `ARRIVALS_PER_PRINCIPAL` | 256, 4 | `OWNER_GRANTS_MAX` | 25 a month |
| `CALL_RETENTION` | 90 days | `COUNT_DEADLINE` | 2 s |
| `COUNT_PACE`, `COUNT_ROOM`, `COUNT_HOLD_MAX` | 12.5 ms, 500 ms, 60 s | | |
| `READS_PER_MINUTE` | 120 | `LIVE_SLICE` | 60 s of audio |
| `MAX_SESSION`, `LIVE_IDLE` | 55 min, 60 s | `MAX_TURN`, `MIN_TURN` | 60 s, 1 s of audio |
| `LIVE_OPEN`, `LIVE_EXTEND` | 10 s, 5 s | `LIVE_CLOSE_WAIT`, `TURN_WAIT` | 10 s, 30 s |
| `LIVE_BURST`, `LIVE_SILENT` | 10 s, 180 s | `LIVE_QUIET`, `LIVE_PONG`, `LIVE_SESSIONS_MAX` | 5 s, 20 s, 64 |
| `MAX_PICTURE`, `PICTURE_HOLD` | 2 MiB, 30 min | `PICTURES_PER_PRINCIPAL`, `PICTURES_TOTAL` | 8 MiB, 256 MiB |
| `PUTS_PER_MINUTE` | the highest tier's calls a minute + `READS_PER_MINUTE` | `ARRIVING_BYTES`, `ARRIVING_SHARE` | 128 MiB, 16 MiB |
| `WAITING_PER_PRINCIPAL`, `WAITING_BOUND` | 8, `BODY_DEADLINE` + 5 s | `SETTLE_REFUSALS` | 3 |
| `PROVIDER_TROUBLE_WINDOW`, `PROVIDER_TROUBLE_CALLS` | 5 min, 5 | `PROVIDER_TROUBLE_PERCENT` | 50% |
| `ANSWER_BYTES_PER_TOKEN`, `ANSWER_BYTES_BASE` | 256 B, 64 KiB | `ANSWERS_TOTAL`, `MAX_PROVIDER_RESPONSE` | 24 MiB, 16 MiB |
| `ANSWER_CONTENT_BYTES_PER_TOKEN`, `ANSWER_CONTENT_BASE` | 32 B, 16 KiB | | |

## §10 Observability

- Every call logs one structured line when it ends, and so does every request refused after the
  pass verified, but for the two counted below: operation `call.text` or `call.transcription`, the
  service's call `id` when the call was admitted, the caller's `label`, `client`, the deployment,
  tier (`background` for background work), class asked and served, end state or refusal code,
  `stop`, duration, the reservation, the provider's counts or the seconds of audio forwarded, its
  HTTP status, its error type mapped to a fixed list, the provider's request id, and the cost. A
  request the provider refused (`provider_rejected`, at the count or the call) adds `refusal`: the
  reason read from the provider's error body and mapped to a fixed list (`schema_too_complex`,
  `too_many_strict_tools`, `too_many_optional_parameters`, `too_many_union_parameters`,
  `schema_unsupported`, `prompt_too_long`, `max_tokens`, `invalid_request_other`,
  `request_too_large`, `unparsed`). The provider's error text is never kept. A text call that held a
  tool call the service does not deliver (§6.2) adds `tool_fault`: `tool_depth`, `tool_id_length`
  or `tool_name`; never the name the model wrote or its input. A text call's line, and the line of
  a refusal that follows its count, add `count_door` when the input count did not
  come from the provider's first answer (§8.1). A `busy` or `rate_limited` refusal after the count
  and before admission has no line of its own, so its `count_door` is not recorded; it is counted
  with the others below; a refusal for the answers being read is one of these. A call refused `busy`
  after admission because the service is stopping ends `unconsumed` with its line and is counted
  too, on either door.
  A `paused` refusal adds `ceiling`: `fuse` or `background_hour`. An `invalid_request` adds
  `reason` `body_broken` for a body that did not arrive whole and `call_id` for a `callId` of the wrong form. A live session cut `went_away` adds `went_away`:
  `closed` when its connection closed or dropped, `unread` when a write of one message to it did not
  finish within 2 s, `unanswered` when it answered no ping within `LIVE_PONG`, `quiet` when it sent
  nothing for `LIVE_QUIET` after its first audio frame. A `quiet` cut adds `late_frames`: the audio
  frames and messages the service read and discarded after the cut, until the caller closed or for
  at most 3 s after the last message; its line is written once that count is known. 0 means nothing
  arrived in that time, from a caller that had gone or one still stalled; more means the caller was
  still sending, as a stalled phone is and as one is that had already given the session up and is
  bridging. A cut the phone did not expect shows only on the phone's side, as a take the service
  ended with `went_away`. Every call's line carries `legs`: how many legs its money moved through,
  one more each time its reservation went on from one grant to another (§5.4), so a slice adds one
  leg for each grant it moves on to. It counts legs, not grants: a session that went from one grant
  to another and back counts three.
- A request refused before or at the pass, and one refused as `rate_limited` or `busy`, is counted by
  code; a `busy` count adds its `reason`: `process` for the process's calls, sessions or pictures,
  `draining` when the service is stopping, `arrivals` for the principal's new calls or pictures,
  `waiting` for requests waiting on one `callId`, `bodies` for the process's arriving bytes,
  `share` for one principal's share of them and `answers` for the answers being read. A line with
  the counts is written at most once a second and once more as the process exits.
- The internal doors log `grant.fund`, `grant.close`, `grant.reopen` and `call.correct` with their
  outcome. A Fund that records the start of a grant stored before migration `0004` (§5.5) logs
  `grant.fund` with `recorded_start` and answers `replay`. Admission logs `grant.owner` when it
  funds or refuses an owner grant and `installation.bind` when it records a binding. An admission
  whose ledger write answered `accounting_unavailable` logs `call.withdraw`: `withdrawn` with the
  call's `id`, `none` when its transaction had not committed, or the code when the withdrawal failed.
  The sweep logs `sweep.end` for each call it ends, from its outbox within a second of the end, and
  for each call it cannot end, with its code and, for `accounting_unavailable`, its cause.
- Reported to Sentry under a static name, as errors: a failed admission, withdrawal or settlement
  transaction, a settlement's or a correction's excess, a call that ended `assumed`, a call the
  sweep cannot end, a provider that refused the service's key or account, an answer that passed a
  bound (`provider.text` `answer_bound`, §8.1), an answer that held a tool call the service does not
  deliver (`provider.text` with its `tool_fault` as the code, §6.2), a binding the issuer
  contradicted, an owner grant refused at the cap, a threshold crossing that cannot be read, and a tier table or price book that
  does not load at start. A storage failure names its `cause`: one of `connection`, `restarting`,
  `saturated`, `pool_timeout`, `statement_timeout`, `lock_timeout`, `serialization`, `deadlock`,
  `read_only`, `deadline`, `lock_not_held`, `decode`, `row_not_found`, `protocol`, `configuration`,
  `migration`, `stale_route`, `invariant` and `other`, or the database's five-character SQLSTATE for
  any other database error. Every storage report, and every report of the sweep, is sent at most
  once a minute for each operation, code and cause, so an outage does not hide a missing table and a
  sweep that keeps meeting one refusal opens one report, not one a call. A tier table or price book
  that breaks a rule names the rule; one that cannot be read is `tiers_unreadable` or
  `prices_unreadable`, with no cause. As warnings: a threshold crossing, one Issue for each kind of
  pool, a fuse while it is open, the background hour while it refuses, at most once an hour,
  `provider.failing`, and a Fund that answered `conflict`, since a paid period is then left
  unfunded. `provider.failing` counts, for each provider, the calls it was asked to serve that ended
  in the last `PROVIDER_TROUBLE_WINDOW`: a text call when its answer ends, a live session when it
  ends or when its provider session does not open. When at least `PROVIDER_TROUBLE_CALLS` ended and
  at least `PROVIDER_TROUBLE_PERCENT` of them ended `provider_unavailable` or `provider_failed`, an
  answer past a bound or holding a tool call the service does not deliver not among them since those
  bounds are the service's, it is reported, and again at most once a window while that lasts; a
  single success resets nothing (R-15). A call whose end is stamped before the last one counted, as
  calls ending at once on several threads are, counts at the last one's time.
- An expected refusal is a log line and never an Issue.
- Nothing logs or reports content (INV-13), a pass, a principal's id, a caller's `callId`, a
  provider key, the internal doors' secrets, the key that seals `carry`, or a provider's error text,
  which can quote the request. A report names a call by the service's `id`, and an operator reads its
  principal through the internal door.
- A refused call has no row and its line names nobody, so support for a refusal starts from the code
  the person's device showed; for an admitted call, from its `callId`, through the internal door.
- The service emits no product event. What a person did is the calling device's to say; what it cost
  is read from the ledger.

## §11 When something is down

| Down | What happens |
|---|---|
| The backend | Calls go on until the passes devices hold run out, at most `PASS_MAX_LIFETIME`. |
| The subscription service | Nothing changes. Grants already funded serve; new periods wait at their source. |
| A provider, unreachable | Its calls end `unconsumed` with `provider_unavailable`; the other provider's go on. |
| A provider, breaking answers part-way | Each such call ends `assumed` and costs its reservation; a live session costs the audio it carried. The provider's fuse may trip and pause it; the other provider's calls go on. |
| The database | Every new call is refused as `accounting_unavailable`. A call in flight is read to its end and settled when the database returns, or ended `assumed`. |
| The provider's counting door | Past what its line serves before a deadline and one wait the deadline allows, text reservations fall back to one token a byte of text and grow severalfold, so a call near the end of a budget is refused as `provider_unavailable` though it might have fitted. Each such line names its `count_door`. |
| This service, restarted | New calls are refused as `busy` until the calls in flight finish, at most `DRAIN` (§7). Live sessions are cut. Lingering answers and held pictures are lost. |
| This service, down | Coach and Talk stop, and Echoes derives nothing until it returns. A paid period's grant waits owed in the backend, which funds it once the service answers. Sync, the journal and the log are untouched. |
| The network edge cutting a long answer | The call goes on; its caller asks for the `callId` again (§6.4). |
| A live session's connection cut | The service commits what it forwarded and settles. The transcript so far lingers for the caller to fetch (§6.6). |
| The service's clock behind the issuer's by more than `PASS_SKEW` | Every fresh pass is refused as `pass_expired`. Ahead of it, passes end early. |

## §12 Integrations

The decisions each later move starts from. They say what happens and when, not how; the how is
designed when the service is built, one integration at a time.

- **I-1 Identity.** The backend is the only issuer of passes. It signs one for a signed-in session or
  for an installation credential, stating `plan` from `Entitlements::hasWindmillOne` and `ownerGrant`
  for owner access and for an allowlisted sandbox subscriber. It applies its network limits before it
  signs for an installation, and signs none for an installation bound to an account. The door is
  specified in the [Coach engine](coach-engine.md) §4.1.
- **I-2 Devices call directly.** When a person is waiting on an answer, their device calls this
  service itself. The backend is not in that path.
- **I-3 Coach runs on the device.** The loop, the gate on Coach's writes, the system prompt and the
  tool list belong to the device on every surface. Gym Coach and roadmap Coach are one engine with a
  different prompt and tools, and each product keeps its own conversations. The
  [Coach engine](coach-engine.md) specifies the engine, and
  [Gym Coach on the AI service](gym-coach-on-ai-service.md) gym's move onto it, which replaces
  principles 3, 4 and 5 of [phone-hosted Coach abilities](mobile/gym_coach.md).
- **I-4 Roadmap Coach.** Roadmap's server-side agent, tending, is gone. Roadmap Coach runs its
  abilities on the browser's own copy of a roadmap, and its changes travel by synchronization, as
  [Roadmap Coach](roadmap-coach.md) specifies.
- **I-5 Talk.** Journal Talk streams the microphone to the live transcription door from the device,
  detecting the person's pauses there and naming no language. It is part of Windmill One. The
  privacy policy tells a person that their speech is sent to the provider and kept there for 30 days
  (R-11); Talk says nothing of it on screen. [Journal Talk](journal-talk.md) specifies it.
- **I-6 Work nobody waits on.** When the backend has AI work for an account with no device present,
  it calls the same doors with a pass it signs for that account, whose `client` is `server`. The
  queue of that work stays in the backend, and a refusal or an unreachable service leaves the work
  due. Such a call is background work (§3): Windmill's own budget for the account pays for it, and
  it takes the account's background slot, never one of the person's calls in flight. (R-18, R-19)
- **I-7 Funding.** When a paid period is recorded, one grant is funded for that period, beside any
  other the account holds (§5.5). When it is refunded the grant is closed, and when the refund is
  reversed it is reopened ([subscriptions §6.3](subscriptions.md#63-funding-the-ai-allowance)).
  While the backend's ledger still has a caller, a paid period funds a grant in both ledgers, so
  nothing a subscriber has stops working and Windmill's most for one subscriber is twice the tier's
  amount until that ledger retires (R-16); the two ledgers fund overlapping periods by their own
  rules (§5.5). The backend's follower of the subscription feed records the grant each paid
  production period owes this service in the page that reads the period, and its grant sweep calls
  the grants door (§6.5) until this service takes it: soon after that page, every minute while it is
  owed, and once a day again for each grant of a running period, so a ledger of this service restored
  from a backup is brought back to what the backend holds. No call waits on it (INV-15). Where this
  service answers `conflict`, the period's reference was first funded for another account or period
  (§5.5), and that period funds no grant here: the backend reports a warning and asks again each day,
  and an erasure closes the account's grants here. A grant stored before migration `0004` can hold
  a later start than its paid period's, and a period refused then as an overlap holds no grant here;
  the paid hours before such a start, and the refused period, are not in force until the backend's
  Fund of that period arrives (§5.5). The backend owes every running period's grant to this service
  once more, at the first backend deploy that carries the step: a schema step records that it ran,
  and the migrate log says `period_grants: N grants of running periods owed to the AI service
  again`. Its daily re-check of each running period's grant sends it again within 24 h as well. The
  amount a period funds has one
  home, this service's tier table: while both ledgers fund a period, a check fails the build when the
  backend's `AI_ONE_PERIOD_USD` default differs from the `one` row's amount
  (`backend/test/deploy/ai_infrastructure_test.py`), and the buy sheet reads the backend's value until
  its ledger retires.
- **I-8 Cutover.** The backend's ledger rows are not carried over: every allowance starts empty in
  this service. The backend's ledger, its provider clients and its provider keys are deleted when
  their last caller has moved. (R-3)
- **I-9 Erasure.** When an account is erased the backend signs no further pass for it. The ledger
  keeps the account's opaque id on its budgets, grants and bindings, as accounting, and its call
  rows until `CALL_RETENTION` ends them.
- **I-10 Order.** Gym's Coach and roadmap's move first, on one shared engine; Talk on the iPhone and
  Echoes follow, all before the iOS release; the web's Talk moves after it. The backend's ledger
  retires when the web's Talk has moved. (R-17)

## §13 Rulings

The owner's rulings. All are settled.

| | Question | Ruling |
|---|---|---|
| R-1 | A call the provider may have worked on without saying what it cost | It costs its whole reservation, at once, and an operator may correct it. (2026-11-14) |
| R-2 | Who hears that a shared budget is nearly spent | Free-pool crossings and the fuse report to Sentry, where an alert rule writes to the owner. A person's own budget raises no report. (2026-11-14) |
| R-3 | The ledger rows the backend holds at cutover | Dropped. No subscription has been sold, so no paid grant is lost; each installation's lifetime spend and each account's month start again. (2026-11-14) |
| R-4 | The amounts and limits of each tier | One table with a row a tier, holding the backend's amounts as they stand. The output ceilings, the calls a minute and `OWNER_GRANTS_MAX` are values this document sets. (2026-11-14) |
| R-5 | Who may use transcription | Windmill One only, from a grant. (2026-11-14) |
| R-6 | The model that serves transcription | Live, word by word, on `gpt-live-transcribe` at OpenAI, with no language named: the model decides what it hears. There is no fallback provider: a second one would hold people's speech under terms the privacy policy does not state. (2026-11-14, revised 2026-11-17) |
| R-7 | Whose prompts the service accepts | Any. It enforces money rules only. (2026-11-14) |
| R-8 | A call the provider billed above its reservation | The whole cost is spent and reported, and nobody is locked out. (2026-11-14) |
| R-9 | How long a call's row is kept | 90 days, after which only the budgets' sums remain. (2026-11-14) |
| R-10 | Whether installations and free accounts share one daily pool | Shared. The tier table can give each its own. (2026-11-14) |
| R-11 | Whether the transcription provider may keep what a session carried | Zero data retention is not arranged; the owner cannot arrange it. What a Talk session carried is kept at the provider for 30 days for abuse monitoring and is not used for training, as its data page said on 2026-11-14. The privacy policy says so, and Talk says nothing of it on screen ([Journal Talk](journal-talk.md) R-18). (2026-11-14, revised 2026-12-05) |
| R-12 | Whether the service may hold a picture between calls | Yes, in memory only and for a short time, so that a device uploads a picture once for a turn of several rounds (§6.7). (2026-11-15) |
| R-13 | Whether a changed tier amount or pool limit reaches budgets that exist | It applies at once to every budget the tier table sets, an installation's lifetime budget and a pool's current period included, so a limit lowered in an emergency holds from the moment it is set. (2026-11-17) |
| R-14 | Whether a `carry` is bound to the principal that received it | It is not. Any caller may send any sealed `carry`; none can read one, and no money is at risk. (2026-11-17) |
| R-15 | What raises the provider-trouble alert | The share of calls that failed in a short window, not a run of failures a single success resets. (2026-11-17) |
| R-16 | Which ledger a paid period funds while two live | Both, until the backend's ledger retires. (2026-11-17) |
| R-17 | The order of the moves onto this service | Coach first; Talk on the iPhone and Echoes before the iOS release; the web's Talk after it. (2026-11-15, completed 2026-11-17) |
| R-18 | Whose budget pays for work nobody waits on | Budgets of Windmill's own: one for each account, and shared ones across all accounts, apart from the person's allowance, a grant and the free budgets. Their amounts are the tier table's: $2 an account a month, $30 a month and $3 a day across all accounts, under a $1 hourly ceiling. (2026-11-17; amounts 2026-11-23) |
| R-19 | Whether background work shares a person's calls in flight | It does not: one background call in flight an account, counted apart, with rate counters of its own. (2026-11-17) |
| R-20 | How a call draws on the grants in force | As one group: a reservation fills them soonest-expiring first, each giving what it has left; a call is refused only when they hold less together than its least reservation. (2026-12-05) |

What this service does differently from the backend's ledger, beyond moving it:

- A reservation is computed as a ceiling, from the provider's own count of the request; the backend
  estimates from the request's size, which a caller who chooses its own prompt can outrun.
- An uncertain call ends at once (R-1); the backend holds it until an operator acts.
- There is no debt (R-8); the backend refuses a principal that owes until an operator reconciles it.
- Only shared budgets raise a report (R-2); the backend emails the owner for every budget.
- A caller chooses its output cap and floor under its tier's ceiling; the backend fixes both per
  product.
- Each principal has a rate, and the fuse is kept per provider and survives a restart; the backend
  limits bursts per product and per network, and keeps one fuse in memory.
- A repeated `callId` is matched by capability; the backend also compares the cost offered.
- Two subscriptions of one account are each funded for their whole period and a call draws across
  the grants in force, the soonest-expiring first (§5.5); the backend funds a renewal dated
  inside a running period only from that period's end, and refuses an overlap.
- Grants of different sources never conflict, as in the backend, and an account whose plan is `one`
  with no grant in force is `free`, as [subscriptions §6.3](subscriptions.md#63-funding-the-ai-allowance)
  says and the backend's code does not yet do.
- A call's row is deleted after `CALL_RETENTION` (R-9), and a withdrawn call's at once.
- Transcription is a live session on `gpt-live-transcribe`, charged by the audio the service forwards
  (R-6); the backend transcribes nothing.
