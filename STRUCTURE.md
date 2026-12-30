# Repository structure

Windmill has three products—roadmap, journal and gym—with one account. Each product's backend is a service of its own;
the accounts they share are the server's, `services/accounts`. The repository groups code by surface, then product.

```text
backend/                    the deployment, the schema, and the C++20 server that services/accounts took the place
                            of, kept until no rollback needs it
  platform/                 auth, OAuth, agents' keys, subscriptions, email, telemetry and AI access
    product_services/       what the platform owes the product services (roadmap, gym, journal) and calls on them
    infra/                  the server's composition root
    ai_passes/              optional Ed25519 pass issuer for the AI service
  db/                       idempotent schema
  deploy/                   Docker Compose, Caddy and production configuration
  test/                     platform/ and deploy/
web/                        Vite/React superapp for all three products
  src/
    main.jsx                entry point
    styles/                 shared tokens and global styles
    telemetry/              product-neutral telemetry
    platform/               browser sync runtime, product-neutral domain kit, Coach engine, AI client
                            and the translator
    design-system/          shared components
    showcase/               component and product gallery
    shell/                  router, product registry, account, billing and shared navigation
    products/               roadmap/, journal/ and gym/
  test/                     mirrors the source
apps/
  ios/                      App/ (the roadmap, journal and gym app), Sync/ (the sync engine client),
                            Domain/ (the domain kit, the gym, journal and roadmap domains on it),
                            Agent/ (the Coach engine), WindmillKit/ (its AI client and runtime),
                            SyncTestingSurface/ and the dev-only SyncProbe/ app
  android/                  Windmill for Android, whose rules are packages/device; so far its frame: app/, the one
                            activity and the pages that stand on it, shell/, the menu of the rooms and You, journal/,
                            gym/ and roadmap/, a room each, still empty, design/, the look and the parts of a screen,
                            held to what Figma says, gallery/, all of them on one page, pictures/, which holds what is
                            drawn to the pictures kept, core/, the Rust library and the Kotlin it is called through,
                            both made by the build, words.mjs, which takes the words from the iPhone's catalog, and
                            drive/, which goes through a build on a phone from the Mac
packages/
  api-contract/             shared wire contracts, executable golden fixtures and the JS sync core/client
    agent/                  shared device Coach turn stories and their checker
  sync/                     Rust workspace of the sync engine's server half (docs/foundation/sync-server.md)
  products/                 Rust workspace of what each product is, whoever runs it: the crates roadmap, gym and journal,
                            its records, rules, plans and reads, on which its service and the phone's app stand, and
                            vectors, which puts the contract's shared cases to them
  device/                   Rust workspace of a phone's app below its screens (docs/foundation/android.md): the crates
                            app, the one door every call passes, and android, its binding to Kotlin
  service/                  Rust workspace of what every product's service shares around its product: the crates
                            mcp, the MCP protocol, process, any process's variables, telemetry and limit on an
                            address, and shell, the credentials, internal doors, public layer, settings, start and
                            stop
services/
  agents-gateway/           The one address of agents, /mcp, in front of every product's service: one Rust crate,
                            the binary windmill-agents-gateway, which joins their lists and sends each call on;
                            functional tests against two made-up products in tests/api
  accounts/                 Rust workspace of the accounts every product shares, the server: the crates domain,
                            storage, vendors, actions and server, which builds the binary windmill-accounts;
                            tests/wire judges it and the C++ server by the same wire
  embedder/                 HTTP sidecar for journal passage vectors
  ai/                       Rust workspace for AI admission, provider calls and allowance accounting:
                            domain, providers, storage, server; test-only pass signer
  subscriptions/            Rust workspace of the Windmill One subscription service: the crates domain,
                            app_store, storage and server, and the test-only App Store payload signer
  analytics/                Rust workspace of the analytics service: the crates domain, sources, telegram,
                            storage and service, which builds the binary analytics
  roadmap/                  Rust workspace of roadmap's backend over its rules in packages/products: among its crates
                            server, the binary windmill-roadmap on packages/service: the apps' routes, the share
                            and gallery pages, the sign-up fork doors and the listing worker; functional tests in
                            tests/api
  journal/                  Rust workspace of journal's backend over its rules in packages/products: the crates
                            echoes, what is owed of a page and the choice of its echoes, binding, journal on
                            the sync library's ports, storage, its PostgreSQL tables, models, the AI service,
                            the embedder and the platform's passes as Echoes asks them, actions, the worker's
                            steps and what the doors call, and server, the binary windmill-journal on
                            packages/service: the apps' routes, the door for the answer about Echoes, the
                            worker and the watch over owed work; its tests claim journal's sync corpus, and
                            the functional ones are in tests/api
  gym/                      Rust workspace of gym's backend over its rules in packages/products: the crates
                            binding, gym on the sync library's ports, storage, its PostgreSQL tables, actions,
                            what its doors ask for, mcp, an agent's 24 tools, rest, what a link opens, and server,
                            the binary windmill-gym on packages/service; its tests claim gym's sync corpus and the
                            histories a link opens, and tests/api drives the service whole
tools/                     standalone operational tools
  local-stack/              runs every backend program and the web app on one machine behind one origin, routed as production's Caddy
  web-e2e/                  drives the web app in Chromium on the local stack: signed-out work, sign-in, a second browser, sign-out
  roadmap-e2e/              drives the Roadmap room on the local stack, for the iPhone's suites
  gym-e2e/                  drives the gym on the local stack, for the iPhone's suites, with an account for each case
  release-e2e/              drives the iPhone's Release build on the local stack over a full account, before every TestFlight upload
  coach-e2e/                drives Coach on the local stack, and the device engines through local pass and AI services
  talk-e2e/                 drives Journal Talk on the local stack, for the iPhone's suite and in Chromium
  agents-e2e/               signs an agent in through the official MCP client, on the local stack or at any other Windmill
  reviewer-account/         makes and fills the account a store's reviewer signs in to
  mac-build-slots/          lets two builds at a time run on the Mac that every session shares, and sends iOS jobs to a second Mac

docs/                       product strategy, current contracts, design canon and unresolved work
.github/workflows/          build, test, release-input and deployment workflows
```

## Dependency rule

**Platform is product-neutral. Products depend on platform, never the reverse or on each other.**
Composition roots may import each product to assemble the application. Product-specific mechanisms
stay in their product even when their names sound generic; roadmap owns its tree domain and
room machinery.

- **Backend:** the server holds no product. A product's service asks it who a credential is over the internal
  listener, and the server calls the service only with what it owes it: a name, a revocation, an erasure.
- **Web:** `shell/products.js` composes product route tables and settings sections. Shared settings
  and marketing surfaces consume that registry, and `shell/replicas.js` builds the browser's sync stores
  from the rails each product declares there. Showcase reaches a product only through its
  `showcase.js` entry point; `test/shell-boundaries` checks those imports.
- **Native:** iOS implements roadmap, journal and gym in one app (`apps/ios/App`). It holds a
  sync engine client, which names no product, and the domain kit with the product domains on it. Android's rules are
  Rust: `packages/device` over `packages/products`, called from `apps/android`, which draws and decides nothing.

The web's raw design tokens live in `web/src/styles/tokens/`, the iPhone's colours in
`apps/ios/App/Sources/Theme/Theme.xcassets`.

## CI and deployment

| Workflow | Responsibility |
|---|---|
| `backend.yml` | build and run C++ tests in Docker and their Postgres cases; require each Rust service's checks before publishing server, embedder, subscriptions, AI, analytics, roadmap, gym and journal images; provision every product's database beside the other ledgers |
| `web.yml` | install, test and build web; rsync trusted builds to the VPS |
| `ios.yml` | parallel packages/builds and the App's test lanes (`ios-app-tests.yml`: unit tests and UI smoke on a pull request and on main; every UI class in `ios-nightly.yml`); Sync, Domain, Agent, WindmillKit, SyncTestingSurface and SyncProbe tests, engine/SyncProbe simulator builds, and App Debug/Release builds with Xcode 27.3 |
| `ios-release.yml` | archive the app and upload it to App Store Connect, dispatched by hand |
| `embedder.yml` | check pinned vectors and the sidecar HTTP process |
| `ai.yml` | dependency boundaries, formatting, Clippy, fixture and Postgres tests; hardened image smoke and AI database isolation |
| `sync.yml` | check the sync server library's crate dependency rule, formatting, Clippy with warnings denied and tests, which run the golden corpus files it claims and give every other one a standing |
| `service.yml` | on a change to what the products' services share or the sync-server library it builds against: check the package's crate dependency rule, formatting, Clippy with warnings denied and tests, which serve two made-up products whole over PostgreSQL |
| `products.yml` | on a change to a product's rules in `packages/products` or the vectors they claim: check that they stand alone and apart, formatting, Clippy with warnings denied and tests, which claim the server's read vectors in `packages/api-contract/roadmap/domain` and `packages/api-contract/gym/domain` |
| `android.yml` | on a change to `apps/android`, `packages/device` or `packages/products`: check the crate dependency rule, formatting, Clippy with warnings denied and tests of `packages/device`; check which of the app's modules names which, its words against the iPhone's, the theme against what Figma says, every part and the frame around the rooms against their pictures, and Back; put every shared case to the products through the app's binding; build the release and check its size, pages, symbols, permissions and languages; go through the app and drive the probe on an emulator, the newest Android on a pull request and the oldest the app serves each night |
| `subscriptions.yml` | check the subscription service's crate dependency rule, formatting, Clippy with warnings denied and tests; build its image and run it; check its wire fixtures are what `generate.py` writes and pass `check.py` |
| `analytics.yml` | on a change to the analytics service, its database's provisioning or what it reads (`packages/api-contract/ai`, `backend/db/schema.sql`): check its crate dependency rule, formatting, Clippy with warnings denied and Postgres tests, which read the AI door's shared example with the service's own adapter and check the AI's shared pools keep one name for each kind; analytics database isolation; the backend reader, which on a database built from `schema.sql` gets every function's count and no table, and fails on a dropped or renamed column a function reads; build its image and run it hardened until it holds its lock, turns healthy and stops on SIGTERM |
| `roadmap.yml` | on a change to the roadmap service, the sync-server library, the shared service package and roadmap's rules it builds against, its database's provisioning or its block in the production compose file: check its crate dependency rule, formatting, Clippy with warnings denied and Postgres tests, which claim roadmap's corpus in `packages/api-contract/roadmap/sync` and the sync corpus's credentials vectors; build its image and run it until it creates and claims its store, turns healthy, answers an address past its rate `429` and stops on SIGTERM; run the image as the production compose file does, its internal listener answering on `internal-doors` alone |
| `journal.yml` | on a change to the journal service, the sync-server library, the shared service package and journal's rules it builds against, the vectors it claims, its database's provisioning or its block in the production compose file: check its crate dependency rule, formatting, Clippy with warnings denied and tests, which need PostgreSQL and Node: they claim journal's corpus in `packages/api-contract/journal/sync`, replay random histories against the JS reference and drive the service beside played ones; build its image and run it until it creates and claims its store, turns healthy and stops on SIGTERM; run the image as the production compose file does, its internal listener answering on `internal-doors` alone |
| `gym.yml` | on a change to the gym service, the sync-server library, the shared service package and gym's rules it builds against, the vectors it claims, its database's provisioning or the production compose file: check its crate dependency rule, formatting, Clippy with warnings denied and tests, which need PostgreSQL and Node: they hold what a link opens to the histories of `packages/api-contract/gym/domain/training-reads.json`, claim gym's corpus in `packages/api-contract/gym/sync`, and replay random histories against the JS reference; build its image and run it as `roadmap.yml` runs roadmap's |
| `ops-ci.yml` | on a change to a script the ops workflows run on the production host: test it on synthetic data, reaching no server |
| `tools.yml` | run the Mac build slots' tests |
| `contract.yml` | check the sync corpus and each product's are what the JS reference generates; run the reference's tests and a fixed-seed replay fuzz |
| `coach.yml` | check the shared Coach turn stories match their declarations and the AI wire shapes, and Journal Talk's stories match theirs, the pause rule, the AI wire's live messages and the mark's registry row |
| `deploy.yml` | deploy a successful backend main-push SHA or a main-reachable commit SHA |

Build workflows skip Markdown-only changes within their surface. Shared API contracts still trigger
their consumers; web also checks its email README and the verify skill because tests read them.

Backend Postgres integration cases require `WM_PG_TEST` and an isolated database (`DATABASE_URL`,
initialized as [RUNNING.md §7](backend/RUNNING.md#7-tests) describes).
The Docker build skips them; backend CI runs them in that image against a Postgres service. Tests never call a real
model: they use deterministic fakes and fixtures ([RUNNING.md](backend/RUNNING.md#model-calls-in-tests)).

The web deploy must land first on a fresh host because the embedder mounts its weights from the
served web directory. See [deployment](backend/deploy/README.md) and
[embedder operations](services/embedder/README.md).

## Documentation map

- [Backend rules](backend/CLAUDE.md), [local setup](backend/RUNNING.md),
  [authentication](backend/AUTH.md) and [authorization](backend/AUTHZ.md).
- `docs/foundation/` holds specifications that apply to more than one product or platform:
  [the sync engine](docs/foundation/engine.md) for every product and surface, built in the server library
  (`packages/sync`) each product's service stands on and the JS (`packages/api-contract/sync/reference/core` and `client`,
  with the browser runtime in `web/src/platform/sync`) and Swift (`apps/ios/Sync`) clients;
  [the sync client in Rust](docs/foundation/sync-client.md), a design not yet
  built, which writes the client's decisions once, as a library in `packages/sync` that the web hosts first;
  [the domain kit](docs/foundation/domain-kit.md), the pure-logic layer every feature domain on a device is
  declared on, built in Swift (`apps/ios/Domain`) and JS (`web/src/platform/domain-kit`); and
  [phone-hosted Coach abilities](docs/foundation/mobile/gym_coach.md), the ability catalog, executors and records
  every gym Coach surface shares.
  [The subscription service](docs/foundation/subscriptions.md) for Windmill One is being built; what
  exists is in its [ARCHITECTURE.md](services/subscriptions/ARCHITECTURE.md).
  [The AI service](docs/foundation/ai-service.md), the only AI allowance ledger and the only caller of a model
  provider, is implemented under `services/ai`; its [architecture](services/ai/ARCHITECTURE.md) names the
  running boundaries. The backend keeps no allowance and holds no provider key.
  [The analytics service](docs/foundation/analytics-service.md), which reads the other services and sends
  the owner business alerts and reports through Telegram, is being built; what exists is in its
  [ARCHITECTURE.md](services/analytics/ARCHITECTURE.md).
  [The roadmap service](docs/foundation/roadmap-service.md), roadmap's backend, serves roadmap's sync, REST, pages and
  MCP; its [ARCHITECTURE.md](services/roadmap/ARCHITECTURE.md) says
  how it is built.
  [The journal service](docs/foundation/journal-service.md), the journal's backend, serves the journal's sync, its
  echoes and the worker that finds them; its [ARCHITECTURE.md](services/journal/ARCHITECTURE.md) says how it is built.
  [The gym service](docs/foundation/gym-service.md), gym's backend, serves gym's sync, share links and MCP; its
  [ARCHITECTURE.md](services/gym/ARCHITECTURE.md) says how it is built.
  [Windmill for Android](docs/foundation/android.md), a new app that stands on the Rust client, is being built; the app
  before it is removed. What stands of the new one is in [packages/device](packages/device/ARCHITECTURE.md), below the
  screens, and in [apps/android](apps/android/README.md).
  [The table of its screens](docs/design/android/screens.md) says what becomes of each of the iPhone's.
  [Agents on the tree](docs/foundation/roadmap-agents.md), which lets agents take a roadmap's steps by themselves,
  is designed and not built.
  [One address for agents](docs/foundation/agents-gateway.md) serves `/mcp` in front of every product's tools; the
  gateway's [ARCHITECTURE.md](services/agents-gateway/ARCHITECTURE.md) says how it is made.
  [The accounts service](docs/foundation/accounts-service.md), which took the place of the C++ server under `backend/`,
  is being built; its [ARCHITECTURE.md](services/accounts/ARCHITECTURE.md) says how, and `services/accounts/tests/wire`
  holds the wire it has to keep.
  [The Coach engine](docs/foundation/coach-engine.md) supplies product-neutral device turn libraries
  and AI clients, with shared stories under `packages/api-contract/agent`.
  [Roadmap Coach](docs/foundation/roadmap-coach.md), the roadmap's Coach whose
  abilities run on the device's copy of a roadmap, is open on the web and in the iPhone's room.
  [Gym Coach on the AI service](docs/foundation/gym-coach-on-ai-service.md), which moves gym Coach onto
  that engine on every surface, is built on the web and on the iPhone, and the server's Coach is closed
  and deleted.
  [Roadmap on the sync engine](docs/foundation/roadmap-on-the-engine.md), which moves roadmap's records and rules
  onto the engine and the domain kit, is built, and production's roadmaps sync through the engine. Of [Roadmap on iOS](docs/foundation/roadmap-ios.md), the iPhone's Roadmap room on
  them, the Swift domain's reads, entities, rule book and actions
  (`apps/ios/Domain/Sources/RoadmapDomain`) and the Graph's picture (`apps/ios/Domain/Sources/RoadmapLayout`) are
  built and nothing else. [Journal Talk](docs/foundation/journal-talk.md), live speech to text through the AI
  service, is specified, and of it the journal's mark row, the iPhone's journal domain of Talk, its pass for a use,
  live connection and reads, its microphone capture, the check of who may talk and the driver that runs a take are
  built; no screen calls the driver yet. Of
  [the web as a device](docs/foundation/web-device-parity.md), which makes
  gym and journal on the web work as they do on a phone, the shared domain's part, the gym room drawn from the
  browser's copy, a workout logged on the web, the signed-out gym with its join at sign-in, the journal's reads of its
  own copy and Coach during a workout are built; the web's writing of the rest settings is not. [Echoes on the AI service](docs/foundation/echoes-on-ai-service.md), which
  moves the journal's two background model calls there, is built.
- [The iOS app](apps/ios/App/README.md) documents signed-in routine onboarding.
- [Web rules](web/CLAUDE.md) and [iOS](apps/ios/README.md).
- [Product direction](docs/PRODUCT_LOG.md) and [design consistency gaps](docs/design/consistency.md).
  `docs/design/` holds written canon; Figma holds the drawings.
