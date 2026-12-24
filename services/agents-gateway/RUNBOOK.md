# Operating the agents' gateway

The [architecture](ARCHITECTURE.md) says how it is built, and the [design](../../docs/foundation/agents-gateway.md) why.

Never paste a bearer, a personal key or a client's address into tickets, chat or logs. The gateway's lines name none.

## Build and local checks

From `services/agents-gateway`:

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

The tests need no database: they start the gateway in front of two made-up products, a garden and an orchard.

The image builds from the repository root, with the two shared packages as named contexts:

```sh
docker build --build-context sync=packages/sync --build-context service=packages/service -t windmill-agents-gateway services/agents-gateway
```

## Configuration

| Variable | Default | Holds |
|---|---|---|
| `AGENTS_GATEWAY_SERVICES` | required | the products and where each one's internal listener is, `roadmap=http://roadmap-internal:8087,gym=http://gym-internal:8089`. The order is the order of the lists. A name is the one its tools open with |
| `AGENTS_GATEWAY_ADDRESS` | `0.0.0.0:8092` | the one listener, which only Caddy reaches |
| `WINDMILL_API_URL` | required | the server's public origin, which issues MCP's OAuth tokens. The resource they are bound to is `<this>/mcp` |
| `WINDMILL_MCP_ALLOWED_ORIGINS` | none | the browser origins that may read the answers, comma-separated, or `*` for any |
| `SENTRY_DSN`, `SENTRY_RELEASE`, `SENTRY_ENVIRONMENT` | none | where errors are reported; the image sets the release |

It has no secret. A variable it cannot start by stops it before it listens, with one line to stderr,
`windmill-agents-gateway: <variable> <what it must hold>`, and exit `1`.

## Start, stop and health

It starts without its services and needs none of them to be healthy: `GET /health` answers `{"status":"ready"}` while the
process serves. On SIGTERM it takes no new connection, gives what is under way 5 s, and exits `0`. It keeps nothing, so a
restart loses nothing; a call cut by one may have run, which its service's line tells.

## When agents say that something is missing

| What they see | What it is | Where to look |
|---|---|---|
| a product's tools are missing after connecting | its service did not answer in 10 s, or the connection was not given that product | `gateway.mcp.relay` with that `product`; no such line means the grant |
| `… could not be reached, so this call did not begin` | the service is down for longer than a restart | the service's own `/health` and log |
| `…'s answer was lost, so this call may have run` | the connection broke after the call was sent, or 50 s passed since it came | the service's line for the call: `cut`, or its outcome |
| a call that ends with no answer at all | the service broke off in the middle of it | `gateway.mcp.relay` with `answer-lost`, and the service's line |
| `503`, `the server has no room for this request just now` | one address, or all of them, hold the room there is for exchanges | who leaves answers unread: the edge's log by address; the gateway names none |
| `503`, `none of Windmill's products answers` | every service is down | both services, then the `internal-doors` network |
| `401` for everybody | the server's credential door, which the services ask | the services' `mcp.admission` lines |
| `403`, `origin not allowed` | a client in a browser whose origin is not listed | `WINDMILL_MCP_ALLOWED_ORIGINS` |

A tool that is listed by its service and not by the gateway is a `gateway.mcp.stray` line: its name does not open with its
product's.

To add a product, add its entry to `AGENTS_GATEWAY_SERVICES` and restart the gateway. The account server has to know it
too, since it grants the scopes.
