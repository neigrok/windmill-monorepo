# Product service package — architecture

What every product's Rust service shares around its own product: who a caller is, the internal doors, the public
layer, the settings, the telemetry, the start and the stop, and the MCP protocol. It stands on the
[sync-server library](../sync/ARCHITECTURE.md) and names no product. Its first user is
[roadmap's service](../../services/roadmap/ARCHITECTURE.md).

## Crates

- **`service_mcp`**, the MCP protocol with no HTTP in it.
- **`service_process`**, what any process of ours has around it, whether or not it serves a product: the variables it is
  started with, the lines and reports it leaves, and how often one address may ask of it. It knows no engine's work, no
  store, no product and no door.
- **`service_web`**, what stands before the routes of any service of ours the apps and the website call: the origins a
  browser may call from, the limit on an address, how a failure is told and logged, and a secret. It knows no store, no
  product and no credential.
- **`service_shell`**, the service around a product: two listeners over one engine.

The first two serve the [agents' gateway](../../services/agents-gateway/ARCHITECTURE.md) as well, which has no engine, no
store and no product.

## What a product writes to be served

`crates/shell/tests/service` serves two made-up products this way: a garden with a route, an internal door, tools and a
worker of its own, and an orchard with no MCP at all.

1. **Who it is:** `Product::new(name, public_port, internal_port)`, and `.with_agents()` where agents call it. Every path
   (`/garden/v1/sync`), variable (`GARDEN_DATABASE_URL`), operation in a line (`garden.internal.health`) and sentence comes
   from the name.
2. **Its engine:** a `Binding` of the sync library and a `Migrator` of its own schema.
3. **Its start:** `Settings::new(product, &variables)`, then `Host::start(&settings, clock, binding, &migrator)`. The
   host lends what the product's own parts are composed from: `store()`, `engine()`, `clock()`, `app_turns()` and
   `agent_turns()` (a caller's share of the engine's threads), `ceiling()` for a kind of long call, `app_admission()` and
   `app_bodies(most)` for its REST routes, `heavy_reads(…)` for the routes whose answers have a line and a room of their
   own, and `addresses()` for those that ask for nobody. A product without agents has no `agent_turns()` and no
   `with_mcp`: either fails its start with `StartError::NoAgents`.
4. **What it adds:**
   - `with_mcp(tools, at_once)?`, where `tools` implements `Tools` and `at_once` is how many of their calls run together,
     which follows from what the product's fullest answer takes. It opens `/mcp` on the internal listener, with a line in
     front of the tools; without the call there is neither. A catalogue that cannot be served fails the start. Agents reach
     it through the gateway alone ([agents-gateway.md](../../docs/foundation/agents-gateway.md)).
   - `with_worker(worker)`, a `Worker`: its name, one `pass`, which answers how long to rest before the next, and the
     `rest` after a pass that panicked. `Running::work` owns the loop, so no worker writes one. A pass is given the stop, so
     that one of several steps begins none after it; it is cut all the same once `Connections::STOP` is over.
   - `listen(public, internal)`, its own two routers. Every route of `public` stands behind the public layer and every
     one of `internal` behind the internal secret, whatever the product does.
5. **Its binary:** `Telemetry::start(config)`, then `Running::run(start, stop)`.

A route's or door's failure is one `Failure`, `RestRoute` and `InternalDoor` answer and log it, and a product keeps an
error enum of its own with a `From` into it.

## `service_mcp`

- **`tools.rs`:** the trait `Tools`, a product's catalogue and the answer to a call of one of its tools; `Caller`, the
  account, the credential, the agent's name and its grants by name, exactly as the platform sent them. A product gets the
  name with every call, to record whose work it was: `caller.agent()`, an `AgentName`, empty where no one named the agent.
  A person typed it, so its `Debug` prints none of it, and no line, span or report may be given its `as_str()`.
  `Catalogue::new` answers a `CatalogueError` for a tool behind a grant its server does not publish, one without an
  `inputSchema` and two of one name. `DeclaredTool::admit` is the gate every call passes before its tool: the grant, then
  only keys the tool's schema declares. A tool declared `with_listed(false)` passes the same gate and answers, and
  `tools/list` names it to nobody: it is for a program that knows it by name, not for an agent to choose. `DeclaredTool::fit` is the one every `ToolAnswer` passes after it: past
  `MOST_BYTES` (16 MiB) an answer is refused by its call's `Effect`. A `Read` is told how long its answer is, and to ask
  for fewer `fields` or a smaller `limit` where the tool's schema takes them; a `Change` is told as made, with the tool
  that shows it. An answer's length is counted without writing it.
- **`endpoint.rs`:** `Endpoint` answers one JSON-RPC message by its method and keeps nothing between two: there is no
  session. An `initialize` answers the catalogue's instructions, and `resources/list` its resources, only to a caller who
  holds one of its grants. Each call leaves one line as it ends, with its own `duration_ms`, or with the outcome `cut` where
  its client left before it did. An answer goes through `AnswerRoom`, the port it is held by: its length is counted, held,
  and only then written.
- **`protocol.rs`:** the messages and their errors. `Message` is the one place that says whether a body is a request, needs
  no answer or is refused, and leaves the `id` and the parameters unparsed: the agents' gateway reads no more. An `id` is a
  string or a number of at most 1 KiB, and a null one is refused, since MCP allows none. `PostedBody::new` is the service's
  way in: it takes one body of at most `MOST_BYTES` (1 MiB), counts the marks outside strings that open, name or part
  values, and parses nothing past `MOST_MARKS`. A batch is refused. A `TransportRefusal` says the HTTP status it is
  answered with. A name that was sent is said back up to its first 64 characters (`Named`).
- **`protocol_version.rs`:** `ProtocolVersion`, the three spoken.
- **`arguments.rs`:** a tool's arguments read by key, each refusal worded from what was sent and told on the call's line as
  `ArgumentRefusal::OUTCOME`, `invalid-arguments`; a product's own refusals of what was sent use the same word, so `refused`
  is left for a sound call the product turned down. A number is read as it was sent, or as whole, `5.0` too, and a
  fraction is refused, never cut; the range it must lie in is its product's to say. `UnknownArguments` is every
  key a call sent that its schema does not declare, refused at once: the paths of the first `NAMED` (10), within
  `NAMED_BYTES` (1 KiB) unless the first alone is longer, how many more there are, and once for all the objects that take
  the same keys, what they take. The rows of a list are read in the order sent, the keys of one object by name.

## `service_process`

- **The environment** (`environment.rs`): `Variables`, the environment as the process was given it, and what is read of it
  in every one: a `ListenAddress` (a host, by its IP or a name the listener resolves as it binds, and a port), a
  `WebOrigin`, a count, a service's URL. A refused variable, one that is not UTF-8 among them, is a `VariableError`: named
  with what it must hold, never with its value.
- **Telemetry** (`telemetry.rs`): a JSON line on stdout for each event of our own crates from INFO up, errors to Sentry
  where a DSN is set, and a panic one `ERROR` line by its worker's name and its location, never its message. Whose a line is
  its file says: cargo keeps every crate it fetches under `Telemetry::FETCHED`, and no line of one is kept, nor one that
  names no file. So a product lists no crate and none of its lines can be lost for want of a name. One filter over
  the whole subscriber decides whose lines are kept, and no layer has a filter of its own: a layer's filter remembers a
  question asked with no line after it, as sqlx asks after a slow statement, and drops the next `ERROR` for it. A report
  is tagged by its line's `operation` and `outcome`, which Sentry's alerts match, and is titled by them where the line has
  no message. The feature
  `testing` opens `CapturedLines` to a product's own tests.
- **The limit on an address** (`rate_limit.rs`): `RateLimit`, 25 requests a second in bursts of 50 for each of the
  library's `ClientAddress`es, and `RateLimited`, the `429` past it.

## `service_web`

- **The service's name** (`service_name.rs`): `ServiceName` builds its variables, its operations and its sentences.
- **Origins** (`cors.rs`): `AllowedOrigins`, the app's origin and those `WINDMILL_ALLOWED_ORIGINS` adds. `Cors` answers a
  preflight and says which origin may read an answer with its cookies.
- **The public layer** (`public_layer.rs`): `PublicLayer` wraps a whole public router. It answers a preflight, then holds
  the client's address to `RateLimit` (25 a second in bursts of 50), a `429` dressed like any answer. No preflight is
  counted. The address is the library's `AddressSource` from `CF-Connecting-IP`; a request with none is not counted and its
  line says `addressed=false`.
- **Failures** (`failure.rs`): `Failure` is why a request was not served: refused, failed, busy, a fault, or a fault
  reported already. It gives the status, the code, the sentence and the level its line is logged at, once for REST and the
  internal doors. What an app's body said is told to its sender alone: a line has a `BodyFault`, the kind of the fault and
  where the body stopped.
- **REST** (`rest.rs`): `RestRoute` answers and logs a route's answer once, a refusal as `{error, code}`.
- **A secret** (`secret.rs`): `Secret` `admits` a presented one in constant time and prints nowhere.

## `service_shell`

- **Settings** (`settings.rs`): the variables read once into typed pieces: the two listeners' addresses, the internal doors'
  `Secret`, the `DatabaseConfig` with its two pools, the
  `AllowedOrigins`, the `PlatformConfig` and the `TelemetryConfig`. A `ConfigError` is a `VariableError`, or a variable that holds no database's URL or too little room.
  `HeldRooms` is the one place that splits what exchanges may hold: a quarter for the agents of a product that has them
  (`AgentsRoom`), half of that for one account's, and the rest for the doors; a part for the doors under the longest answer
  is refused.
- **The host** (`host.rs`): `Host::start` composes the `CredentialCache` over `PlatformCredentials`, opens the engine's
  threads, the engine's store on them and the doors' store, migrates the `sync` schema and then the product's, creates the
  store where it holds none, takes its `ServiceClaim`, reads its epoch and clock floor, composes the engine, and mounts the
  library's doors under the product's path, failing at the first step that fails. Agents have a room of their own beside the
  apps' (`Allowance::beside`), so nothing an agent holds is taken from a phone, and the same turns. `listen` binds both
  listeners.
- **Start and stop** (`running.rs`): `Running::run` listens for `SIGTERM` and `SIGINT`, which stop the start as well as the
  serving, and logs once the failure it ends by. `serve` serves until it is told to stop, its claim is lost (`confirm()`
  every `CLAIM_CONFIRM`, 5 s) or a `Listener` ends or panics; then it stops both listeners and the workers and gives the
  claim up. What is under way at the stop, a public answer, an internal door or a worker's pass, has `Connections::STOP`
  to end and is then cut, with a line. A worker that panics is told by its name and its place in the code as it happens,
  and starts its next pass after its rest.
- **Credentials** (`credentials/`): `credential.rs` holds what a token resolves to, an `AppSession`, which is a library
  `Session` and whether it is the owner of Windmill's, or an
  `McpCredential` with its agent's name and its grants by name, the `Audience` that asks (`App` or `Mcp`) and the
  `CredentialSource` port. `PlatformClient` (`platform_client.rs`) is the one way to the platform's internal doors: it
  holds the platform's secret and the `DEADLINE` of a request, follows no redirect and takes no proxy from the
  environment. `PlatformCredentials` (`platform.rs`) speaks the resolve door's wire (roadmap-service.md
  §8.5) through it: an unreachable, late, broken-off or `502`-`504` platform is transient, any other answer it
  cannot read a fault, each worded from what the door said. `CredentialCache` (`cache.rs`) stands in front of it: each
  answer kept `KEEP` (30 s) by the audience and the token's SHA-256, never past its expiry; a fault is never kept;
  credentials and unknown tokens are bounded apart, the oldest going first, so a flood of unknown tokens pushes out no
  credential; `revoke` drops every answer naming a `CredentialId` and keeps none asked across it. `Revocation`
  (`revocation.rs`) drops the cache's answers, then sweeps the `LiveHub`, the order sync-server.md §8.4 requires.
  `PlatformSessionReplicas` (`session_replicas.rs`) reports the replica a session pushed as; a failure is a fault the
  push reports.
- **The engine's calls** (`engine/`): `AccountTurns` runs one call on the engine's threads within its account's share of
  them, and the work keeps its turn to its end though its caller hangs up. `ToolLine` (`tool_line.rs`) is `Tools` over a
  product's own, a `Line` in front of every call, reads and edits alike: one with no place in time answers
  `CallRefusal::Busy`. A call under way has its `ToolPlace` as its task's own (`tokio::task_local`), where `AccountTurns`
  finds it and keeps it with the work's turn. So no product wires a place, but one whose tool starts a task of its own before
  it asks for a turn would lose it. `ToolCalls` is what a product's tools ask of the
  engine, which implements it: a built call admitted. `EngineAccounts` is the port `Accounts` of the
  internal doors: an erasure runs one at a time per account (`ErasureTurns`, 64 stripes picked by a per-process
  `RandomState`) and under a `CallCeiling` of the erasures' own, past which it is `503`.
- **A line** (`line.rs`): `Line` stands in front of work that takes much of the memory: `at_once` run together, and the next
  wait in the order they asked, up to `PATIENCE` (10 s), then get a `NoPlace`, begun in nothing. One who stops waiting gives
  the turn up. A `Place` is held as long as it lives, so whoever does the work keeps it.
- **The public routes** (`public/`): the `PublicLayer` of `service_web` wraps them all, the sync doors among them.
  - `body.rs`: `BodyReader` reads a body once its route knows the caller, into the caller's `Share`, as it arrives: the room
    is taken before the memory is, never past the route's bound, and given back with the `HeldBody`. A refused request's body
    it discards on an exchange of the address, for `DISCARD` (5 s) at most, so a client still sending reads the refusal; an
    address with every exchange taken is answered at once. `drain` is the same with no exchange, for the internal listener.
  - `answer.rs`: `HeldAnswer` is an answer's text and the `Share` it is counted in, given back together with its last byte or
    with its connection.
  - `heavy_reads.rs`: `HeavyReads` are a product's reads that each take much of the memory and a connection. One takes a
    share of a room of their own, by the account or by the address that asks, at once or never; then a place in their `Line`;
    then it runs on a thread of its own to its end, though its reader hangs up. Its `ReadTurn` makes the answer, which holds
    the share until it is read. So neither the reads nor what is left unread takes anything from the sync doors.
  - `app_admission.rs` admits the web's cookie or the iPhone's bearer as an account, and says whether it is the owner's: a lone credential naming no one reads as anonymous,
    two that disagree are refused, and malformed ones refused as malformed.
- **The internal listener** (`internal/`): `GET /health`, open, `{"status":"ready"}` while the database answers, else
  `503`, and `/mcp`, judged by its caller's own bearer (below). It is served by the library's `Connections` as the
  public one is, with two bounds of its own. It has twice as many connections, 1 024, so that none is closed for want of
  a place: the gateway has 819 calls at most. And it reads 16 KiB of a head (`Listener::INTERNAL_HEAD`), since
  those who ask send short ones, so each weighs less than a public one. A request has a minute for its answer whoever
  sends it, and a stop its 5 s. Every other door, the product's own among them, and every path no door
  has, stands behind `InternalSecret`, which answers `401` before a door reads the request: an account put or erased, and
  a credential revoked, one file per route under `routes/`.
  `InternalDoor` names a door and logs its answer once; every failure answers `{code, error}`, whose sentence never says
  what failed. A door takes its body as `Result<Bytes, BytesRejection>`, so one
  past `InternalDoor::BODY_BYTES` (2 MiB) is answered and logged as the rest are.
  - `mcp/`: `McpRoute` answers `POST /mcp`, which the agents' gateway sends on. `McpAdmission` reads the `Authorization`
    header alone, and admits a bearer that carries grants, never a session's. The body is read then, and its share becomes the
    answer's (`AnswerShare`, a `HeldAnswer` once it is written). A body too long or with too many marks is `413`, and a
    refusal for want of room or at the stop `503` with `Retry-After`. What belongs to the client's own connection, the origin,
    the protocol's version, the limit on an address and where a token comes from, is the gateway's.
- **Failures** (`errors.rs`): each error of the shell becomes a `Failure` once. One fault is one ERROR line: where the engine
  told it with its cause, the route's own line is a WARN. An internal door answers a `BodyFault` and no more of a body.

## Dependency rule

| Crate | May depend on |
|---|---|
| `service_mcp` | `sync_core`; outside both packages `serde`, `serde_json` and `tracing` alone |
| `service_process` | `sync_core`, `sync_server`; outside both packages `axum`, `reqwest`, `sentry`, `tokio`, `tracing`, `tracing-subscriber` and `url` alone |
| `service_web` | `service_process`, `sync_http`; outside both packages `axum`, `serde`, `serde_json`, `sha2`, `subtle` and `tracing` alone |
| `service_shell` | `service_mcp`, `service_process`, `service_web`, `sync_core`, `sync_server`, `sync_postgres`, `sync_http` |

The lists of `service_process` and `service_web` are what keep them small: what needs PostgreSQL, the engine's threads or the platform belongs
to `service_shell`, and what only one process has belongs to that process.

`packages/sync` never depends on this package. `check-dependencies.sh` enforces the table, and fails at a line of `crates`
that names a product or breaks the library's one-line comment rule. Dev-dependencies build tests only and are not counted.

## Checks

`cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `./check-dependencies.sh` and
`cargo test --locked`, which `.github/workflows/service.yml` runs. The served products need a PostgreSQL named by
`SERVICE_TEST_DATABASE_URL`, each on a database of its own beside it, and are ignored without it.
