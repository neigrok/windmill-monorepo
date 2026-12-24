# backend — the C++ surface

One C++20 binary, `windmill_server`: the accounts every product shares. Roadmap, gym and journal are services of their own
under `services/`, each with its own database, sync endpoints, REST and MCP; this server never reads their data. Brand-wide
rules live in the root `CLAUDE.md`, the monorepo map in `STRUCTURE.md`. This file is only what is true inside this tree.

## Layering

`platform/` is the whole server: auth, OAuth and agents' keys, entitlements, email, telemetry and the HTTP host, in four
shared layers, `domain/` (pure), `application/` (services over ports), `ports/` (the abstractions) and `adapters/` (one
subfolder per messy edge). A feature small enough to read whole keeps all its layers in one folder of its own, listed
below. The backend keeps no AI allowance and calls no model provider: the AI service
(`services/ai`) is the only ledger and the only provider caller.
`platform/ai_installations/` holds server-issued anonymous Coach credentials, their network admission and the one
account each installation is bound to for good.
`platform/ai_passes/` holds the optional Ed25519 issuer and `POST /v1/ai/passes`; it reads identity and entitlement facts without funding a grant,
and signs the server pass journal's service asks for over the internal listener (`SignServerPass`), which the door never
issues. `platform/ai_service/` is the backend's client of the AI service's grants door
under the funding secret (`AiGrants.h`, `AiGrantsClient`); `AiTiers.h` holds the tier amounts the backend quotes
to devices, which `test/deploy/ai_infrastructure_test.py` keeps equal to the service's tier table.
`platform/ai_consent/` holds the account's answer to the ask before Coach, Talk and Echoes use an AI
service, the last one given winning (`AiConsent.h`), the action that takes one (`AnswerAiFeature`), the `ai_consent` table (`PgAiConsent`) and
`GET`/`PUT /v1/me/ai-services` (`AiConsentApi`, AUTH.md).
`platform/product_services/` holds what the platform and the product services say to each other, for each of
`domain/ProductService.h`'s three: the settings that configure one (`ServiceSettings`), the calls owed to it and their
table (`OwedCalls.h`, `PgOwedCalls`), owed in the transaction of the change that owes them (`PgServiceOwing`, behind
`adapters/postgres/ServiceOwing.h`), the sweep that makes them (`CallSweep`, `CallAttempts`), the client of its doors
(`ServiceDoorsClient`) and roadmap's fork at sign-up (`RoadmapSignupFork`). The doors the services call are
`adapters/http/InternalDoors` (RUNNING.md §4).
`platform/subscriptions/` follows the Windmill One subscription service's feed into `account_entitlements`, the
backend's own copy of every account's entitlement ([subscriptions.md](../docs/foundation/subscriptions.md) §6.1): the
feed's vocabulary and cursor (`Feed.h`), the copy and the seam each entry passes through (`EntitlementCopy.h`), the
worker (`FeedFollower`), the Postgres copy, the recorder of the feed's lifecycle events into the `/v1/events` store
(`PgLifecycleEvents`, §10) and the grant each paid period owes the
AI service ([ai-service.md](../docs/foundation/ai-service.md) I-7): the row and its rules (`PeriodGrants.h`), recorded
in the page (`GrantRecorder`, `PgPeriodGrants`) and brought to the service's grants door until it takes it
(`GrantSweep`), which only reports what waits while `AI_INTERNAL_URL` and `AI_FUNDING_SECRET` are unset, one alone refusing to start; an
erasure keeps the account's grants without it until the service has taken their Close; the client of the
service's internal doors, what the service's claim door answers (`AppStoreClaim.h`), an account's hold on Windmill One
read from its row and what a device is shown of it (`WindmillOne.h`), which `Entitlements::hasWindmillOne` answers
from, the doors a device calls (`SubscriptionApi`, §5.3): `GET /v1/subscription` and
`POST /v1/subscription/app-store/claims`, which forwards a signed transaction to the service, an account's claims one
at a time, and answers from the copy once the follower brings it there, or 202 as the copy stands, and the unbind each
deleted account owes the service (§6.4): recorded by a trigger on every delete of a `users` row (`db/schema.sql`),
tried once an erasure commits (`PgOwedUnbinds`, the share `main.cpp` hands `PgAuthRepository`) and every minute until
the service takes it (`AccountUnbinds.h`, `UnbindSweep`). Both sweeps, and the sweep that revokes a deleted Apple
door's refresh token at Apple (`application/AppleRevokeSweep`, AUTH.md), are instances of one sweep of what the backend
owes another service (`application/OwedSweep.h`), which holds an attempt's line, its failure and its windowed report and
paces a delivery still owed by `domain/Owed.h`; each supplies what is due, how one is delivered and its words. The follower and the unbind sweep are off while
`SUBSCRIPTIONS_INTERNAL_URL` and `SUBSCRIPTIONS_INTERNAL_TOKEN` are unset, and then a claim answers 503; the copy is
read and a deleted account's unbind recorded either way.

The composition root is `platform/infra/main.cpp`: it builds every collaborator, registers every route and is linked into
`windmill_server` alone.

`db/schema.sql` builds the whole database, in order and idempotent (`create … if not exists`); the deploy re-applies it every
time, and it drops none of the old products' tables. `db/old_products.sql` holds the tables the products left behind, frozen, for the tools that copy
their data, and `db/drop_old_products.sql` drops them, by hand (RUNNING.md, The old products' tables).

## Build and test

```sh
cmake -S . -B build                             # RelWithDebInfo by default (CMakeLists.txt:15)
cmake --build build -j8
ctest --test-dir build --output-on-failure      # four C++ suites and fourteen script checks (RUNNING.md §7)
```

Drogon and libpqxx are the two vendor dependencies, and the configure fails without either. libpqxx
comes from the system (`RUNNING.md` §1). Drogon is its pinned release with the patches in
`third_party/drogon`, which the configure builds once into a cache and the image builds in a layer of
its own: a request keeps every header line it was received with (`headerOccurrences()`), a response
keeps a cookie per name, domain and path, and a request whose field lines or framing RFC 9112 calls
invalid is refused. Its headers come first on every include path, so an unpatched Drogon installed
beside the others never shadows them.

Every C++ test file is named by hand in one of four `add_executable` lists in `CMakeLists.txt`. A test
file not in a list never runs.

The credential rule is shared with the product services: `CredentialsTest` replays
`../packages/api-contract/sync/corpus/envelope/credentials.json`, which CMake finds through `WM_API_CONTRACT_DIR` and the
image build receives as the named context `contract` (`Dockerfile`, `.github/workflows/backend.yml`). Postgres cases run under
`WM_PG_TEST` against `DATABASE_URL`, a database `db/schema.sql` built, and are skipped without them (`RUNNING.md` §7).

`RUNNING.md` is the local walkthrough, `deploy/README.md` the production runbook.

## Every Postgres connection comes from the pool

`platform/adapters/postgres/PgPool.h` is the only place this process opens a connection, and it
holds at most 20. A repository stores a `std::shared_ptr<PgPool>`, never a connection string, and
borrows for exactly one transaction:

```cpp
PgLease conn{*pool_};      // the borrow, returned when it goes out of scope
pqxx::work txn{*conn};     // declared second so it destructs FIRST and can still roll back
```

That order and that ceiling are both load-bearing: a closed loopback connection holds one of macOS's
16,384 TCP ephemeral ports for 30 seconds, and the whole machine shares that pool.

- Every pooled connection runs under a 5 s `statement_timeout` and with `jit` off. Statements here are
  short and planned on each call; production's Postgres 16 otherwise compiles any plan the planner prices
  past its JIT threshold, and a recursive walk is priced there whatever the tables hold, which costs
  about a second per call. The local Homebrew Postgres has no JIT, so only production shows it.
- Work that must answer in bounded time opens `StatementLimits` (`platform/application/StatementLimits.h`)
  around its statements: every lease borrowed on that thread meanwhile waits for a lock at most their
  wait and runs nothing past their deadline, and goes back to the pool under its own settings. The mark of a
  forwarded event opens one (`PgEventRepository`).
- Tests borrow from `test/PgTestPool.h`, one pool per binary — never a connection per case.
- Local `DATABASE_URL` is the unix socket (`postgresql:///windmill?host=/tmp`), which costs no
  ephemeral port. Production keeps TCP.
- Never load-test with one `curl` per request. Pass every URL to one `curl` so it reuses the
  connection.

## A green local build is not a green CI

macOS/Homebrew and the CI Linux image disagree on three things that compile green on one side and fail
on the other:

- **libpqxx** names a result row `pqxx::row_ref` on macOS and `pqxx::row` on Linux. Read rows through
  `pqxx::result`, or take the row as a template parameter — never bind a `pqxx::row`.
- **jsoncpp** writes a non-finite double as a token no parser reads back, and older builds throw
  instead, so the two toolchains can disagree on the same value.
- **The order a call's operands run in** is unspecified: Clang runs `a() + b()` left to right, GCC can
  run `b()` first. When one side reads what the other side writes (a door's answer, then what the door
  stored), take the first into a variable before the second.

Watch `gh run list` after every backend push, because **a push to `main` IS a deploy**.
`.github/workflows/backend.yml` builds, tests and publishes the image, and a green run triggers
`deploy.yml` on that exact sha with nobody in the loop. Red `ctest` ships nothing; a hand-dispatched
`deploy.yml` with an older sha is the rollback.
