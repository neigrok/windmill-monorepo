# The accounts service in Rust

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections and decisions (`D-n`) are numbered so
reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Live since 2026-12-30 (#1184, §6). The C++ stays in the repository until 2027-01-06, for the way back (§5,
step 6). The owner asked on 2026-12-29 for the last C++ to go.
Merging one account into another was removed the same day, ahead of this.

**Scope:** `backend/` is the last C++ in the repository: one program, `windmill_server`, which keeps the accounts every
product shares. This document settles the Rust service that takes its place, `services/accounts`: its shape, the wire it
keeps, the faults it does not carry over, and how it is put in. How accounts behave stays in
[AUTH.md](../../backend/AUTH.md), which moves beside the service.

**What must not change.** The iPhone's 1.0 is with Apple, built against today's server. So every route it or the website
calls keeps its path, its bodies, its statuses and its `code` words, and nobody is signed out by the change.

## §1 The shape

- **D-1 One service, on the same database.** `services/accounts` builds one binary, `windmill-accounts`. It answers on
  the two addresses the server answers on today, `server:8080` for Caddy and `server-internal:8081` for the services,
  so no other program is told of the change. Its tables stay where they are: nothing is copied.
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
  tests/api/    the happy paths, laid out as the routes are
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
  before the caller is told `503`. A key another write took is a lost race too. This replaces the row locks and advisory locks of
  `PgAuthRepository`, and the sweeps' own (`PgSweepMutex`): two that meet do the same work twice and no harm.
- **D-5 Uniqueness belongs to the database.** One address, one account; one identity, one door. An action inserts and
  reads the constraint's answer. It never asks first.

## §2 The wire it keeps

These are fixed. A test pins each before any Rust is written (§5, step 2).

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
| Settings | the same variables, so the deploy's environment does not change |

`services/analytics` reads `public.users` and `public.events` through the functions of `analytics_reader`. They stay.

## §3 What is not carried over

- **Merging accounts**, with the fence every service kept for it. Removed already. A door that opens another account
  answers `409 identity-taken`.
- **Rows in `server_errors`.** Nothing reads them. A fault is an error line, which is an issue in Sentry. The table's old
  rows still go by their age.
- **The close with a receipt**: `operationId` and `proof` on `DELETE /v1/me`, `POST /v1/account-deletion/result` and the
  table `account_closures`. Only the first Android app sent them. The iPhone and the website send `{account}`, and the
  new Android app has no such code.

## §4 Faults the port mends

Each was found reading the C++ code. None changes an answer a correct client gets.

| Today | In the service |
|---|---|
| A wrong code is compared, then counted, so tries sent at once can pass the five | the try is spent in the write that judges it |
| A link or code is spent in one transaction and the session made in another, so a crash between them loses the sign-in | one batch does both |
| A close does not wait for a key being made, so a closed account can keep a live key | both save the account, so the later one begins again |
| `bindIdentity` updates the owner of a door on conflict, so in a race a Google identity can move to another account | an insert; the constraint's refusal is `identity-taken` |
| A JSON field of the wrong type throws, and the caller reads `500` | typed bodies; `400` with the route's own `code` |
| The limit on links for an address is read, then written, so requests sent at once pass it | each mail takes the next number of its address, which is unique, so of two at once one counts again |
| A pass is counted for an installation in one step and given in the next, so a device can get one while an account takes it | the pass saves the installation too, so the later of the two begins again |
| One of the two services behind Windmill One can be set without the other, so a month paid for may fund nothing | all four settings or none; a store it is not sold in stops the start as well |
| `main.cpp` has 969 lines and reads its variables throughout | `Settings::new(&variables)`, which refuses to start on a wrong one, naming it |

## §5 The way there

Each step lands by itself, and the server works after each.

1. **Cut.** Merging and its fence. *Done.*
2. **Pin.** Tests in Python that start a real program and speak HTTP to it: each sign-in, sessions, keys, the OAuth
   walk, the close and its end, the internal doors. They take the program's path, so the same tests judge the C++
   server today and the Rust service after. *Done*, in `services/accounts/tests/wire`. The mail service and the products
   are played by a local server. Apple and Google are not, since the C++ server names their addresses itself: the tests
   begin at the ticket Apple's door leaves, and end where Google's door sends the browser. The Rust service takes both
   addresses as settings, so `provider_exchange_test.py` judges the exchange itself, on that service alone.
3. **`service_web`** (D-3). *Done.* The products keep their behaviour; their tests say so.
4. **Build**, in this order, each with its routes: sign-in and sessions; doors; keys and OAuth; the internal doors and
   owed calls; the close and its erasure; Windmill One; AI answers, installations and passes; telemetry.
   *Sign-in by mail, by Apple and by Google, sessions, the profile, keys, OAuth, the internal doors, the owed calls, the
   close, Windmill One, what the AI services need and telemetry are done*, and the service passes every pinned test.
   `windmill_one_test.py` plays the ledger and the AI service, and holds for both servers.
   Apple in the browser, which the Android app needs (D-16 of `docs/foundation/android.md`, on the branch
   `android-app`), is written here and never in C++, *done*
   ([ARCHITECTURE.md](../../services/accounts/ARCHITECTURE.md), Apple in a browser). So is Google on a phone, *done* (`/v1/auth/google/nonce` and
   `/native`): a nonce taken once, an identity token made out to `GOOGLE_CLIENT_ID` with that nonce as it was given, and
   `identity-taken` naming its provider. A credential whose session has ended is refused there. Apple's doors still
   take it for signed out, as the C++ server does, and may open another account: to be decided once the iPhone's review
   is over. A nonce that is spent or old and a token that proves nobody are two codes.
5. **Swap** (§6). The image, the deploy and the first migration are in one pull request, whose merge is the swap.
6. **Remove.** `backend/platform`, its tests, CMake, Drogon, the image and the C++ jobs of CI. `backend/db` and
   `backend/AUTH.md` move into the service, `backend/deploy` to `deploy/`. The receipt's table is dropped. What the
   deploy keeps for the old image goes: `AI_INSTALLATION_PROXY_MODE`, `SENTRY_LOG_LEVEL`, the health check on the public
   port and a root file system the container can write. So do the old names in Sentry's alert rule, and the stopped
   container `windmill-migrate-1` on the host, which every deploy warns of.

## §6 The swap

- **D-6 The image is replaced, and the data is not touched.** The deploy stops the server and starts the service under
  the same names, on the same database. The service is down for the seconds between.
- **D-7 The first migration takes the schema as it stands.** It creates every table an empty database lacks and
  changes nothing where they exist, as `schema.sql` does on each deploy. The second adds `version`, `not null default
  1`, since 0 is an entity no row holds yet, and numbers an address's mails; the third does the same for doors and
  Apple's tickets, the fourth for keys, grants and tokens, the fifth makes the table of Google's nonces, the sixth
  versions the revokes owed to Apple, the seventh the ledger's cursor, the grants and the unbinds, and the eighth
  the answers, the installations and the networks' counts. A trigger moves
  a grant's version for a writer that knows of none, as the schema's own at an erasure does. All only add, so the C++
  image still runs on the database after them.
- **D-8 Going back is the old image.** Tokens, codes and seals have the same form in both, so a session made by one is
  good in the other. This holds until step 6, which therefore waits a week after the swap.
- **What the deploy must set.** `WINDMILL_API_URL` and each product's `_INTERNAL_URL`, `_INTERNAL_SECRET` and
  `_PLATFORM_SECRET`, the six secrets all different. The C++ server starts without them; this service refuses to. The ledger's address and
  token and the AI service's address and secret are set together or not at all.
- **A report on an answer of Coach's** (`context: coach-answer` on `/v1/feedback`) may be 32 KB long, on this service alone. The
  Android app needs it before its closed test.
- **The deploy asks first.** `windmill-accounts --check-settings` runs in the candidate's image, on production's own
  settings, before anything is replaced. A setting the service would refuse ends the deploy with the old server serving.
- **Nobody applies `schema.sql` any more.** The one-shot `migrate` is gone, and the service migrates as it starts. An old
  image does not need it: the C++ server passes the same wire tests on the migrated tables.
- **An alert looks for other words.** The ledger's copy is told of under `accounts.ledger`, so Sentry's rule *Windmill
  One · follower lag* is given the new names beside the old before the swap
  ([RUNBOOK](../../services/subscriptions/RUNBOOK.md) §7).
- **The order on the day:** a backup by hand; the pinned tests green against the Rust image; the swap; then
  the rows 1 to 9 of `_sqlx_migrations`, a sign-in by mail, by Apple and by Google, an agent's call through `/mcp`, and a push from the phone.

## §7 Open

- **Draft PR #610** gives the database a role of its own for the C++ server. It was made before the swap, so it is made
  again for this service.
- **The branch `android-app`** changes the product crates. Step 3 moves files under it, so whichever lands second
  is rebased.
