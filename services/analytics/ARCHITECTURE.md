# Analytics service

The [specification](../../docs/foundation/analytics-service.md) defines what the service reads, keeps,
evaluates and sends the owner. The repository's layout and its own dependency rule are in
[STRUCTURE.md](../../STRUCTURE.md); this file holds the service's.

## Crates

| Crate | Owns (spec §10.1) | Depends on within this workspace |
|---|---|---|
| `analytics-domain` | metrics, units, rule kinds, the alert lifecycle, report assembly, the rules file's types | nothing |
| `analytics-sources` | one module per source, each turning what it reads into samples | `analytics-domain` |
| `analytics-telegram` | the Bot API client, long polling and rendering a message | `analytics-domain` |
| `analytics-storage` | the service's own database and its migrations | `analytics-domain` |
| `analytics-service` | the composition root, built as the binary `analytics` | all four |

`check-dependencies.sh` reads `cargo metadata`, `Cargo.toml` and `Cargo.lock`. It fails on any other edge
between the crates, normal or build; on any dependency of `analytics-domain` outside its tests, so the domain
pulls in no async runtime, serializer, database or network crate; and, so no crate is shared with
`services/ai` or `services/subscriptions`, on a path dependency outside this workspace, a local crate in the
lock that is not a member, a git dependency, and a `[patch]` or `[replace]` table. Every crate inherits `[workspace.lints]`, which forbids `unsafe`
code.

## What exists

The four library crates are empty. The binary `analytics` reads its configuration from the environment and
requires nothing: `SENTRY_RELEASE`, the commit the image was built from, is optional. It writes JSON lines to
stdout, from its own crates only, at INFO: `service.start` with `product` and `release` once its SIGTERM and
SIGINT handlers are in place, then `service.stop` with the `signal` it received, and exits 0. It opens no
listener and no network connection. `crates/service/tests/lifecycle.rs` drives the binary through both
signals.

## Image and CI

`Dockerfile` builds the binary with the Rust release `rust-toolchain.toml` pins and runs it on slim Debian as
the user `analytics` (uid 10003), exposing no port. `.github/workflows/analytics.yml` runs the dependency
rule, formatting, Clippy with warnings denied and the tests, then builds the image and runs it read-only,
without capabilities, through a SIGTERM. Backend CI calls that workflow and, on main, publishes
`analytics-<sha>` and `analytics-latest` once every check passes; no deploy runs the image.
