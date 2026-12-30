# The accounts service in Rust

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections and decisions (`D-n`) are numbered so
reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Live since 2026-12-30 (#1184). It took the place of a C++ server, whose code left the repository the same day.

**Scope:** The service that keeps the accounts every product shares, `services/accounts`: its shape, the wire it keeps, and
what it changed on the way from the server before it. How accounts behave is in
[AUTH.md](../../services/accounts/AUTH.md); how the service is made is in its
[ARCHITECTURE.md](../../services/accounts/ARCHITECTURE.md).

**What must not change.** The iPhone's 1.0 is with Apple, built against the server before this one. So every route it or the
website calls keeps its path, its bodies, its statuses and its `code` words.

## §1 The shape

- **D-1 One service, on the same database.** `services/accounts` builds one binary, `windmill-accounts`. It answers on
  two addresses, `server:8080` for Caddy and `server-internal:8081` for the services. Its tables are those of the server
  before it: nothing was copied.
- **D-2 It is no product.** It has no sync engine, so it does not stand on `service_shell`. It uses what the
  [agents' gateway](agents-gateway.md) uses, `service_process` and the connections of `sync_http`, and one crate more
  (D-3).
- **D-3 The browser layer leaves the shell.** `service_shell` kept the origins a browser may call from, the limit on an
  address, how a failure is told and logged, and the type of a secret in the same crate as the engine's host. They are
  `service_web` now, in `packages/service`, which the shell and the accounts service both use. It names no engine and no
  product, and `check-dependencies.sh` holds it to that. Two things stay in the shell. A body is read there in the room
  the engine's callers share, where this service needs a plain bound. An internal door there takes one secret and answers
  `{code, error}`, where this service has one secret for each product and answers a bare status.

```text
services/accounts/
  crates/
    domain/     what an account is and what may be done to it: pure, no I/O, no wire types
    storage/    one repository a table, the Batch that writes them, the migrations
    vendors/    Apple, Google, the mail, Amplitude, and the clients of our own services
    actions/    one file an action: load, decide, write
    server/     the routes, the workers, the settings and main
  tests/wire/   the service judged by what it answers over HTTP, whatever it is written in
```

Dependencies point one way: `server` → `actions` → `storage` → `domain`, as in the products' services. What an action
asks of the outside (an identity provider, the mail, a product's service) is a trait in `domain`, beside the rule that
needs it. `vendors` implements them, `actions` never names it, and only `server` puts the two together.

### §1.1 The domain

| Module | Holds |
|---|---|
| `account` | `Account`: its address, its name, whether it stands, is closing or is final. `close`, `revive`, `rename` |
| `sign_in` | the mailed link and its code as one `SignInMail`; `spend_link`, `try_code`; the store reviewer's code |
| `session` | `Session`: rolled forward once a minute at most, revoked, the replica each product last pushed for |
| `door` | `Door`, an Apple or Google identity that opens an account; `AppleTicket`, its question while it waits; `AppleWalk`, a sign-in at Apple's page in a browser; `GoogleNonce`, what a phone's Google statement is good for once |
| `tool_scope`, `agent_key`, `agent_client`, `consent`, `connection` | what an agent may open and the address its tokens are bound to; a person's own key; the OAuth client, code, grant and tokens |
| `credential` | whose a token is, as a product service is told |
| `owed`, `owed_call` | `Owing`, a change the services must hear of; `OwedCall`, one service's part in it: its lane, its waits, its verdicts. `claimed`, `settle` |
| `retention` | how long events, feedback and errors are kept |
| `apple_revoke` | `AppleRevoke`: the token Apple is still to forget once its door is gone |
| `membership` | what an account holds of Windmill One, by our copy, and where it can be bought |
| `ledger`, `ledger_copy` | the subscriptions' ledger as we read it; what a page of its events comes to here |
| `period_grant`, `owed_unbind`, `debt` | the allowance a paid period funds in the AI service; an erased account's subscriptions, still to be unbound; when an owed step is asked again and when a person hears of it |
| `server_event` | what is recorded of a subscription's life |
| `ai_answer`, `installation`, `ai_pass` | what a person answered about AI services; an app that asks one signed out, and what its network may; what a pass says of its bearer |
| `telemetry` | what an app may tell of its use and under which key; the service's own events, each told to product analytics until it is heard |
| `feedback` | what a person wrote to us, and how long it may be |

### §1.2 One write

- **D-4 Every action writes one `Batch`.** An action loads through repositories, the domain answers what changes, and
  one transaction writes it. Entities that change carry a `version`, and the batch compares it. A lost race is
  `OptimisticLockingError`, and the whole action runs again, up to eight times,
  before the caller is told `503`. A key another write took is a lost race too. No row lock or advisory lock is taken, by a
  sweep either: two that meet do the same work twice and no harm.
- **D-5 Uniqueness belongs to the database.** One address, one account; one identity, one door. An action inserts and
  reads the constraint's answer. It never asks first.

## §2 The wire it keeps

These are fixed. The tests in `services/accounts/tests/wire` pin them.

| What | Its form |
|---|---|
| Session, key and OAuth token | 32 random bytes, base64url without padding; the store keeps the SHA-256 in hex |
| Mailed code | six digits, kept as SHA-256 in hex; 15 minutes, 5 tries |
| Session | 90 days, rolled forward; the cookie `wm_session` with its domains, and the retired domains cleared |
| Apple's refresh token | AES-256-GCM: a 12-byte nonce, the text and the tag, base64url; associated data `windmill sealed secret v1`; the key named by the first 8 bytes of its SHA-256 |
| AI pass | `wm-pass.v1.<kid>.<payload>.<sig>`, Ed25519 |
| Installation | `installation_<digest>` |
| Close | 30 days in which a sign-in brings the account back; its keys and sessions do not come back |
| Which credential speaks | the shared cases of `packages/api-contract/sync/corpus/envelope/credentials.json` |
| Doors between services | [roadmap-service.md](roadmap-service.md) §8.5, [journal-service.md](journal-service.md) §8.4, `packages/api-contract/{ai,subscriptions}` |

`services/analytics` reads `public.users` and `public.events` through the functions of `analytics_reader`. They stay.

## §3 What was not carried over

- **Merging accounts**, with the fence every service kept for it. A door that opens another account answers
  `409 identity-taken`.
- **Rows in `server_errors`.** Nothing reads them. A fault is an error line, which is an issue in Sentry. The table's old
  rows go by their age.
- **The close with a receipt**: `operationId` and `proof` on `DELETE /v1/me`, `POST /v1/account-deletion/result` and the
  table `account_closures`. Only the first Android app sent them. A close can be asked again instead: while the account is
  closing, the same request has the same answer, whoever sends it (AUTH.md).

## §4 Faults the port mended

None changed an answer a correct client gets.

| Before | In the service |
|---|---|
| A wrong code is compared, then counted, so tries sent at once can pass the five | the try is spent in the write that judges it |
| A link or code is spent in one transaction and the session made in another, so a crash between them loses the sign-in | one batch does both |
| A close does not wait for a key being made, so a closed account can keep a live key | both save the account, so the later one begins again |
| Giving an account a door updates the door's owner on conflict, so in a race a Google identity can move to another account | an insert; the constraint's refusal is `identity-taken` |
| A JSON field of the wrong type throws, and the caller reads `500` | typed bodies; `400` with the route's own `code` |
| The limit on links for an address is read, then written, so requests sent at once pass it | each mail takes the next number of its address, which is unique, so of two at once one counts again |
| A pass is counted for an installation in one step and given in the next, so a device can get one while an account takes it | the pass saves the installation too, so the later of the two begins again |
| One of the two services behind Windmill One can be set without the other, so a month paid for may fund nothing | all four settings or none; a store it is not sold in stops the start as well |

## §5 Putting an image in and taking it back

- **D-6 The image is replaced, and the data is not touched.** The deploy stops the server and starts the new one under the
  same names, on the same database. The service is down for the seconds between.
- **D-7 The service migrates as it starts.** The first migration creates every table an empty database lacks and changes
  nothing where they exist.
- **D-8 Going back is an earlier image.** The last image of the server before this one still runs on the database: tokens,
  codes and seals have one form in both, so a session made by one is good in the other. Its hourly sweep then logs an error
  for the table `account_closures`, which migration `0010` drops, and nothing else misses it.
- **The deploy asks first.** `windmill-accounts --check-settings` runs in the candidate's image, on production's own
  settings, before anything is replaced. A setting the service would refuse ends the deploy with the old server serving.

## §6 Open

- **What the deploy keeps for the image before this service** goes once a person has signed in by mail, by Apple and by Google
  in production, and D-8 ends with it: `AI_INSTALLATION_PROXY_MODE`, `SENTRY_LOG_LEVEL`, the health check on the public port
  and a root file system the container can write; the old names in Sentry's rule *Windmill One · follower lag*
  ([RUNBOOK](../../services/subscriptions/RUNBOOK.md) §7); and the stopped container `windmill-migrate-1` on the host,
  which every deploy warns of.
- **`backend/deploy` moves to `deploy/`**, since nothing else is left in `backend/`.
- **Apple's doors on the iPhone** take a credential whose session has ended for signed out, so they may open another account,
  where Google's on a phone refuse it. To be decided once Apple's review of the iPhone's 1.0 is over.
- **Draft PR #610** gives the database a role of its own for the server before this one. It is to be made again for this service.
