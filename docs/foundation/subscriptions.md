# Windmill subscription service

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, definitions (`D-n`),
invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Being built. The service runs in production with the App Store notification door open on
its public listener (§5.1), and no App Store Connect setting sends notifications to it yet. Its internal
claim and refresh doors (§5.2) pull state from the App Store Server API with an in-app purchase key that no
deployment holds yet, so they answer 503 there. The Google Play adapter (§8a) is built and stays shut
until a deployment holds its settings: its public door answers 404 and its claim 503. What exists
is in
[`services/subscriptions/ARCHITECTURE.md`](../../services/subscriptions/ARCHITECTURE.md). Windmill One cannot be bought on any surface. The
accounts service reads its own copy of each account's entitlement (§6.1). The build
order and its owner gates live in the Windmill One roadmap tree, which the dogfood tree
(`t_9362d9bc883e0a1e`) opens from the node `windmill-one-subscription-service`.

**Scope:** One service owns every fact about a paid Windmill One subscription: which store sold it,
when it started, each period paid for, whether it renews and when the next charge falls, whether it
is cancelled, paused, in payment trouble, refunded or ended. It serves the App Store (§8) and Google
Play (§8a). Its model already carries what Paddle needs (§3.5), so adding a store adds an adapter and
no column to a subscription.

**Out of scope:** What Windmill One unlocks stays with each product behind
`Entitlements::hasWindmillOne`. The AI allowances stay outside it, in the [AI service](ai-service.md);
this service supplies the paid periods that fund them (§6.3). Owner access is not a subscription and stays in
`Entitlements::isOwner`.

## §1 Why a separate service

Paid state is the one part of Windmill where a defect takes money for nothing or gives the product
away. It is kept apart so that:

- a backend deploy or crash never loses a store notification, and a defect here never stops sync;
- the code that verifies store signatures and decides access is small enough to review whole;
- it holds its own database, which no product code can join against;
- every state it ever reported can be replayed from what the stores sent.

It is written in Rust. It runs as its own container on the production host beside `server` and
`embedder`, with its own image, workflow and health check.

## §2 Vocabulary

- **D-1 Store.** The seller that bills the customer: `app_store`, `play_store` or `paddle`. This is the
  answer to "which platform does the subscription belong to"; it is named *store* because `platform`
  names the product-neutral layer of this repository.
- **D-2 Environment.** `production` or `sandbox`, as the store states it. Every record carries it.
- **D-3 Subscription.** One store subscription lineage for one plan: an App Store
  `originalTransactionId`, a Play purchase-token lineage, a Paddle `sub_…`.
- **D-4 Period.** One stretch `[start, end)` the customer paid for or was granted, as the store states
  it, with the store transaction that created it, its price and currency, and its refund time while the
  store has taken the money back. A period is written as the store states it, even where it overlaps
  the one before (INV-7); §6.3 says how funding treats an overlap.
- **D-5 Observation.** A verified statement by a store of one subscription's whole state at one
  instant (`observedAt`, the store's own stamp). Every adapter produces observations and nothing else.
- **D-6 Event.** A normalized fact recorded when an observation changes a subscription. Events are
  append-only and ordered by `seq`.
- **D-7 Binding.** The link from a subscription to one Windmill account.
- **D-8 Entitlement.** The per-account answer derived from its bound subscriptions, one per
  environment: whether the account holds Windmill One there, until when, and the subscription that
  governs it.
- **D-9 Plan.** What was bought. One value exists: `windmill_one`.

## §3 The model

### §3.1 Subscription

| Group | Field | Meaning |
|---|---|---|
| Identity | `id` | The service's own UUID. |
| | `store`, `environment`, `storeSubscriptionId` | D-1, D-2, D-3. Unique together. |
| | `plan`, `productId`, `billingInterval` | D-9, the store's SKU, and an ISO 8601 duration (`P1M`). |
| Binding | `accountId`, `boundAt`, `boundBy` | D-7. `boundBy` is `purchase` or `claim`. Null until bound. `boundAt` is `startedAt` for a binding at purchase, whichever observation carries the hint; the new purchase's start when a purchase moves an ended lineage (R-11); and the claim's instant for a claim. |
| Lifecycle | `state` | §3.2. |
| | `startedAt` | The first purchase of this lineage. |
| | `currentPeriod` | The start and end of the period in force (D-4). |
| | `accessUntil` | The instant paid access ends unless the store says otherwise (§3.3). Null when the state grants none. |
| | `endedAt`, `endReason` | Set in `expired` and `revoked`: `cancelled`, `billing`, `price_change_declined`, `product_unavailable`, `replaced`, `refunded`, `chargeback`, `sharing_removed`, `unknown`. |
| Renewal | `autoRenew` | Whether the store will charge again. |
| | `nextChargeAt`, `nextCharge` | When and how much (`amount`, `currency`) the store will charge next. Null when `autoRenew` is false, and in `grace`, `on_hold`, `paused`, `expired` and `revoked`, where the store states no next charge. |
| | `nextProductId` | A plan change that takes effect at renewal. |
| Cancellation | `cancelRequestedAt` | When renewal was turned off, by the customer or by the store (as when a refund is asked for). Cleared when renewal is turned back on; kept through statements that say renewal is off without saying since when (INV-6). |
| Payment trouble | `paymentFailedAt`, `graceEndsAt` | When a renewal charge first failed, and until when the store keeps access open. |
| Pause | `pauseScheduledFor`, `pausedAt`, `resumesAt` | A pause asked for, in force, and its end. |
| Offer | `offerKind`, `offerEndsAt` | `free_trial`, `introductory`, `promotional`, `offer_code`, `win_back`, or none. |
| Price | `price`, `storefront` | The current period's `amount` and `currency`, and the store's country, null when the store does not state it. |
| Bookkeeping | `observedAt` | `observedAt` of the newest observation applied. |
| | `verifiedAt` | The last time the service pulled this subscription's state from the store. |
| | `cancellationObservedAt` | `observedAt` of the newest statement of the cancellation applied (INV-6). Storage persists it; no wire carries it. |

Amounts are decimal strings with an ISO 4217 currency, written with that currency's minor units
(`12.00` USD, `1800` JPY, `3.990` KWD); a digit a store states beyond them is kept, never rounded
away. Instants are epoch milliseconds on every wire.

### §3.2 States

| State | Meaning | Access |
|---|---|---|
| `active` | The current period is paid or granted. | yes |
| `grace` | A renewal charge failed; the store retries and keeps access open until `graceEndsAt`. | yes |
| `on_hold` | A renewal charge failed; the store retries with access closed. | no |
| `paused` | The customer paused it; it resumes at `resumesAt`. | no |
| `expired` | It ended. | no |
| `revoked` | The store took the money back or withdrew the purchase. | no |

A trial is `active` with `offerKind = free_trial`. A cancellation that has not yet taken effect is
`active` with `autoRenew = false`, and `cancelRequestedAt` set once a store has said when. A pause that has not begun is `active`
with `pauseScheduledFor` set. `expired` and `revoked` are left only by a new store purchase on the
same lineage, which returns the subscription to `active` and records `started` again.

### §3.3 Access

- **INV-1.** `grantsAccess(subscription, now)` is `accessUntil != null && now < accessUntil`. It is a
  pure function of the record and a clock, and the only definition of paid access in the system.
- **INV-2.** `accessUntil` is `graceEndsAt` in `grace`. In `active` it is `currentPeriod.end`, plus
  `RENEWAL_SLACK` when `autoRenew` is true. It is null in every other state.
- `RENEWAL_SLACK` is 24 hours in production and zero in sandbox. A store charges a renewal before the
  period ends and reports the result; the slack bounds how long a customer whose renewal went through
  can wait on a late report. A paying customer never loses access to this service's downtime shorter
  than the slack, and a failed renewal the service has not heard of gives away at most the slack of
  access. The slack extends access only; periods fund the AI allowance (§6.3).
- **INV-3.** Access ends by the clock alone. No delivery, sweep or process has to run for an
  entitlement to lapse.

### §3.4 Observation and events

The domain has one write, `observe`. It takes what the ledger holds for one lineage (the subscription
or none, and its periods), one observation with the ids the caller minted for what it may write, the
observation's account hint as resolved against the erased accounts, and a claim if a claim door calls;
it returns the subscription, the periods to write and the events to append, or a refusal (§4).

- **INV-4 Idempotent.** Applying an observation twice changes nothing and records nothing.
- **INV-5 Stale-safe.** An observation the record's newest statement supersedes changes no field of
  the subscription but its binding (§4) and `cancelRequestedAt`, which follows its own statements
  (INV-6): when it says when renewal was turned off, or that renewal is on, and that statement is newer
  than the one the record's cancel time follows, it sets the cancel time and records `updated`. It
  still adds a period the ledger lacks, and its statement of a period's refund time applies when it
  supersedes the newest statement of that period the ledger has applied.
- **INV-6 Convergent.** For any order of any set of observations, the resulting subscription, its
  binding aside (§4), equals the one the newest observation alone produces, but for
  `cancelRequestedAt`; and the resulting set of periods is the union, each period's refund time as its
  newest statement gives it and its stretch as INV-7 keeps it. `cancelRequestedAt` is the one the
  newest statement of the cancellation gives: a statement that renewal is on gives none, one that it
  is off since a stated instant gives that instant, and one that renewal is off without saying since
  when, as most of the App Store's are, is no statement of it. One statement supersedes another when
  its `observedAt` is later or, at the same instant, when its content orders after the other's in one
  fixed order over every stated field but the cancel time, so statements stamped alike converge too; a
  period's refund statements order by stamp, then refund time; statements of the cancellation order by
  stamp, then renewal on above off, then the instant stated.
- **INV-7.** A period is identified by its store transaction and written once: its stretch, price and
  offer are those of the statement that wrote it, and a later statement of the same transaction with
  another stretch changes none of them, so the stretch is the one exception to INV-6's order. A
  store's extension of the period in force shows in the status's `currentPeriod` (`period_extended`).
  Afterwards only its refund time changes: set when the store takes the money back, cleared when the
  store reverses that. A period keeps the `observedAt` of the newest statement of it applied.

Events: `started`, `renewed`, `renewal_turned_off`, `renewal_turned_on`, `payment_failed`,
`payment_recovered`, `pause_scheduled`, `paused`, `resumed`, `plan_change_scheduled`, `plan_changed`,
`period_extended`, `expired`, `revoked`, `revocation_reversed`, `updated`, `bound`, `unbound`, and the
three period events `period_recorded`, `period_refunded` and `period_refund_reversed`. Each carries
`seq`, `type`, `occurredAt` (the store's time), `recordedAt` (the ledger's time when the transaction that
recorded it took its seqs), `subscriptionId` and `accountId`; a period event also carries its period as
that event states it.

An observation's events read in story order: its state events, then `unbound` and `bound`, then its
period events by their periods' starts, and `expired` or `revoked` last. A state event is recorded
when the newest status changes as below, and occurs at the observation's `observedAt` unless another
instant is named:

- `started`: the lineage is new, at `startedAt`; or it leaves `expired`, or leaves `revoked` with a new
  period in force, at that period's start. A new period in force is one that starts later. The events
  after it compare the stated status with an `active`, renewing subscription in the same period.
- A new period in force records the one event that names how it came: `renewed` after `active`,
  `payment_recovered` after `grace` or `on_hold`, `resumed` after `paused`. Turning `active` from those
  states records `payment_recovered` or `resumed` with or without a new period.
- `revocation_reversed`: it leaves `revoked` without a new period in force.
- `plan_changed`: the product changes. `period_extended`: the period in force keeps its start and ends
  later.
- `payment_failed`: it enters `grace` or `on_hold` from a state that is neither, at `paymentFailedAt`.
- `renewal_turned_off`, at `cancelRequestedAt` when stated, and `renewal_turned_on`: `autoRenew` changes.
- `plan_change_scheduled`, `pause_scheduled`: `nextProductId` or `pauseScheduledFor` is set to a new
  value.
- `paused`, `expired`, `revoked`: it enters that state, at `pausedAt` or `endedAt`.
- `unbound` and `bound` occur at `boundAt` and `period_refunded` at the refund time; the other period
  events occur at `observedAt`.

- **INV-8.** Events are appended under one lock, so `seq` order is commit order and a reader that has
  seen `seq = n` has seen every event below it. `seq` increases and may skip numbers.
- **INV-13.** An observation records at most one period event for each period, whatever state events
  it records or does not. `period_recorded` when it writes the period, carrying its refund time as
  stated, so a period first heard of refunded records `period_recorded` alone; otherwise
  `period_refunded` when its refund time is set and `period_refund_reversed` when it is cleared.
  Binding an unbound subscription records `period_recorded` again under the account for each period
  that follows its binding (§6.4), carrying its refund time as it stands, and that event stands for any
  change the same observation makes to the period; so a period written while the subscription was unbound still
  reaches its account, and one written by the binding observation is recorded once. A purchase that
  moves an ended lineage to another account (R-11) records no period again: the periods before it stay
  recorded under the account that paid for them, and a later event of one of them, as its refund, names
  that account. Lifecycle events never carry a period; period events are the only ones that do.
- **INV-14.** An observation that changes a field the entitlement carries (§5.2) records at least one
  event. When no event above names the change, as with `grace` turning `on_hold`, a new price or a
  redeemed offer, it records `updated`.

### §3.5 What each store supplies

| Concept | App Store | Play Store | Paddle |
|---|---|---|---|
| Lineage (D-3) | `originalTransactionId` | the first purchase's token; later ones chained by `linkedPurchaseToken` | `sub_…` |
| Account hint | `appAccountToken` set at purchase | `obfuscatedExternalAccountId` | `custom_data.user_id` |
| How state arrives | signed notification carrying the latest transaction and renewal info | a Pub/Sub message naming a purchase, then a reading of it (§8a) | webhook carrying the subscription |
| `grace` | billing grace period | grace period | `past_due` |
| `on_hold` | billing retry without grace | account hold | — |
| `paused` | — | paused | `paused` |
| `revoked` | revoked status | ended before its paid period did, its money given back | refund or chargeback adjustment |
| Cancel pending | `autoRenewStatus = 0` | cancelled, not yet expired | `scheduled_change: cancel` |
| A purchase to acknowledge | — | within three days, or the money goes back | — |

A cell with a dash is a state that store never reports.

A refund states a fact about the period its transaction paid for: it sets that period's refund time
(INV-7), and a reversed refund clears it. The subscription's state in the same observation is the one
the store states for the subscription, never inferred from the refund, so a refund of an earlier
period leaves a running subscription `active` (§8).

## §4 Binding

- **INV-9.** A subscription binds to at most one account. A binding ends only by account erasure
  (§6.4) or an operator transfer, and both record an event.
- **At purchase.** The app passes the signed-in account's id as the store's account hint. The first
  verified observation carrying a hint binds the subscription to the account it names. First means
  first applied: deliveries of one subscription that overlap are applied in the order they take its
  lock, not the order they arrived, and INV-6 leaves the binding aside. A hint that names an erased
  account (§6.4) counts as no hint.
- **By claim.** The app posts the store's proof of the purchase through the backend (§5.3): the App
  Store's signed transaction, which the service verifies, or Google Play's purchase token, which only the
  buyer's device and Google know. The service pulls the subscription's state from the store's API rather
  than trust the proof (§8, §8a), and binds an unbound subscription to the caller. A claim for a subscription already
  bound to the caller succeeds without change. A claim for one bound to another account, or whose
  account hint names another account that is not erased, is refused with `bound_to_another_account`
  (R-3). A claim for an unbound subscription whose hint names an erased account binds it to the
  caller (R-9). A claim by an account the backend erased (§6.4) is refused with `account_erased`,
  whatever the subscription's binding.
- A later observation whose hint differs never rebinds, except a new purchase (R-11): an observation
  that takes the subscription out of `expired` or `revoked` (§3.2) with a hint naming another live
  account moves it to that account, recording `unbound` under the old account and `bound` under the
  new one, at the new purchase's start. A claim or restore that pays nothing never moves it (R-3).
- A plan bought again in Google Play itself after its end is a new subscription whose hint is the account
  that holds the ended one, or, when the ledger has never heard of that one, the account the app named at
  it (§8a).
- An unbound subscription is recorded in full and entitles no one.
- Only a purchase its buyer owns binds. A subscription the store reports as shared or assigned to
  the device's Apple account is recorded and entitles no one.
- When a claim binds an App Store subscription whose hint is absent or names an erased account, the
  service writes the caller's id to the store as the hint (Set App Account Token), so the store's later
  statements name the account. Google Play takes a hint only at the purchase, so none is owed to it. The binding's transaction records the hint as owed, and the
  sweep writes it and clears it once the store took it (§7). A hint is written only while the subscription
  is bound to its account; one whose binding moved, as a new purchase moves it (R-11), is dropped unwritten,
  and the erasure of its account drops it in the erasure's own transaction (§6.4).

## §5 Doors

The service listens on two ports. The public port is the only one the proxy forwards to, so an
internal route cannot be exposed by a path rule.

### §5.1 Public: store doors

`POST /v1/stores/app-store/notifications` receives App Store Server Notifications V2 for both
environments; the environment is read from the verified payload. The door is a fixed pipeline:

1. Read a bounded body.
2. Verify the signed payload and the signed transaction and renewal info inside it: each certificate
   chain to the pinned Apple root certificates, each signature, that the bundle id is
   `works.windmill.app`, that the environment is `Production` or `Sandbox`, and that it was signed at
   most eight days ago, which covers Apple's redelivery schedule.
3. Insert the signed payload into the inbox keyed by the notification's UUID. A duplicate already
   settled answers 200; one not yet settled goes on to step 4.
4. Build the observation and apply it (§3.4) in one transaction with its periods, events and binding,
   which also settles the inbox row, so a notification is applied once however often it is retried.
5. Answer 200.

A failure at 1–2 answers 4xx and stores nothing; the answer names no reason, which the door logs. Once
step 3 commits the door answers 200 whatever step 4 does, and answers before step 4 runs: an unsettled
inbox row is applied by the sweep (§7 step 1) within a minute, so recovery never waits on the store's
redelivery schedule. Apple redelivers a production notification five times over a week and a
sandbox notification never.

`POST /v1/stores/play-store/notifications` receives Google Play's messages, pushed by Pub/Sub, for both
environments, in the same steps with these differences:

- Google signs no message. Each delivery carries a token Google signed, and step 2 verifies that instead:
  its signature under Google's published keys, its issuer, its audience, the service account the push
  subscription signs in as, and that it is in force; then that the message names that subscription and the
  app's package. When Google's keys cannot be read the door answers 503 and keeps nothing.
- The inbox keeps the message under Pub/Sub's id for it, without an environment, which no message states.
- Step 4 reads the purchase the message names at Google and applies that reading (§8a). When Google takes
  no question the row waits for the sweep (§7).

Pub/Sub delivers a message again until it is answered with a success, for as long as the subscription keeps
it, seven days as it is made. The door exists only where all its settings are set; elsewhere the path is a
404. Paddle later adds `/v1/stores/paddle/notifications` with the same shape.

### §5.2 Internal: the backend's doors

Reached only on the container network, with a bearer secret the backend holds.

| Route | Purpose |
|---|---|
| `GET /internal/v1/feed?after=<seq>&limit=<n>` | A page of at most `limit` events after `seq`, in `seq` order; `limit` is at most 500. |
| `GET /internal/v1/accounts/{accountId}` | The entitlement, every bound subscription, their periods and events. |
| `POST /internal/v1/app-store/claims` | `{accountId, signedTransaction}` → `{seq, entitlement}`, or a refusal (§4). |
| `POST /internal/v1/play-store/claims` | `{accountId, purchaseToken}` → `{seq, entitlement}`, or a refusal (§4). |
| `POST /internal/v1/subscriptions/{id}/refresh` | Pull this subscription's state from its store now and apply it → `{seq}`, or a refusal. |
| `DELETE /internal/v1/accounts/{accountId}` | Record the account as erased and unbind everything it holds (§6.4). |

The shapes are golden fixtures in
[`packages/api-contract/subscriptions`](../../packages/api-contract/subscriptions/README.md), one example
per state a reader must handle; the service and the backend each check themselves against them.

`EntitlementResponse` is `{accountId, production, sandbox}`: one `Entitlement` for each environment
(D-2). An `Entitlement` is `{plan, accessUntil, governing, others}`, folded over the account's
subscriptions in that environment alone:

- `governing` is the subscription whose state grants access (its `accessUntil` is not null) with the
  latest `accessUntil`; when none grants access, the one whose latest of `startedAt`,
  `paymentFailedAt`, `pausedAt` and `endedAt` is the latest. Each of those instants changes only with
  an event (INV-14), so `governing` never moves without one. Ties go to the smaller `subscriptionId`.
  It is null when the account holds no subscription in that environment.
- `plan` and `accessUntil` are the governing subscription's, null when it grants no access.
- `others` lists every other subscription that is not `expired` or `revoked`, ordered by
  `subscriptionId`, so a client can say that a person is being charged twice.
- `governing` and each entry of `others` carry `subscriptionId`, `store`, `state`, `startedAt`,
  `currentPeriod` (`{start, end}`), `accessUntil`, `autoRenew`, `nextChargeAt`, `nextCharge`
  (`{amount, currency}`), `nextProductId`, `cancelRequestedAt`, `paymentFailedAt`, `graceEndsAt`,
  `pauseScheduledFor`, `pausedAt`, `resumesAt`, `offerKind`, `offerEndsAt`, `endedAt` and `endReason`,
  as §3.1 defines them.

A feed page is `{epoch, entries, latestSeq}`. `epoch` is a UUID minted when the ledger is created and
replaced when the ledger is restored from a backup, so a cursor means something only within its
epoch (§6.1). `latestSeq` is the newest event the ledger holds. A page may end inside the entries of
one transaction; each entry carries the entitlement after its transaction, so a reader that stops
there holds a correct copy.

A feed entry is one event (§3.4) with the subscription's `store`, `environment` and `offerKind` after
the transaction that recorded the event, `period` on a period event (`{id, start, end, price,
offerKind, refundedAt}`, `id` being the service's own), and `entitlement`, the account's
`EntitlementResponse` after the transaction that recorded the event, null exactly when the event names
no account.

An internal claim answers 200 with `{seq, entitlement}`: the caller's `EntitlementResponse` after the
claim, and the `seq` of the claimed subscription's newest event, which is the claim's last event when
it recorded any; a claim retried after its answer was lost answers the same `seq`. It refuses with
`{code}`: 409 `bound_to_another_account`, 409 `account_erased`, 400 `invalid_transaction`, for a Google
Play purchase that waits for its payment 409 `purchase_pending`, and 503 when it cannot apply the store's
state now: `store_api_unavailable` while the service holds no key for the
store's API, `store_unavailable` when the pull gave no state to apply, `unavailable` when the ledger did
not answer. A refresh answers 200 with `{seq}`, the subscription's newest event once the pulled state
applied, 404 `unknown_subscription`, or the same three 503s. The erasure answers 204 with no body
whether it unbound anything or the account was erased already, 400 `invalid_account_id`, or 503
`unavailable` when the ledger did not answer. Every 503 means the same to a caller: try again later.

### §5.3 What a person's device calls

Devices never call this service. The backend authenticates the caller and serves:

- `GET /v1/subscription` → `SubscriptionResponse`, answered from the backend's own copy (§6.1):
  `windmillOne`, whether the account holds Windmill One; one `Entitlement` of the account (§5.2),
  with `environment`, naming which one it is; `manage`
  (`{"store": "app_store", "url": "https://apps.apple.com/account/subscriptions"}`, the governing
  subscription's store, null when there is none); `purchasable`, the stores this account may buy
  through now; and `offer`. The `Entitlement` shown is the production one, unless the sandbox
  `Entitlement` grants access while the production one neither grants access nor holds a subscription
  that has not ended (§6.2): a production subscription that can still charge, such as one on hold, is
  never hidden behind a sandbox one. An owner's `Entitlement` is chosen the same way.
- `allowlisted` is always `true`, a field kept only for iPhone builds that still read it: TestFlight
  builds up to 59 decode it as a required field, so a response without it fails their whole
  subscription read, and they offer a sandbox purchase only while it is true. No other surface reads
  it. It is removed once no TestFlight build in testers' hands reads it.
- `windmillOne` is what `Entitlements::hasWindmillOne` (§6.1) answers for the account as the
  response is built, true for an owner whatever its `Entitlement` shows. A client reads access from
  it alone, never computing it from `accessUntil` and its own clock: `accessUntil` is only a date to
  show.
- `offer` is what a month of Windmill One funds, which the iPhone's Windmill One screen shows:
  `{"aiAllowance": {"amount": "7.00", "currency": "USD"}}`, the `one` row's amount in the AI service's
  tier table ([AI service §3](ai-service.md#3-tiers)), which the backend quotes. It is non-null exactly
  when `purchasable` is non-empty. The free allowance is neither sent nor shown beside it.
- **INV-12.** A surface offers a buy control for a store only when `purchasable` names it.
  `purchasable` is empty while the account has Windmill One (§6.1, owners included), and while the
  `Entitlement` shown holds any subscription that is not `expired` or `revoked` (in `grace`, `on_hold`
  or `paused`, or with a cancellation pending), so no surface offers one account a second live
  subscription. It is empty, too, in the answer to a claim the service recorded that the copy has not
  reached yet, so no surface offers a purchase beside one being finished. Otherwise a store is listed
  only while the backend's configuration opens the paid line
  on it. Every store is closed by default, so opening the line is one switch the owner sets and can
  unset. A build whose purchases land in sandbox (TestFlight, App Review or Xcode) offers the buy
  control as a production build does: a sandbox purchase counts for every account (§6.2).
- `POST /v1/subscription/app-store/claims` with `AppStoreClaimRequest` `{signedTransaction}`, a JWS in
  compact serialization of at most 32 KiB, forwarded to §5.2 with the account id the caller's session
  names, never one the body names. An account's claims reach the service one at a time, the next
  waiting behind the one there. On the service's 200 the door asks the follower to reach the answer's
  `seq` (§6.1), waits for it at most 5 s, and answers 200 with the `SubscriptionResponse` from the
  copy, so the answer is what every gate reads. A wait that runs out answers 202 with the copy as it
  stands, which may not show the claim yet, and nothing to buy beside it (INV-12). Otherwise it
  answers `{code}`: 409 `bound_to_another_account`, 400 `invalid_transaction` for a transaction that
  does not verify, a body that holds no such JWS, or one the service would not read, 503
  `subscriptions_unavailable` while the backend does not follow the feed, when the service cannot be
  reached or answers 503, and when the claim waited too long to be taken or the server is stopping. A
  caller not signed in, and one whose account the service has recorded as erased (§6.4), is answered
  401, as every door answers a session whose account is gone. An address past 20 claims a minute is
  answered 429 `rate_limited`. Every claim is answered within the 50 s a reply has.
- A device finishes the transaction on 200, 202 and 409. On 202 it shows the purchase as being
  finished and reads `GET /v1/subscription` again until `windmillOne` is true. On 400, 429 and 503 it
  keeps the transaction unfinished and claims it again at its next launch, and on 401 once an account
  is signed in. A 400 for a transaction StoreKit verified is reported to Sentry by the device.
- A purchase's or a restore's claim answered 429, 503 or not answered at all is claimed again while
  the app runs, after 5, 15, 30, 60 and 120 seconds, and the device says it is still adding the
  purchase. A restored transaction is often already finished, and then no launch claims it again.
  A try made while the session is paused counts as refused. Once the last is refused too, the
  device says the purchase could not be added, and its Try again starts the tries over.

## §6 The backend's half

### §6.1 Following the feed

A backend worker reads `/internal/v1/feed` from its stored epoch and cursor. Each page applies in one
transaction, which holds the stored cursor and advances it when the page commits. Each entry goes, in
order, through the consumers that write through that transaction, first the copy, which replaces the
named account's row in `account_entitlements` with the entry's `EntitlementResponse`, both environments
included, then the lifecycle events (§10) and the grant each paid period owes the AI service (§6.3).
Every consumer is idempotent: a failure rolls the page back and the page is read again, and a rebuild reads every entry again, as one page holding the
whole ledger. Each is told whether the page belongs to a rebuild and the epoch it brings the copy to.
Once the copy reaches `latestSeq` the worker reads again at most 5 s later, or at once when the claim
door asks for a `seq` (§5.3); the `seq` is reached only when a read that began after
the request has seen the ledger's epoch and left the copy at or past it, so a restored ledger is
rebuilt before a claim is answered from the copy.

- `Entitlements::hasWindmillOne` is `isOwner(email) || now < production.accessUntil ||
  now < sandbox.accessUntil` over the account's row (§6.2).
- A page whose `epoch` differs from the stored one, or whose `latestSeq` is below the cursor, means the
  ledger was restored. The follower reports it to Sentry and rebuilds the copy from zero under the new
  epoch (INV-11).
- A page the follower cannot apply, as one whose entry the contract does not describe, stops the copy
  until the service is fixed, since the follower skips no entry; every entitlement still lapses on time
  (INV-3). Only what decides access stops it: a page's shape and an entry's `environment`. An event
  type, store or offer the contract does not name yet is carried: the entry applies to the copy, the
  consumers after it skip an event they do not know, and the follower reports the word.
- **INV-10.** No request path of the backend calls this service to decide access. With the service
  down, every entitlement keeps answering from the copy and lapses on time (INV-3).
- **INV-11.** The copy is rebuilt whole by reading the feed from zero to the `latestSeq` its pages
  report; an empty page short of it is a feed that cannot be read, never the whole ledger. The old copy
  answers until the rebuilt one replaces it, and an account the feed no longer names keeps no row.

### §6.2 Sandbox

A sandbox subscription costs its buyer nothing, and it entitles every account that holds it as a
production one does (§6.1): App Review signs in with Sign in with Apple and buys with its own Apple
Account, which no list could name ahead of time, and so can every TestFlight tester. The sandbox
`Entitlement` is shown while it alone grants access and no production subscription lives beside it
(§5.3). A sandbox period funds no grant (§6.3), so an account only sandbox entitles is funded as owner
access is ([AI service §3](ai-service.md#3-tiers)), whichever `Entitlement` it is shown. (R-6)

Opening sandbox to every account hands no App Store customer Windmill One for nothing:

- **Apple alone names the environment.** A build installed from the App Store buys in production,
  with real money. Only builds the team signs and hands out buy in sandbox: TestFlight, the build App
  Review installs, and Xcode builds on the team's own devices. A customer reaches a sandbox purchase
  only by installing a TestFlight build, which reaches the testers the owner invites (and anyone
  holding a public link, should the owner open one).
- **A sandbox transaction cannot be made up.** The service verifies a claim's `signedTransaction` to
  the pinned Apple root for the bundle `works.windmill.app` before it reads anything (§4, §5.1); the
  environment is inside what Apple signed, and the state applied is pulled from Apple's API for that
  environment, never taken from the transaction (§8). A test root is trusted only by a test deployment.
  Xcode's local StoreKit testing signs with a certificate of its own and names an environment the
  service does not read, so it is refused as `invalid_transaction`.
- **The environments stay apart (D-2).** A sandbox purchase writes only the sandbox `Entitlement`: it
  never sets the production one's `accessUntil`, funds no grant (§6.3), is not counted as paying
  ([analytics §3.3](analytics-service.md#33-which-source-is-the-authority)), and is not shown while a
  production subscription grants access or can still charge.

The cost is the owner-grant pool. Every TestFlight tester who buys holds Windmill One with test
money, funded as owner access is: one grant of the `one` amount, $7, for each calendar month, from the
pool owners and App Review draw on too, which `OWNER_GRANTS_MAX` caps at 25 accounts a month (AI
service §3, §9), so at most $175 of model spend a month. Past the cap an account still holds Windmill
One, but its AI is the free tier's in every respect: the free allowance, and no transcription, so Talk
is refused as `funding_required`. Each refusal is reported (`owner_grant_cap`). A month in which more
than 25 accounts claim a grant first can leave App Review, or an owner, there.

### §6.3 Funding the AI allowance

Subscription state alone funds nothing; the period events of the feed do. Every paid period funds a grant
in the [AI service](ai-service.md), the only AI ledger (its I-7), through a table of the backend's own,
`period_grants`, so the follower never waits on that service (its INV-15). A grant's reference is its
period's `id`, so no store id reaches the backend. (R-4, R-5)

- Of a period's events in one page only the last acts: it states the period as the page leaves it. A
  rebuild, one page holding the whole ledger, so brings each grant to its period's last statement
  without passing through the ones before.
- The grant recorder records each production period's event in the page's transaction, so each grant
  stands at its period's last statement in the page. A period with no row gets one from a
  `period_recorded` or `period_refund_reversed` entry that names an account, for a production period
  with a positive captured price and no `refundedAt` (`Period::paid`, `FeedEntry::statesAProductionPeriod`),
  while the backend holds the account: the page finds its `users` row and keeps it from an erasure until
  the page commits. Any other entry records none: `grace` adds no period, a free-trial period carries no
  payment, a refunded period was paid back, and an account the backend deleted, as one a rebuild reads
  again, is gone (§6.4).
- A refund wants a close at `min(end, refundedAt)` and a reversal clears it; a recording never reopens or
  reshapes a row, and one under another account is a `conflict`, logged under `subscription.grant.owe`
  and reported to Sentry as a warning.
- A row keeps the epoch and `seq` of the newest statement of its period it was brought to. A statement
  no later than it in the same epoch changes nothing, so no read of the feed takes a grant back to an
  older statement. Across a restored ledger's new epoch no order holds: the rebuild brings each row to
  its period's last statement in the restored ledger, which may be older than one the backup lost,
  until the service records the store's word again, and a row for a period the restored ledger does
  not hold stays as it was.
- The row keeps what the AI service last answered for it, as a fact apart from the statement: the grant
  in force, closed at an instant, nothing under the reference, or refused (`conflict`); or nothing known,
  from the moment an attempt begins until its answer is written. A grant is owed while what it wants is
  not what is known: a grant in force wants `funded` (a `conflict` counts, asked again only slowly), a
  closed one wants a close no later than its own, or nothing. A rebuild that changes nothing owes nothing.
- The grant sweep claims each owed row, clearing what is known, calls the grants door and writes the
  answer whatever the row has become meanwhile, still owed if the row now wants else: Fund, then Reopen
  where the service answers `replay`, for a grant wanted in force, or Close. Within a pass every Close
  goes before any Fund, and rows go by period start, then by the statement that recorded them. A grant
  the service does not answer stays owed, tried again after a wait that doubles from one minute to at
  most an hour (§10). A row a page holds is left to the next pass.
- No answer is final while the period runs: once a day the sweep brings the service again to every
  settled grant of a running period, whatever it answered, so a restored AI ledger is brought back, a
  refusal is asked again, and a Fund that reached the service after its Close found nothing there is
  closed.
- The AI service decides each grant by its own rules (AI service §5.5). It keeps every period as its
  Fund states it, beside any grant the account holds, overlapping or not, so a renewal dated inside the
  period it renews and a second subscription over the same stretch are funded whole. A Fund under a
  reference it holds replays the same account and period and is a `conflict` for any other; a Close
  keeps the earliest close and a Reopen clears it, and neither is ever a `conflict`. It knows no
  erasure. A `conflict` is reported as a warning once, and a repeat of it is a line.
- A grant the AI service stored before its `0004_grant_requested_start_and_legs.sql` may start later
  than the period it was funded for, until a replayed Fund of it reaches a service that carries that
  migration, which records the start. The daily re-check, which brings each open grant again within 24 h,
  is what records every start.
- A subscription ledger restored from a backup older than a refund leaves the grant closed: the period's
  last statement there is its recording, which reopens nothing.
- An account that holds Windmill One through a subscription and has no grant in force, as in `grace`,
  in the renewal slack or after a `conflict`, is `free` at the AI service (AI service §3).

### §6.4 Account erasure

`DELETE /v1/me` closes an account with a 30-day grace in which a sign-in brings it back, all but the
connected tools and API keys the close revoked; from
`closesMs` the close is final, and the account is erased by the first sign-in that meets it or by
the hourly upkeep ([accounts](../../services/accounts/AUTH.md#delete-v1me)). Until then its subscriptions stay bound, so
an account that comes back finds them as it left them. Every account the backend deletes owes the service
`DELETE /internal/v1/accounts/{accountId}`: the erasure of a finally closed account. A
trigger on the delete of a `users` row records it in `owed_subscription_unbinds` in the deleting
transaction, so neither a service outage nor a path that forgets leaves a subscription bound to an account
that is gone. The backend calls the door once an erasure commits, and its sweep tries every unbind owed
each minute until the service takes it. Only a 204, which the service answers whether it unbound anything
or had erased the account already, settles it; any other answer, a 404 from a request that missed the
door included, or none leaves it owed, tried again after a wait that doubles from one minute to at most
an hour, and reported once it has been owed five minutes, then at most once an hour (§10). A period the
feed tells of an account the backend no longer holds, as a renewal charged before the service took the
unbind, funds nothing (§6.3). The erasure closes the account's grants in the AI service: in the deleting
transaction a trigger keeps each of its `period_grants` rows without the account, wanting a close at the
erasure's instant, and the grant sweep removes each once the service has taken its Close or holds nothing
under it, so `period_grants` keeps no account id past the erasure, and a Fund that reaches the service after
that leaves a grant there nobody can spend, as no pass is signed for an erased account.

In one transaction the service records the account as erased, so a hint naming it never binds again
(§4); unbinds every subscription bound to it, recording `unbound` under the account at the erasure, so its
entitlement holds nothing; and drops every hint owed to a store for it. Every period the account held or
paid for, one a new purchase moved away from it (R-11) included, stays with no one: no later event of it,
as its refund, names an account, and a binding records again only the periods that follow it (INV-13). A
new account that claims the subscription (R-9) therefore holds Windmill One at once, and the periods paid
since the erasure fund its allowance (§6.3); until one does, its AI runs under the free signed-in
allowance. The periods and events stay, keyed by store ids that name no person, and so do Google Play's
purchase tokens, without which a renewal could not be told from a new purchase: the past events and the
inbox keep the erased account's id as an opaque value, and nothing joins it to a person. The store goes on
charging until the customer cancels there, so the close flow MUST say so before it proceeds, and name
where to cancel.

A renewal Google Play tells of after the erasure is recorded under its subscription and binds to no one,
though Google still names the erased account at every reading. A purchase that was not acknowledged yet
when its account was erased is no longer owed one, so Google gives its money back; one acknowledged
before stays paid. An operator's transfer moves the binding alone: the purchases stay with their
subscription, Google goes on naming the account the app named at the purchase, and no reading moves the
binding back (§4).

## §7 The sweep

One worker. Step 1 runs at start and every minute, the others hourly:

1. Apply every inbox row not yet settled, through its door's own §5.1 step 4. A row settles in the
   transaction that applies it, or with its code when it states nothing to apply, as Apple's test
   notification or a type the adapter does not map (§8). An apply that fails for a reason a retry cannot
   change, such as a value the database refuses, makes the row wait 1, 2, 4, then 8 hours before its
   next attempt, so it holds up no row behind it, and its fifth such failure settles it `failed`, which
   the sweep reports. A row whose state waits on a status pull (§8) waits an hour between attempts.
   Beside it, on a clock of its own and never holding it up, write each account hint the ledger owes a
   store (§4), the longest owed first. A hint the store refuses waits 1, 2, 4, then 8 hours, and its fifth
   refusal abandons it, which the sweep reports; a failure of the store's API counts against no hint.
   A row of Google Play's whose purchase cannot be read, or was replaced by one no message has named, waits
   an hour between attempts for at most a day; one that meets a Google that takes no question waits a
   minute, counts no attempt and is never settled for it. On a third clock, acknowledge each Google Play
   purchase that is owed it (§8a).
2. Pull the store's state for every subscription whose `accessUntil` falls within the next hour or
   has passed while its state still grants access or is `on_hold`.
3. Pull every subscription not `expired` or `revoked` whose `verifiedAt` is older than seven days. A
   pull that changes the record means a notification was missed: it is logged as `drift` and
   reported.
4. After downtime, read the App Store's notification history since the newest inbox row and feed what is
   missing through §5.1 step 3 onward. Google Play keeps no history to read: Pub/Sub delivers again what
   was not taken, and steps 2 and 3 find what it gave up.

A failure of a store's API as a whole, a 401 among them, stops only that environment's work for the pass, and
for Google Play, which answers for both at one address, only Google Play's.
Apple answers 401 to an app's production API until the app's first release there, while sandbox takes the same
key. A production 401 met before Apple served any page of the pass, while the ledger holds no production
subscription, is taken for that answer: logged and not reported.

## §8 App Store adapter

- Products: one subscription group, *Windmill One*, holding one monthly auto-renewable product,
  `works.windmill.app.one.monthly`. Family Sharing is off. (R-1)
- Multiseat purchases are off for the product, so no organization or group buys seats of it. The
  sandbox allows seats whatever that setting says: a transaction for more than one seat is treated
  as its buyer's one subscription, and an assigned seat binds to no one (§4). (R-10)
- Purchase on iOS uses StoreKit 2 with `appAccountToken` set to the account id. The app shows a buy
  control only to a signed-in account, and only as INV-12 allows. (R-2) A TestFlight, App Review or
  Xcode build buys in sandbox, which counts for every account (§6.2).
- After a verified purchase or a restore, the app posts the transaction's signed representation to
  the claim door and finishes the transaction as §5.3 says: on a 202 the purchase is shown as being
  finished, never as not bought, until `GET /v1/subscription` shows `windmillOne`.
- A period's bounds are the dates its transaction states for the stretch it pays for (D-4), not the
  instant Apple charged it. Which transaction fields carry them waits on confirmation against sandbox
  in m3-verify-sandbox-lifecycle.
- A `REFUND` notification states that its transaction's money was taken back: it sets that period's
  refund time, the transaction's `revocationDate` or, without one, the notification's `signedDate`.
  `REFUND_REVERSED` clears it, whatever the transaction still carries. A `REVOKE` sets a refund time
  only when its `revocationType` is a refund: one of `FAMILY_REVOKE` or `ASSIGNMENT_REVOKE` takes no
  money back, from a lineage that binds to no one (§4). The subscription's state in that observation
  is the notification's status; when the transaction is not the subscription's latest, the adapter
  pulls the subscription's status instead of inferring the state. The payloads wait on confirmation
  in m3-verify-sandbox-lifecycle.
- What the app shows about a subscription comes from `GET /v1/subscription`, never from the device's
  own StoreKit state, so every surface agrees.
- The service calls the App Store Server API with an in-app purchase key. It reads subscription
  statuses, transaction history, notification history (180 days in production, 30 in sandbox) and the
  test notification, and writes one thing, a lineage's account token (Set App Account Token, §4). The
  environment of a call is the one the verified transaction states. A claim and a refresh take the
  subscription's state from a status pull, whose latest transaction and renewal info the service verifies
  as it verifies a notification's.
- A signed payload whose environment is `Xcode` or `LocalTesting` is not signed by Apple, and every
  deployment refuses it. Local and CI testing sign `Sandbox` payloads under a test root that only
  their own deployment trusts.
- A notification type the adapter does not map is kept in the inbox, settled with its code, logged as
  `unsupported` and reported; it changes nothing. Within a mapped type, only a field that decides
  access or money (the status, the transaction's dates, `gracePeriodExpiresDate`, `autoRenewStatus`,
  the product, the price and its currency) can make a notification unsupported. A descriptive field
  the adapter cannot read reads as unknown, and an ownership it cannot read binds to no one, so a
  refund or an expiry is never dropped for a field access does not depend on.
- The transaction's `price` and `currency` are what the plan screen shows and what decides whether a
  period was paid. Revenue is read from Apple's sales reports, not from them.
- Billing Grace Period is enabled in App Store Connect for production and sandbox. (R-7)

## §8a Google Play adapter

- Products: one subscription, `works.windmill.app.one.monthly`, with one auto-renewing monthly base plan
  and no prepaid one, in the package `works.windmill.app`. (R-1)
- **The reading is the only observation.** A message names a purchase and never says how it stands, and
  neither does a claim. For each the service asks the Google Play Developer API: `purchases.subscriptionsv2.get`
  for the purchase in force, then `orders.get` for the order that pays for its period, and, for a message
  that money went back, for the order it names. Google stamps no answer, so the observation's time is ours,
  taken before the first question, and readings are made one at a time, each written down before the next:
  a later reading never loses to an earlier one. Messages that are lost, repeated, late or out of order
  therefore come to the same state.
- **States.** `E` is the line item's `expiryTime`, and the period is the order's `servicePeriodStartTime` to
  `servicePeriodEndTime`, called its paid end:

  | Google's `subscriptionState` | State | |
  |---|---|---|
  | `ACTIVE` | `active` | until `E` |
  | `CANCELED` before `E` | `active` | does not renew; the cancel time only when the person cancelled |
  | `IN_GRACE_PERIOD` | `grace` | payment failed at the paid end; grace ends at `E`, which Google extends day by day |
  | `ON_HOLD` | `on_hold` | payment failed at the paid end |
  | `PAUSED` | `paused` | since the paid end, until `autoResumeTime` |
  | `EXPIRED`, or `CANCELED` past `E`, as one cancelled on hold is | `expired` | at `E`, for what the cancellation context names: the person or us, a payment that never came, a replacement, or nothing |
  | the same, with money of its order given back and `E` before the paid end | `revoked` | at `E`: `chargeback` when the order says so, else `refunded` |
  | `PENDING`, `PENDING_PURCHASE_CANCELED` | none | not paid for yet, or given up: nothing is recorded, and a claim is refused with `purchase_pending` or `invalid_transaction` |

  A purchase with `testPurchase` is a sandbox one. A state, a product, an order state or a value that
  decides access or money and that this build does not know states nothing: the message waits a day, then
  settles with its code and is reported.
- **Money.** An order's price, currency and paid stretch are the period's (D-4). An order `REFUNDED` in
  whole sets its period's refund time; one refunded in part leaves it paid. A refund of an earlier month
  changes that month alone (§3.5). Revenue is read from Google's reports, not from here.
- **Lineage.** Google gives a token to each purchase and none to the lineage, so the ledger keeps every token
  it has heard of in `play_store_purchases`, under the first one, which names the subscription (D-3). A
  purchase signed up for again before the old one ends, or one that changes a plan, carries
  `linkedPurchaseToken`: it goes on the same subscription, and the old token is marked replaced, so a late
  message about it reads the one in force. A chain nobody had heard of is followed back to its first
  purchase, ten at most. Google ends the old purchase for the new one without naming it: when the old one's
  message comes first, it waits up to a day for the new one's, and the plan does not end meanwhile.
- **Bought again after the end** is a new subscription (§3.2 has no way back for this store). Bought in the
  app, it carries the account the app names. Bought in Google Play itself, no app is open, no claim comes
  and Google links nothing; it says `outOfAppPurchaseContext` instead, with the ended purchase's token
  and the account named at it. The hint is then whoever holds the ended subscription, or else the account
  Google names, by the rules of §4: an erased one counts as no hint, and nothing binds. Google says so only
  until the purchase is acknowledged, so the ledger keeps the ended token beside the new one, and a later
  reading without it changes no binding.
- **INV-15.** A purchase is acknowledged (`purchases.subscriptions.acknowledge`) once it runs and is bound to
  an account, and never before: Google gives the money of an unacknowledged one back after three days,
  which is right for a purchase nobody here can use. The binding's transaction records the
  acknowledgement as owed; the service sends it at once, and the sweep sends what is still owed each minute,
  so neither a crash nor an outage between the two loses it. A plan bought again in Google Play itself is
  acknowledged with its account's id, which is how Google takes a hint for it. A refusal waits an hour. One
  owed for a day is an Issue of its own, two days before the money goes back. A renewal needs none.
- **A purchase token is a secret**, since a claim takes one as proof: no line, report or debug print holds
  one. The inbox keeps Google's message as it keeps the App Store's.
- **Erasure and transfer** move the binding and leave the tokens, which name no account. A renewal of an
  erased account's plan goes on being recorded, bound to nobody and told to nobody.
- The console's test message is answered 200, kept, and settled `play_test`: it applies to nothing.
- The service calls Google as a service account with a key of its own, which holds two rights in the developer
  account: *View financial data, orders, and cancellation survey responses* and *Manage orders and
  subscriptions*. A 401 or 403, which it meets once its rights are gone or the app has moved to a developer
  account that never invited it, settles and counts nothing: every message waits, and every plan keeps the
  access already recorded until its `accessUntil`.
- Google states no pause before it begins, so `pauseScheduledFor` stays null.
- Not built: the voided-purchases list, since a reading finds what it would tell; answers to a chargeback;
  prices a person must agree to; Google's checkout on the web.

## §9 Structure

```text
services/subscriptions/
  Cargo.toml              the workspace
  ARCHITECTURE.md         what is built, the dependency rule and how it is checked
  crates/
    domain/               D-1…D-9, observe, grantsAccess, the entitlement fold; no I/O, no async
    app_store/            signature verification, notification and transaction decoding into
                          observations, the App Store Server API client. Apple publishes no Rust
                          library, so this crate is the whole integration
    play_store/           the token that proves a push delivery, the message, purchases and orders decoded
                          into observations, the Google Play Developer API client
    storage/              Postgres: inbox, subscriptions, periods, events, the feed read
    server/               the composition root: both listeners, the sweep, configuration
  tools/
    app_store_test_signer/  signs App Store payloads under a test root; never linked into the service
    play_store_test_google/  a Google on a local port: its keys, tokens, purchases and orders; never linked into it
  migrations/
  tests/
    vectors/              observation sequences with the subscription, periods and events they
                          must produce
    fixtures/app_store/   the pinned roots' material, the test chain and its example stories, and
                          signed payloads recorded from sandbox
```

`domain` depends on no other crate. `app_store`, `play_store` and `storage` depend on `domain` and not on
each other. A later store is one more crate beside them. The clock, the store's root certificates and
the store's API are constructor arguments, so tests sign their own payloads under a test root and
run the whole pipeline with no network.

Storage is a database of its own, `windmill_subscriptions`, in the host's Postgres with its own role.
The backend's role cannot read it. Each event keeps the subscriptions its feed entry's entitlement carries
(§5.2) and no other, so what the ledger holds for an event grows with the subscriptions its account has in
force, never with every one it has held.

## §10 Observability

- Every write logs one structured line: operation, store, the store's environment as `store_environment`
  (Sentry reads a line's `environment` as its own deployment's), outcome or refusal code, duration.
  Operations: `store.notification`, `store.claim`, `store.refresh`, `store.hint`, `store.acknowledgement`,
  `account.unbind`, `sweep.inbox`, `sweep.due`, `sweep.drift`, `sweep.history`. A code of Google Play's
  begins with `play_`, so no Issue holds both stores' failures. A line of its message states no store
  environment, which only the reading knows.
- The backend's two reads on the internal listener are reads, not writes, and each logs one line with
  its outcome too: `feed.read` for a page of the feed, `account.read` for an account. A read the
  ledger does not answer reports to Sentry under its name; a refused read is its request's line alone.
- Unexpected failures report to Sentry under those names, and under `store.open` settings of Google Play's that the
  start could not read: its door stays shut, and the App Store's half goes on. The sweep's and `store.hint`'s failures in one
  store environment's work are that environment's own Issues. A signature that does not verify is a logged
  refusal, not an Issue, and so is production's 401 before the app's release (§7). `drift` reports as a
  warning.
- The backend's follower logs `subscription.follow` per page with its outcome. It reports a
  cursor that has not advanced while the service reports newer events, and a page whose epoch or
  `latestSeq` starts a rebuild (§6.1).
- The backend's grant recorder logs `subscription.grant.owe` per period statement it records (§6.3), once its page
  commits, with its outcome (`ok`, `unchanged`, `no_account`) or `conflict`, reported as a warning; its grant sweep
  logs `subscription.grant.deliver` per attempt at the AI service's grants door, labelled with the step (`fund`,
  `reopen`, `close`) and the door's answer as its `code`: `funded`, `closed`, `unchanged`, `conflict` (a warning the
  first time), `moved` for an answer kept while the row came to want else, `held` for a row a page held, or `owed`.
  A grant still owed is an Issue once it has been owed five minutes, then at most once an hour, tagged with the step,
  the answer and the attempt; while no attempt can be made, the grants door off or the sweep's lock held elsewhere,
  the count of grants owed past five minutes is an Issue on the same pace.
- The backend's claim door logs `subscription.claim` with its outcome or refusal code; a wait for the
  follower that runs out is logged as `copy_behind`, a claim that waited too long to be taken as
  `expired`. A service that gives no answer the contract describes is logged as `unanswered_<answer>`
  and reported once per answer per window under `subscription.claim.unanswered`, and a claimed seq past
  the newest event of the ledger a read begun after the claim found the copy caught up with once per
  window under `subscription.claim.seq_unreached`.
- The backend's unbind sweep logs `subscription.unbind` per attempt at a deleted account's unbind (§6.4),
  with its outcome, `ok` or `owed`, and the service's answer as its `code`. An unbind still owed is an Issue
  once it has been owed five minutes, then at most once an hour for each account, never once per attempt,
  tagged with the answer and the attempt; the service logs `account.unbind` per call of its door.
- A renewal, a failed charge and a refund happen with no device present, so no client can emit them.
  The follower records them as product events in the store the `/v1/events` intake writes and
  forwards from: `subscription_started`, `subscription_renewed`, `subscription_renewal_turned_off`,
  `subscription_payment_failed`, `subscription_expired`, `subscription_revoked`, each with `store`,
  `environment` and `offer_kind`. The intake takes client batches; the follower records each event
  through the store's server-origin write once (`PgEventRepository::recordOnce`), whatever page or
  rebuild reads it again.
- Each device emits the steps a person takes: the buy control shown, purchase started, purchase
  completed, cancelled or failed, claim accepted or refused, the tries of a refused claim started or
  stopped, restore, and manage opened.
- Nothing logs or reports a signed payload, a transaction id, a purchase token, an account hint or an email.

## §11 Rulings

The owner's rulings, R-1 to R-11, all settled.

| | Question | Ruling |
|---|---|---|
| R-1 | Price, period and sharing on the App Store | One monthly product at the App Store price point $12.00. No annual product. Family Sharing off. Windmill enrols in the App Store Small Business Program. |
| R-2 | Must a person sign in to buy? | Yes. Windmill One belongs to an account. Everything free stays usable signed out. |
| R-3 | A purchase restored under a different Windmill account | Refused, naming that it belongs to another account. No silent transfer. |
| R-4 | A free trial | None. The free monthly allowance is the trial, and an unpaid period funds nothing. |
| R-5 | A refund | Access and the remaining funded allowance end when the store reports it. Spent allowance is not recovered. |
| R-6 | Sandbox purchases against production | Entitle every account. App Review signs in with Sign in with Apple, with its own account, which cannot be listed ahead of time, so sandbox buying is open to every account on a TestFlight or App Review build; a production build still buys only through the line (§6.2). (2026-12-19, replacing an allowlist of sandbox testers) |
| R-7 | A failed renewal | The 16-day Billing Grace Period is enabled. Access continues in `grace`; no new allowance is funded until the charge succeeds. |
| R-8 | Two live subscriptions on one account | A second one is prevented wherever Windmill owns the step: a buy control is hidden, and Windmill's own checkout refuses, while the account holds a live subscription from any store. A store that charges all the same cannot be refused, so both are recorded, access is one, each paid period funds its own allowance, and the account screen says the person is charged twice and where to cancel. Applies already to two Apple Accounts bound to one Windmill account. (2026-11-17) |
| R-9 | A subscription whose account hint names an erased account | Binds to the account that claims it; the erased account no longer exists. R-3 still refuses a claim against a live account. |
| R-10 | Selling more than one seat of the subscription | No. Multiseat purchases are off in App Store Connect, which keeps the product out of Apple Business and Apple School Manager. A seat someone else paid for entitles no one. |
| R-11 | An ended subscription bought again under another Windmill account | It moves to the account that paid: `unbound` under the old account, then `bound` under the new one at the new purchase's start. Periods from that purchase on go to the new account; earlier ones stay recorded under the old one. A restore or claim that pays nothing is still refused (R-3). |
