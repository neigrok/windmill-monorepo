# AI service contracts

The [AI service specification](../../../docs/foundation/ai-service.md) defines the public and internal
doors. This package supplies executable examples for issuers and callers.

- `passes/vectors.json` pins exact payload bytes, development Ed25519 keys, signatures and pass
  refusals. The published test key cannot open a production service.
- `wire/fixtures.json` covers allowances, public refusals, text requests and events, live controls and
  events, call states, grants, corrections and operator inspection.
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
