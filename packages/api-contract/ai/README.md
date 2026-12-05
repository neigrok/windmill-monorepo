# AI service contracts

The [AI service specification](../../../docs/foundation/ai-service.md) defines the public and internal
doors. This package supplies executable examples for issuers and callers.

- `passes/vectors.json` pins exact payload bytes, development Ed25519 keys, signatures and pass
  refusals. The published test key cannot open a production service.
- `wire/fixtures.json` covers allowances, public refusals, text requests and events, live controls and
  events, call states, grants, corrections and operator inspection.
- `grants/allocation.json` pins which grants of an account a call draws on and how much from each,
  what the account's allowance reads, and what each Fund, Close and Reopen answers and stores. The
  AI service's tests pass it.
- `wire/generate.py` writes deterministic wire examples. `check.py` independently checks their fields,
  states, integer counts, exact money, pagination and scenario coverage. Its negative probes must
  reject malformed examples. It also fails unless the service's `LIVE_QUIET`, read from
  `services/ai/crates/server/src/config.rs`, is more than twice Journal Talk's `LIVENESS`, read from
  the values table of `docs/foundation/journal-talk.md` (§6.6 of the specification says why).

Money is an exact, nonnegative USD string with at most nine fractional digits. Call IDs are opaque
caller identifiers; internal service IDs and pagination cursors are positive integers. Lists descend
by service ID. `nextBeforeId` is the last returned ID when another page exists, and null otherwise.
The compact page fixtures show the two cursor states; the server's HTTP tests exercise the actual
1,000-row boundary and compare every returned field.

`textTerminals` and `liveTerminals` name the outcomes a caller handles. `liveFirstFailures` are the
first messages of live sessions refused before admission; their `invalid_request` is that of a
`callId` of the wrong form. A caller tells by the code, not by
`charged`, whether its `callId` is free: after `concurrency_exhausted`, `subject_exhausted`,
`funding_required` or `paused` nothing was admitted and the `callId` may be offered again; after any
other first failure it uses a new one. Before it answers `accounting_unavailable`, the service
withdraws an admission that committed past its deadline, so its `callId` is spent only when that
withdrawal failed too or the call could not be marked dispatched; a caller cannot tell those apart
from a withdrawn call, so it still uses a new `callId`. A live session admitted and then failed
before `started` has spent its `callId` and ends unconsumed with `charged` `0`:
`liveDispatchFailures` are a call that could not be marked dispatched, and
`liveTerminals.provider_unavailable` a provider session that did not open. `prestreamRefusals` cover
the counting provider's rejection or unavailability before a text stream starts. An allowance is null
when accounting is unavailable, on `rate_limited` and `busy`, and on `invalid_request` for a `callId` of
the wrong form, which the service answers without reading the ledger, and on every refusal and
terminal event of background work, whose own code is
`background_exhausted`. A terminal event's `charged` may be null while settlement retries.

An assistant's `carry` is opaque. Server tests check its versioned base64url envelope and replace its
random ciphertext with `wm-carry.v1.<opaque>` before comparing the complete event. They preserve and
compare every other field. Provider tests cover the seal's authentication and continuation behavior.

Run the deterministic checks from the repository root:

```sh
python3 packages/api-contract/ai/passes/generate.py --check
python3 packages/api-contract/ai/grants/generate.py --check
python3 packages/api-contract/ai/wire/generate.py --check
python3 packages/api-contract/ai/check.py --self-test
```

`services/ai/crates/server/tests/wire.rs` also asserts actual serializers, request parsers, HTTP routes
and WebSocket messages against these examples. Its database cases require `AI_TEST_DATABASE_URL` and
create and remove isolated databases. CI requires that variable. All provider traffic in those tests
stays on loopback; no provider key or paid call is used.

The wire includes raw PNG/JPEG `pictureUploads`, `textPictureRequest` references and the preadmission
410 `picture_gone` refusal. `textRequest` retains its inline-image example. The strict checker rejects
mixed references, invalid picture IDs, unknown upload fields and mismatched media signatures.

## Grant allocation

A grant is in force at an instant while its period's `start` is at or before it and its expiry,
`min(end, closedAt)` or `end` when `closedAt` is null, is after it. The grants in force are ordered
by expiry, then start, then reference compared bytewise. A call's reservation fills them in that
order: each gives what it has left, its `amount − spent − held` or nothing for a grant past its
amount, and the next takes the rest. When grants are in force and together they have less left than
the reservation, the call is refused `subject_exhausted`. The allowance sums what every grant in
force has left.
`grants/generate.py` is the reference model of that rule and of the three operations;
`allocation.json` is its output and the contract. `check.py` checks each draw independently: its
legs are grants in force in expiry order, each giving more than nothing and no more than it has
left, together the reservation, and every grant expiring before the last leg's gives all it has
left; a refused reservation is more than the grants in force have left together.

Every instant is an integer of milliseconds since the Unix epoch, a period `{start, end}` holds
`start` and excludes `end`, and every amount is an exact decimal USD string as on the wire.

- `cases[]`: `name`; `at`, the instant; `grants[]` of `{reference, source, period, closedAt, amount,
  spent, held}`, `source` being `subscription` or `owner` and `closedAt` an instant or null;
  `reservation`, what the call reserves, more than nothing; `draws`, the legs it draws in order,
  each `{reference, amount}`, or null;
  and `allowance`, null when no grant is in force, and otherwise `{tier, period, limit, used,
  reserved, remaining, resetsAt, budgetResetsAt, code}` as `AllowanceResponse` holds them for a
  `one` account. `limit`, `used` and `reserved` are sums; `remaining` is the sum of each grant's
  `amount − spent − held` or 0 for a grant past its amount, so it is `limit − used − reserved` plus
  `spent + held − amount` for each grant past its amount; `resetsAt` is the expiry of the
  soonest-expiring subscription grant, or of the soonest-expiring grant when none is a
  subscription; `period` is that grant's, `billing_period` for a subscription and
  `calendar_month_utc` for an owner grant; and `code` is `subject_exhausted` with `budgetResetsAt`
  equal to `resetsAt` when `remaining` is 0, and `ok` with `budgetResetsAt` null otherwise. A null
  `draws` beside an allowance is a call refused `subject_exhausted`; beside a null allowance the
  account has no grant in force and is `free`.
- `sequences[]`: `name`; `stored[]`, the rows held before the first operation, each `{reference,
  accountId, requestedStart, period, closedAt}`, where a `requestedStart` of null is a row stored
  before migration `0004` and `period.start` is the start it was stored with; `operations[]` in
  order, each one of `{operation: "fund", reference, accountId, period, answer}`, `{operation:
  "close", reference, closedAt, answer}` or `{operation: "reopen", reference, answer}`, `answer`
  being `ok`, `replay`, `conflict` or `not_found`; and `grants[]`, every row afterwards in the shape
  of `stored`, ordered by account, then reference, both compared bytewise.

A Fund of a new reference answers `ok` and stores its period as sent, whatever the account's other
grants. A Fund of a held reference answers `replay` when it names that row's account and period. For
a row whose `requestedStart` is null it also answers `replay` when it names that account and end and
a start at or before the stored one, which becomes the row's `period.start` and `requestedStart`. Any
other Fund answers `conflict` and changes nothing. A Close keeps the earlier of its `closedAt` and
the one held; a Reopen clears it. Both answer `ok`, or `not_found` for a reference that funded
nothing.

Cases worked by hand, dates UTC in 2026, each grant of $7 unless stated:

- `two_overlapping_monthlies_the_soonest_expiring_has_room`: at Nov 21, `first` (Nov 1 to Dec 1,
  $2 spent) and `second` (Nov 15 to Dec 15) are both in force. `first` expires first and has $5 left,
  so it gives the whole $0.50 reserved. The allowance sums both: limit 14, used 2, remaining 12, and
  it resets on Dec 1, `first`'s expiry.
- `three_grants_the_two_soonest_hold_it` and `three_grants_spill_through_all_three`: at Nov 21 the
  order is `first` (expires Dec 1, $0.10 left), `second` (Dec 15, $0.30 left) and `yearly` ($80,
  expires Mar 1 2027, $68 left). $0.25 reserved takes `first`'s $0.10 and $0.15 of `second`; $0.50
  takes `first`'s $0.10, `second`'s $0.30 and $0.10 of `yearly`. The allowance reads limit 94, used
  25.6, remaining 68.4.
- `neither_holds_it_alone_and_both_together_do`, `what_both_have_left_together_fits_exactly` and
  `a_reservation_past_what_both_have_left_is_refused`: at Nov 21 `first` has $0.30 left and `second`
  $0.40. $0.49 reserved draws $0.30 on `first` and $0.19 on `second`; $0.70 draws all that both have
  left; $0.700000001 is more than they hold together and is refused `subject_exhausted`. The
  allowance shows remaining 0.7 with `code` `ok` in all three.
- `a_grant_past_its_amount_hides_no_room_another_has`: at Nov 21 a settlement's excess has taken
  `first` (Nov 1 to Dec 1) to $7.50 spent, and `second` (Nov 15 to Dec 15) has $6.60 spent. `first`
  has nothing left and `second` $0.40, so `second` gives the whole $0.25 reserved. The allowance
  reads limit 14, used 14.1 and remaining 0.4, not 0: `first`'s $0.50 overspend takes nothing from
  `second`. Its `code` is `ok`. In `a_grant_past_its_amount_hides_none_of_the_room_the_others_share`
  `second` has $0.30 left and `yearly` ($80, $79.80 spent) $0.20 beside the same `first`: $0.50
  reserved draws $0.30 on `second` and $0.20 on `yearly`, though the three have spent their whole
  limit of 94 between them.
- `an_owner_grant_beside_a_subscription_both_spent`: at Dec 20 the owner grant (Dec 1 to Jan 1 2027)
  and `subscription` (Dec 10 to Jan 10 2027) are both spent, so the call is refused and the allowance
  reads remaining 0, `subject_exhausted`. It resets on Jan 10, the subscription's expiry, with
  `period` `billing_period`: on Jan 1 the owner grant expires but no new one is funded while the
  subscription is in force, so nothing comes back until Jan 10.
- `at_the_earlier_expiry`: `november` (Nov 1 to Dec 1, $5 spent) and `renewal` (Nov 30 20:00 to
  Dec 30 20:00). A millisecond before Dec 1 both are in force, `november` expires first and has room,
  and the allowance reads limit 14, remaining 9. At Dec 1 `november` has expired: `renewal` gives
  the whole reservation and the allowance reads limit 7, remaining 7, resetting on Dec 30 20:00. The
  $2 left on `november` is gone.
- `a_row_stored_before_the_migration_before_its_replay` and `…_after_its_replay`: `november` was
  refunded at Nov 30 22:00, and `renewal` was stored from Dec 1 though its period starts Nov 30
  20:00. At Nov 30 23:00, before the replay, no grant is in force: both `draws` and `allowance` are
  null and the account is `free`. The replayed Fund moves `renewal`'s start to Nov 30 20:00, and at
  the same instant the call draws on it.
