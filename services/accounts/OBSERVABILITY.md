# Observability

What the accounts service says of itself, and what it does with what the apps tell it. Faults are read in Sentry and in the
container's log; what people do in the apps is read in Amplitude and in the table `events`.

## Its own lines

One JSON line on stdout for each thing that happened, our own crates' alone and from `INFO` up. No setting changes the level.
No line holds a person's words, a name, an email, a token or an address of a client.

Most lines have an `operation`, an `outcome` and the fields below:

| `operation` | Written | `outcome` |
|---|---|---|
| `accounts.rest <METHOD> <route>`, `accounts.internal <METHOD> <route>` | For each request, with the route's template, never its path, its `status` and `micros`. `/health` writes none | `ok`, `refused`, `failed`, `transient`, `fault` |
| `accounts.public.rate_limit` | A request past an address's 25 a second, or one with no address from the edge (`addressed=false`) | `rate_limited` |
| `accounts.owed <service> <kind>` | For each call told to a product service: `answer`, `code`, `attempt`, `is_settled` | `ok`, `refused`, `transient`, `stopped`, `fault` |
| `accounts.owed ai grant` | A paid month brought to the AI service: `step`, `answer`, `attempt` | `funded`, `closed`, `unchanged`, `over`, `moved`, `owed`, `conflict` |
| `accounts.owed subscriptions unbind` | An erased account told to the subscriptions service | `ok`, `owed` |
| `accounts.owed apple revoke` | A token Apple is to forget | `ok`, `owed` |
| `accounts.feedback` | For each feedback kept, by its `context`: `roadmap-report`, `coach-answer`, or `other` for the rest, never the context itself, since the web sends the page's path there and a roadmap's id with it | `kept` |
| `accounts.ledger` | A reading of the subscriptions' ledger that brought something, or failed | `copied`, `rebuilt`, `conflict`, `waiting`, `stalled`, `unknown word` |
| `accounts.tell app events`, `accounts.tell own event` | Product analytics, [below](#product-analytics) | |

The rest are sentences: the start and the stop, a sweep that waits for the database, what the hourly upkeep dropped, a
sign-in at Apple's or Google's page that failed and why.

**Levels.** A request refused is `INFO` on the public listener, since a wrong code is no fault, and `WARN` on the internal
one, where only our services ask. What passes by itself is `WARN`. What needs a person is `ERROR`.

## Sentry

With `SENTRY_DSN` set, each `ERROR` line is one report, titled and tagged by its `operation` and `outcome`, with the `WARN`
and `ERROR` lines written before it. A panic is one too, by its place in the code and never its message. `SENTRY_ENVIRONMENT`
and `SENTRY_RELEASE` name the deployment and the build. Lines themselves are not sent. Without a DSN the service says at
start that "Sentry hears nothing".

## What the apps tell

### `POST /v1/events`

Usage events, from people signed in or not:

```json
{ "sessionKey": "client-session-uuid", "platform": "android",
  "events": [{ "id": "event-uuid", "name": "gym_ask_outcome", "clientMs": 1789550000000,
               "props": { "outcome": "failed", "failure_kind": "timeout" } }] }
```

`202 { "accepted": N }` says that N events are in the table `events`; it says nothing of Amplitude.

| Part | Rule |
|---|---|
| `sessionKey` | The app's own key for one sitting: 1 to 64 letters, digits, `-` or `_`. `windmill-backend` and any that starts `subscription-` are ours, and answer `400` |
| `platform` | `android`, `ios` or `web`, else `400`. It overrides `props.platform`; without it that one stands |
| `events` | 50 a batch, and 2000 a day for each `sessionKey`, past which it is `429` |
| `id` | Optional, spelled as `sessionKey`. The same id sent again counts once in Amplitude, though it is two rows here |
| `name` | 1 to 64 lowercase letters, digits or `_` |
| `props` | A flat object, 1024 bytes at most |

An event that breaks a rule of its own is left out and its siblings stay. So is one named `ai_spend`, or like one of the
service's own events below. The account comes from the session, never from the body. The apps choose their events and must
put no person's words or credentials in them.

### `POST /v1/feedback`

`{ "message", "email"?, "context"?, "sessionKey"? }`, from anybody, answers `202 { "ok": true }` and is kept in `feedback`. A
message is 1 to 2000 bytes, or up to 32768 with the context `coach-answer`, a report on an answer of Coach's that brings the
answer with it. The context `roadmap-report` is a report on a public roadmap, its id in the message:
[what to do with one](../roadmap/RUNBOOK.md#when-a-report-comes-in). `email` and `context` are cut to 200 bytes.

`events` are kept 180 days and `feedback` 365, unless [the settings](RUNBOOK.md#configuration) say otherwise. Both go with an
erased account.

## Product analytics

With `AMPLITUDE_API_KEY` set, events are passed on to Amplitude at `AMPLITUDE_HOST`. Without it they stay in the table, and
nothing is wrong.

**The apps' events** are passed on after the answer, from memory. Each batch is tried three times, a second and then two
apart, and is then let go, as is one that finds 1000 batches waiting or that a stop cuts off. The rows stay, and nothing
sends them again. `let go` is a `WARN`; `refused` by Amplitude is an `ERROR`.

**The service's own events** are what happens to a subscription with no app there to tell: `subscription_started`,
`subscription_renewed`, `subscription_renewal_turned_off`, `subscription_payment_failed`, `subscription_expired` and
`subscription_revoked` ([subscriptions.md](../../docs/foundation/subscriptions.md) §10). They are written as the ledger is
copied, once each, and are sent until Amplitude has heard:

- one it did not answer is sent again after two minutes, then twice as long each time, an hour at most;
- one it refused, after an hour and then up to a day;
- an `ERROR` line `accounts.tell own event` means it was refused, or unanswered three times.

Each carries `store`, `environment` and `offer_kind`, and the time is the store's. It names its account, or where it is
nobody's a device `subscription-<32 hex digits>`, never both. A sandbox purchase is recorded too, so count subscribers by
`environment = production`.

```sh
docker compose exec db psql -U windmill windmill -c \
  "select name, forward_attempts, next_forward_at from events where server_key is not null and forwarded_at is null"
```

lists the ones Amplitude has not heard.
