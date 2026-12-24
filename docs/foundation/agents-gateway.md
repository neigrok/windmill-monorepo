# One address for agents

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections and decisions (`D-n`) are numbered so
reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Designed and accepted on 2026-12-24, being built on the branch `agents/one-address` (§9). The owner asked
that day for one address in place of `/roadmap/mcp` and `/gym/mcp`. This is the gateway that
[roadmap-service.md](roadmap-service.md) R-7 waits for. The owner ruled on two things the same evening: the scopes that
stand are migrated (D-9), and the agents on the tree keep an address of their own (§7).

**Scope:** An agent connects to `https://windmill.works/mcp`, signs in once and sees the tools of every product the
person gave it. This document settles what answers there, what the services stop doing, and what the account server
and the web change. What a tool does stays with its product.

## §1 The shape

```
agent ── Caddy ── agents-gateway ──┬── roadmap   (internal listener)
                  /mcp             └── gym       (internal listener)
                                          └── account server: whose bearer is this?
```

- **D-1 One public address, `/mcp`.** `/roadmap/mcp` and `/gym/mcp` close. §8 says what speaks against it.
- **D-2 A small service of its own, `services/agents-gateway`.** It has no database, no secret and no session, and
  keeps nothing between two requests. What it knows is its list of services and MCP's own words. The other places,
  weighed:

  | Place | Why not |
  |---|---|
  | Caddy | It cannot join two lists. Newer clients name the tool in a header (`Mcp-Name`, MCP 2026-07-28), so it could send a call on, but never a `tools/list` |
  | Roadmap's service, or gym's | One product would stand in front of the other, and its restart would take both |
  | The account server | The closest one: it runs already, and it issues the tokens. But the protocol that `service_mcp` holds would be written again in C++, which has just let it go, and answers of 16 MiB would pass through the process that signs people in |
  | The client's settings, with two servers | That is today: two sign-ins |

- **D-3 The services go on speaking MCP, behind the gateway.** The wire between them is MCP itself, one message a
  request, so there is no second contract, and a new revision of the protocol is met in one place. Their endpoint
  moves from the public listener to the internal one, as `/mcp`.
  - **It is a new kind of door.** Today the internal listener answers the account server, under
    `<PRODUCT>_INTERNAL_SECRET`, and only `/health` is open. `/mcp` takes no secret, because every request there is
    judged by its caller's own bearer. A secret would say only that the gateway sent it, and the gateway has no right
    to lend (D-7).
  - **Who can reach it:** the containers on `internal-doors`, a Docker network with no route off the host: the account
    server, the subscription service, the products' services and now the gateway. The listener binds its name on that
    network alone and publishes no port, and Caddy is not on it. Any of them that asked would get what its bearer
    opens, no more, though past the gateway's limit on an address.
  - **What holds it:** two deploy tests. `product_compose_test.py`: `/mcp` answers `401` on `internal-doors` and
    nothing answers from `default`. `caddyfile_routes_test.py`: no public path, on either host, reaches an internal
    listener's `/mcp`.
- **D-4 A new product is one entry of `AGENTS_GATEWAY_SERVICES`:** `roadmap=http://roadmap-internal:8087,gym=…`. The
  order is the order of the lists. The account server names the product once too, since it grants the scopes (D-8).

## §2 What becomes of a message

| The client sends | The gateway |
|---|---|
| `initialize`, `tools/list`, `resources/list` | asks every service at once and joins the answers |
| `tools/call` | sends the body as it came to the service whose name opens the tool's: `gym_log_set` is gym's |
| `resources/read` | the same by the address: `windmill://roadmap/quickstart`, today `windmill://quickstart` |
| `ping`, `resources/templates/list`, notifications | answers itself |
| a tool of no service, an unknown method, no JSON | refuses in `service_mcp`'s words |

- **D-5 A call is relayed, never read.** The gateway parses the method and the name and nothing else, and passes the
  service's status, body and `Retry-After` through as they arrive. So of a long answer only what waits to be read is
  here, some tens of KiB whatever its length, and the whole stays counted in its account's share at the service until
  the agent has read it. What a call will take here is asked for before it is sent, so that none that ran is refused
  for want of room.
- **D-6 A prefix is a promise.** A listed tool whose name does not open with its service's is left out and reported.

## §3 Who asks

- **D-7 The client's own bearer goes through, and each service resolves it as today.** The gateway only looks whether
  there is one. It has no right of its own, so nothing said by the gateway is believed, and a bearer opens there what
  it opens at the service. MCP forbids passing on a token meant for another resource. Here all of them are one
  resource, `<WINDMILL_API_URL>/mcp`, and each service still has the audience checked.
- **D-8 The account server binds tokens to that one resource.** `mcpPaths` becomes one path and a set of products.
  `CredentialResolution` answers each service the grants on its own product, as now, so gym never learns what the
  bearer opens at roadmap. Each service checks its grants at its own tools. A request may name the resource by its URI,
  by its bare origin or not at all, and its token is bound to the URI as the server writes it. Any other `resource` is
  refused with `invalid_target` (RFC 8707 §2): at `/oauth/authorize` before the person is asked, and at the consent's
  answer and the token endpoint.
- **D-9 A stored scope names what it opens.** An empty scope meant everything, products to come included, so at one
  address the next product would open to every old connection unasked. The owner settled on 2026-12-24 that the scopes
  that stand are written out too, so an empty one opens nothing from the first deploy on.
  - **From now on** the account server stores the scopes of that day and nothing else: of what a connection asks for, the
    words that are among them, each once, and all of them where it names none, as for a personal key. So neither an
    unknown word nor silence opens a product that joins later. A request of which nothing is left, as `openid`, is
    refused with `invalid_scope`, never given everything: at `/oauth/authorize` before the person is asked, and at the
    consent's answer.
  - **A token opens what both it and its grant name.** A tool signed in again for gym alone has gym alone in every token
    it holds, as Settings says, and one signed in again for more widens none. A renewal carries the narrowed scope on.
  - **The rows that stand** with an empty scope or one of blanks alone, of keys, grants, codes and tokens, are given
    roadmap and gym by name, all three levels, which is what they opened. `db/schema.sql` does it once
    (`scopes_written_out`), says how many rows of each kind it wrote, and touches no other. A test adds a third product and finds it closed to what was written.
  - **The order holds by the deploy and by the tables.** Compose stops the old server, applies the schema and only then
    starts the new one. The same step has the four tables refuse an empty scope, so an old server that still ran could
    not store one either.
  - The phones gain by it: they tell a connection's reach by its scope alone.
- **D-10 The person chooses the products.** Choosing one address was how a person gave an agent gym alone, and that
  must not be lost with it. The consent page has two switches, Roadmap and Gym, both on, each with one line on what it
  opens. There are no levels to choose. Allow sends the scopes of those left on, and needs one. A connection for gym
  alone lists gym's 24 tools. The page opens only for a request that names a scope there is, or none (D-9).
- **D-11 The gateway serves the discovery document,** `/.well-known/oauth-protected-resource/mcp`, and puts its
  address on every `401`, its own or a service's. The document names no scopes. Clients then ask for none and the page
  offers all; one that wants less finds the words in the account server's metadata.

**What one token gives up.** Today a token for gym is worthless at roadmap. With one resource, roadmap's process holds
bearers that gym would take too. The browser's session, which every product's service gets, is so already.

## §4 Connections from before the switch

- **D-12 They work again, without signing in, and that is right.** They are bound to `https://windmill.works/mcp`, the
  very resource of D-8. Their access tokens lived an hour and are gone, but a refresh token lives 30 days, anew with
  each renewal, no step of the switch ended any, and `/oauth/token` renews it for the resource it has. They open what
  both the token and its grant name (D-9): roadmap and gym, never journal, which had no MCP. Whether a client still keeps
  its token after the `404`s of these days is the client's affair.
- Connections made since the switch, at the two addresses, open nothing any more: their resource names no server, and
  `GET /v1/oauth/grants` lists them with no products. Their renewal is refused with `invalid_grant`, so a client knows to
  sign in again, and the old rows are revoked in Settings. Personal keys are bound to no address and go on.

## §5 The protocol

- **D-13 No sessions, at the gateway or behind it.** MCP lets a server assign none, and its newest revision has none.
  Ours hold one thing, the version agreed, which each request's `MCP-Protocol-Version` says again. Every request is
  judged by its bearer in any case. So `sessions.rs` goes, `DELETE` answers `405` as `GET` does, an `Mcp-Session-Id`
  of old is ignored, and a restart of the gateway or a service ends no connection. What is asked meanwhile waits: the
  gateway tries to reach a service for 10 s (D-17), and Caddy the gateway as long, by the `lb_try_duration` of its
  route. Without that line Caddy refuses with `502` at once.
- **D-14 Versions are agreed at the gateway:** the three of today. To the services it speaks the newest.
- **D-15 No batches.** Only `2025-03-26` has them, and the next revision took them out. A batch could name two
  services, and its answers would have to be held to be joined. It is refused with `-32600`, "batches are not
  supported", under every version. This is the one thing served today that is dropped, and it departs from the text of
  `2025-03-26`.
- **D-16 `serverInfo.name` is `windmill`,** as before the switch. `instructions` are one sentence of the gateway's and
  then each service's text, in the order of the list. A service gives a caller who holds none of its grants no text.
- **D-17 A service that is down does not take the other with it.** The gateway tries to reach a service for up to 10
  s, for `tools/list` and a call alike, so that a deploy's restart is a wait and not a refusal. A product's service is
  away for about a second, and for 5 s more where a device that lost its network never answers the close of its live
  socket. The 10 s SHOULD NOT be shortened for the tools: a client asks for them once, as it connects, so a product
  missed then costs it its tools for the whole connection. `initialize` and `resources/list` wait 2 s, since a missed one
  costs a sentence or a document, and a client that asks for all three in turn is connected in under 15 s. After that:
  - a list has the other's tools. In `instructions`, which the model reads, the missing one's place says so: "Gym did
    not answer as you connected, so its tools may be missing. To have them, ask the person to reconnect Windmill."
  - a call is refused as the service's own `busy` is: it did not begin and wrote nothing, so send it again. Where the
    connection broke after the call was sent, the answer says that it may have run, and to read before repeating.
  - with no service left, the answer is `503` with `Retry-After`. A `401` from any service is the answer.

  When the host starts, the gateway is up before both services are. A client that connects then waits, and gets every
  tool as soon as both answer. After 2 s it has the `503`, which it shows as a server that cannot be reached. No
  sign-in is asked for or lost by it, and the next try connects.

  The account server is behind every service, which asks it who a bearer is. While it is replaced a service knows those
  it saw in the last 30 s. With another, `tools/list` waits the 10 s and a call has the `503` at once. Caddy tries to reach it as
  long where an agent registers or renews, so an access token that runs out then is renewed by the new server and nobody is
  asked.
- **D-18 `listChanged` stays `false`.** To tell a client that a service is back, the gateway would hold a stream open
  for each one. A client that knows the tools calls them as soon as the service answers.

## §6 Each check once

| What | Where |
|---|---|
| 25 requests a second for an address, MCP's CORS and refused origins, versions, `401`'s challenge | the gateway, with the package's `RateLimit` and the CORS moved out of it. The services lose theirs, and the address is not sent on |
| Whose bearer, its grants, its revocation, the 30 s cache | the service |
| Marks of a body, an account's 4 requests, the room for answers, the line of 2 calls | the service, whose memory it is |
| The length of a body, 1 MiB | both, since both hold it: one constant in `service_mcp` |

- **D-19 Revocation needs nothing here.** The gateway keeps no bearer and no answer. The account server tells the
  services, as it does today.
- **D-20 One line for a call, and the service writes it.** The gateway writes a line for what it answers itself, and
  for a call whose service was not reached or broke off, before its answer's head or after it, which is also reported to
  Sentry as `gateway.mcp.relay`. A
  line has the method, the product, the outcome and the duration. It never has the name that was sent, an argument or
  an answer.

## §7 Deploy

- **Container:** `agents-gateway`, port 8092, on `default` for Caddy and on `internal-doors` for the services, 256 MiB:
  128 for the exchanges under way, one address's at most a quarter of them, 64 for 1,024 connections and 12 at rest. The
  sum and what was measured are in its [ARCHITECTURE.md](../../services/agents-gateway/ARCHITECTURE.md), "Bounds".
- **Settings:** `AGENTS_GATEWAY_SERVICES`, `WINDMILL_API_URL`, `WINDMILL_MCP_ALLOWED_ORIGINS` (the services stop
  reading it) and Sentry's. No secret.
- **Health:** `GET /health` answers while the process serves. It does not ask the services: one that is down would
  take the gateway, and with it the other, out.
- **Caddy,** in `product_doors`: `@agents path /mcp /.well-known/oauth-protected-resource/mcp` to
  `agents-gateway:8092`. The four MCP paths leave `@roadmap` and `@gym`.
- **The deploy** pins and starts it after the products, as an eighth unit without a database.

**The web:** Connect goes back to one server, `windmill`, with one command for each client, and loses the choice of
product and its `?product=`. The questions to try are both products'. `connect.html`, and Connect's words in all eight
languages, name one address. Settings no longer tells two connections apart by product. The consent page gains its
switches, which no board draws, so [consistency.md](../design/consistency.md) records them.

**Documents that name the old addresses:** roadmap-service.md §7.1, §8, §11 and R-7; gym-service.md §0, §3 and §7;
[roadmap-agents.md](roadmap-agents.md) §7 (below); `backend/` AUTH, AUTHZ, RUNNING and `deploy/README.md`; the
ARCHITECTURE and RUNBOOK of both services and of `packages/service`; consistency.md; marketing report 12; the `verify`
skill. The local stack, the roadmap rig and the iPhone's gym flow connect at `/mcp` too.

**Agents on the tree keep an address of their own,** as the owner ruled on 2026-12-22 and again on 2026-12-24. Their key
opens nothing at `/mcp`. `/roadmap/mcp` closes with this change like `/gym/mcp`, and the build of the agents opens it
again for their keys alone ([roadmap-agents.md](roadmap-agents.md) §7). Until then no agent's key exists.

## §8 What speaks against one address

- **One more thing to fail** in front of both products. It keeps nothing, so a restart costs a wait, as long as Caddy
  waits for it (D-13), but a fault in it stops all agents, where each product stood alone.
- **43 tools in one connection.** Some clients give a model only the first 40 (Cursor's users report it). C++'s `/mcp`
  had as many, and D-10 is the way to fewer.
- **The boundary of §3:** scope alone keeps the products apart, no longer the audience.

None outweighs signing in once.

## §9 The build

Pull requests from `one-address/<part>` into one branch, `agents/one-address`, which goes to `main` whole, since a
half of it closes the old doors or opens a new one to nothing. 0 comes first. The rest have this document as their
contract and can be built side by side, 1 before 2.

| | What | Size, in lines |
|---|---|---|
| 0 | The split: what the gateway shares with a product's service leaves `service_shell` for a crate of its own, `service_process`: the environment, the log and reports, the limit on an address. Moves only | about +150, −50 beside the moves |
| 1 | `packages/service`, roadmap and gym: MCP on the internal listener; sessions, batches, CORS, origins and the discovery document go | about +400, −1 500 |
| 2 | `services/agents-gateway`: the service, its tests against two made-up products, its workflow | about +1 500 |
| 3 | The account server: one resource, any other refused, scopes written out as they are granted and in the rows that stand | about +250, −100 |
| 4 | Deploy: compose, Caddyfile, the eighth unit, their tests; the local stack and the rig | about +350, −50 |
| 5 | The web: Connect, the guide, the consent's switches, Settings, eight languages | about +400, −600 |

Speaking MCP `2026-07-28` is a sixth, later, in the gateway alone.
