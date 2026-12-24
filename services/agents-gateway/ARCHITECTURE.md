# Agents gateway — architecture

One address, `/mcp`, in front of every product's tools. The design, its decisions and what was weighed against them are in
[agents-gateway.md](../../docs/foundation/agents-gateway.md); this says how the service is built.

It has no database, no secret and no session, and keeps nothing between two requests. No source names a product: which
ones there are is `AGENTS_GATEWAY_SERVICES`, and how each is called, `Gym` for `gym`, follows from its name there.

## A request's way

1. **`edge.rs`** stands in front of both public routes. It answers a preflight, refuses a page of an origin that is not
   listed (`cors.rs`) and an address past 25 requests a second. The services behind count neither.
2. **`routes/mcp.rs`** wants an `Authorization` line, a version the protocol has and a body of at most 1 MiB, in that
   order, and puts on every `401`, its own or a service's, where to sign in.
3. **`message.rs`** reads the message as far as it is routed: the method, and a tool's name or a document's address. The
   `id` and the arguments stay the text they were sent as, so a body takes the memory of its length.
4. **`gateway.rs`** answers it in one of three ways:
   - **joined:** `initialize`, `tools/list` and `resources/list` ask every service at once. `joined.rs` puts together what
     they said, and says to the model which product is missing. A name that does not open with its product's is left out;
   - **sent on:** `tools/call` and `resources/read` go as they came to the product their name opens with, and the answer
     comes back as it is, its body passed on as it arrives;
   - **here:** the rest, in the words of `service_mcp`.
5. **`relay.rs`** is the only place that speaks to a service. Every request has a connection of its own and carries the
   caller's `Authorization` lines, so the gateway lends no right.

`products.rs`, `message.rs` and `joined.rs` do no I/O. `service.rs` composes the rest, and `config.rs` reads what it is told.

## What a service that is down comes to

A service is tried for `Relay::REACH`, 10 s, every 250 ms, so that a deploy's restart is a wait.

| | A list | A call, or a document |
|---|---|---|
| not reached | asked again, then left out | tried again, then refused: it did not begin |
| reached, and then no answer | asked again: a list changes nothing | refused at once: it may have run, and is never sent twice |
| `503` | asked again | passed on with its `Retry-After` |
| `401` | is the whole answer, at once | passed on |

With no service left a list is answered `503` with `Retry-After`. An answer is waited for 45 s after its request is sent,
which with the 10 s stays under the minute the library gives a connection for one exchange (`Connections`).

## Bounds

| | |
|---|---|
| the bodies under way | 32 MiB, one address's at most 8: many people share a client's address |
| exchanges of one address | 256, a quarter of the connections |
| connections | 1 024, the library's |

Measured on 2026-12-24: the image holds 3 MiB at rest. A debug build on a Mac holds 12 at rest, 28 with one address's bodies at their
bound, and 27 while twelve agents left answers of 16 MiB unread, since an answer is passed on as it is taken. The container
has 64.

The library's `Connections` comes with an engine to stop. The gateway has no work for one, so its engine is one thread
that sleeps.

## Lines and reports

- `gateway.mcp`: a message answered here, or a request refused, with the method, the outcome and the duration.
- `gateway.mcp.relay`, an ERROR and so a Sentry report: a service that gave no answer, with the method, the product, the
  outcome and the duration: `not-reached` and `answer-lost` for a call, `no-answer` and `unreadable` for a list.
- `gateway.mcp.stray`, an ERROR: a service lists a name that does not open with its product's.
- `gateway.edge`: a request refused for its origin or its address's rate, or one whose address the edge did not name.

A call that was answered leaves no line here: its service writes it. No line has a name that was sent, an argument, an
answer, a bearer or a client's address.

## The rule

`check-dependencies.sh` holds what the gateway may depend on: the protocol (`service_mcp`), what any process has around
it (`service_process`) and the library's listener, never `service_shell`, a store or a product's crate. It also fails for a
source that names a product and for a comment longer than a line.
