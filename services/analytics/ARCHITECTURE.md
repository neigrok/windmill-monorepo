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

`analytics-domain`, `analytics-sources` and `analytics-storage` are empty, and the binary does not use
`analytics-telegram` yet. The binary `analytics` reads its configuration from the environment and
requires nothing: `SENTRY_RELEASE`, the commit the image was built from, is optional. It writes JSON lines to
stdout, from its own crates only, at INFO: `service.start` with `product` and `release` once its SIGTERM and
SIGINT handlers are in place, then `service.stop` with the `signal` it received, and exits 0. It opens no
listener and no network connection. `crates/service/tests/lifecycle.rs` drives the binary through both
signals.

### The Telegram sink

`analytics-telegram` is the service's only sink (spec §8). `Telegram::new` takes the Bot API's base URL
(`Telegram::API` in production, a fake in tests), the bot token, the chat and the owner. The token lives only
inside the request URLs, and no URL, token, chat or owner id can be printed. `Message` is built from escaped
text and a closed set of tags (bold, italic, code, a line break), plus an optional Acknowledge button carrying
an alert's id, so no caller can put raw HTML on the wire. `send` and `edit` leave the chat at most once a
second and wait out a `429`'s `retry_after`; an unchanged edit is success. `poll` deletes any webhook on its
first call, then long-polls `getUpdates` for callbacks only, from the offset the caller stores. It answers
each callback from the owner in the owner's chat and surfaces it as an `Acknowledgement`, and counts every
other update by a closed reason. Every failure is one cause: `timeout`, `connect`, `status_<code>` or
`decode`. The client logs `sink.send`, `sink.edit` and `telegram.update` with their outcome or cause and
duration, never content. `crates/telegram/tests/bot_api.rs` plays the Bot API with an in-process fake on
loopback.

## Image and CI

`Dockerfile` builds the binary with the Rust release `rust-toolchain.toml` pins and runs it on slim Debian as
the user `analytics` (uid 10003), exposing no port. `.github/workflows/analytics.yml` runs the dependency
rule, formatting, Clippy with warnings denied and the tests, then builds the image and runs it read-only,
without capabilities, through a SIGTERM. Backend CI calls that workflow and, on main, publishes
`analytics-<sha>` and `analytics-latest` once every check passes; no deploy runs the image.
