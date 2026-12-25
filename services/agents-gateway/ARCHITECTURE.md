# Agents gateway — architecture

One address, `/mcp`, in front of every product's tools. The design, its decisions and what was weighed against them are in
[agents-gateway.md](../../docs/foundation/agents-gateway.md); this says how the service is built.

It has no database, no secret and no session, and keeps nothing between two requests. No source names a product: which
ones there are is `AGENTS_GATEWAY_SERVICES`, and how each is called, `Gym` for `gym`, follows from its name there.

## A request's way

1. **`edge.rs`** stands in front of both public routes. It answers a preflight, refuses a page of an origin that is not
   listed (`cors.rs`) and an address past 25 requests a second. The services behind count neither.
2. **`routes/mcp.rs`** wants one `Authorization` line, a version the protocol has and a body of at most 1 MiB, in that
   order, and puts on every `401`, its own or a service's, where to sign in. Before it reads the body it asks for all the
   exchange will take ("Bounds").
3. **`service_mcp`**'s `Message` tells a request from a notification and from what is neither, as each service does, and
   `message.rs` reads a request as far as it is routed: a tool's name or a document's address. The `id` and the arguments
   stay the text they were sent as, so a body takes the memory of its length.
4. **`gateway.rs`** answers it in one of three ways:
   - **joined:** `initialize`, `tools/list` and `resources/list` ask every service at once. `joined.rs` puts together what
     they said, each tool as the text its service wrote, and says to the model which product is missing. A name that does
     not open with its product's is left out;
   - **sent on:** `tools/call` and `resources/read` go as they came to the product their name opens with, and the answer
     comes back as it is, its body passed on as it arrives;
   - **here:** the rest, in the words of `service_mcp`.
5. **`relay.rs`** is the only place that speaks to a service. Every request has a connection of its own and carries the
   caller's `Authorization` line, so the gateway lends no right. No redirect is followed and no proxy is known: a bearer
   goes to the address it is meant for.

`products.rs`, `message.rs` and `joined.rs` do no I/O. `service.rs` composes the rest, and `config.rs` reads what it is told.

## What a service that is down comes to

A service is tried again after 250 ms, then after twice that, up to 2 s apart, so that a deploy's restart is a wait. How
long depends on what is asked (`waits.rs`): `initialize` and `resources/list` 2 s, `tools/list`, a call and a document 10.
So a client that finds a product down is connected in under 15 s.

| | A list | A call, or a document |
|---|---|---|
| not reached | asked again, then left out | tried again, then refused: it did not begin |
| reached, and then no answer | asked again: a list changes nothing | refused at once: it may have run, and is never sent twice |
| `503` | asked again | passed on with its `Retry-After` |
| `401` | is the whole answer, at once | passed on |

With no service left a list is answered `503` with `Retry-After`.

Every wait ends with a word, and within the minute the library gives a connection for one exchange (`Connections`). A
body has 10 s to arrive, or the answer is `408`. A service's answer has until 50 s after the request's head came, however
long the body took and however often the service was tried, or it counts as lost. An answer that breaks off after its head
was passed on can be told to nobody any more: its client sees the connection end, and the report is `answer-lost`.

## Bounds

| | |
|---|---|
| the exchanges under way | 128 MiB, one address's at most 32: many people share a client's address |
| what an exchange counts | its body's length and 160 KiB |
| exchanges of one address | 256, a quarter of the connections |
| connections | 1 024, twice the library's: an exchange and a head are small here |
| a request's head | 16 KiB read without its end, or 100 lines, then `431` |
| what the kernel holds of a connection | 32 KiB each way, in compose |
| descriptors | 4 096, in compose: one for a connection, and two more while a list is asked for |

**An exchange asks for its room once,** before its body is read, and gives it back with the last byte of its answer.
Past the bounds it is answered `503` with `Retry-After`, and no service has heard of it. Nothing is asked for later, so
no call that ran is refused for want of room.

**The 160 KiB do whatever an answer's length,** by the way the relay is built. It reads a service through a buffer of 16
KiB, and reads no further while the agent does not. So a few such pieces of an answer wait here, beside what the kernel
holds of the connection to its service, and the rest waits there, counted in its account's share. One address has some 200
small calls under way at once, or 28 with bodies of 1 MB. Five addresses at their share fill the room for everyone, and the
edge keeps a slow body from getting this far: it sends a request on once it has all of it.

**The kernel's buffers count in the container's memory too.** Left to itself Linux lets a connection's grow to megabytes,
and an answer that nobody reads fills two of them, the one it comes in by and the one it leaves by. So compose gives every
connection of the container 32 KiB each way (`sysctls`). That is right only while the edge, the gateway and the services are
on one host, since a connection carries no more than its buffer at each round trip: there an agent has an answer of 16 MB
whole in 0.04 to 0.16 s, as the container's test measured it on a Mac. With a round trip of 5 ms it would take 4.9 s, and
0.45 s with the buffers Linux gives.

**The services' lists are read whole,** and it is they that take the 160 KiB:

| | |
|---|---|
| roadmap's list, 40 142 bytes on 2026-12-25 | 64 KiB |
| gym's list, 52 074 bytes | 64 KiB |
| a buffer to read each through | 32 KiB |

A test beside each list holds it to its 64 KiB, in the service's `crates/mcp/src/catalogue.rs`. A list that outgrows them
raises `EXCHANGE_HELD`, as a third product does; nothing is cut from the list for it. While a thread joins the lists it
holds them twice, which the room above the sum takes. A list past 256 KiB is not read to its end: its product is left out,
and the report is `unreadable` at once.

Reaching the container's `mem_limit` kills the process. The most it can take is a sum, in MiB:

| | |
|---|---|
| at rest | 12 |
| the exchanges | 128 |
| 1 024 connections, 80 KiB each: a head as read, 32, and as parsed, 16, and what the kernel holds of an answer, 32 | 80 |
| **the most** | **220** |
| `mem_limit` | 256 |

`backend/test/deploy/deploy_production_test.py` holds the sum to the sources and to compose, and
`backend/test/deploy/product_compose_test.py` meets it in the container, each call with as long a head as is read, in 99
lines, while another agent is answered. The most it held in some runs of each on 2026-12-25, in MiB:

| Under way | |
|---|---|
| 800 answers of 16 MB that nobody reads, beside 160 heads that never end | 159, some 63 of them the kernel's |
| the same with no bound on the relay's own buffer, which the test does not let pass | 192 |
| the same with the kernel's buffers as Linux has them | killed |
| then as many calls of a tool with a name of 1 MB as there is room for | 198: the allocator keeps what the first round's heads took |

The library's `Connections` comes with an engine to stop. The gateway has no work for one, so its engine is one thread
that sleeps.

## Lines and reports

- `gateway.mcp`: a message answered here, or a request refused, with the method, the outcome and the duration.
- `gateway.mcp.relay`, an ERROR and so a Sentry report: a service that gave no answer or not all of it, with the method,
  the product, the outcome and the duration: `not-reached` and `answer-lost` for a call, `no-answer` and `unreadable` for
  a list.
- `gateway.mcp.stray`, an ERROR: a service lists a name that does not open with its product's.
- `gateway.edge`: a request refused for its origin or its address's rate, or one whose address the edge did not name.

A call that was answered leaves no line here: its service writes it. No line has a name that was sent, an argument, an
answer, a bearer or a client's address.

## The rule

`check-dependencies.sh` holds what the gateway may depend on: the protocol (`service_mcp`), what any process has around
it (`service_process`) and the library's listener, never `service_shell`, a store or a product's crate. It also fails for a
source that names a product and for a comment longer than a line.
