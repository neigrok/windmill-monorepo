# Authz: what a credential opens

[AUTH.md](AUTH.md) says who a person is and how a session is made. This says what a request is served as once it sends a
credential. The server holds no roadmap, workout or page: each product's own rules (whose a record is, who may read one, what
an agent may write) are its service's, in [roadmap-service.md](../docs/foundation/roadmap-service.md),
[gym-service.md](../docs/foundation/gym-service.md) and [journal-service.md](../docs/foundation/journal-service.md).

## Who asks

`SentCaller` (`platform/adapters/http/Caller.h`) reads a request's caller by the one credential rule (AUTH.md, Native surface
notes), and `AuthService::revalidate` resolves the session's digest to its account and rolls the session. Every REST route goes
through it, and none trusts a user id a client sends. A door reads and writes the caller's own rows and no one else's; an id
that names another account's row is answered as an absent one.

## What each credential opens

| Credential | Opens |
|---|---|
| A session (`wm_session` cookie, or its secret as a bearer) | The account's own doors here, and each product's sync and REST at its service |
| A personal MCP key (`mcp_keys`, digest at rest) | The MCP resource, `<WINDMILL_API_URL>/mcp`: every product and level there was on the day it was made. No door here: `GET /v1/me` answers it `401` |
| An OAuth 2.1 access token | The same resource, by the scopes that both it and its grant name. One bound to any other resource, or with no grant behind it, opens nothing. No door here |
| An installation's credential (`X-Windmill-Installation`) | An AI pass for a device with nobody signed in, and nothing else |
| A product service's secret | That service's own doors on the internal listener, and no other service's |

A stored scope opens the products and levels it names and nothing else, so a product that joins later is closed to every
key and connection made before it, and an empty scope, which no table takes, would open nothing
([agents-gateway.md](../docs/foundation/agents-gateway.md) D-9). A tool signed in again changes its grant, not the tokens it
holds: signed in for less, each of them opens less, once the 30 s a service keeps an answer are over, and signed in for more,
none opens more than it was issued for.

A product's service holds no credential of its own. It asks the internal listener what a token is
(`CredentialResolution`, roadmap-service.md §8.2), for the app or for MCP, and is answered the account, the scopes and the
session's id, or unknown. A session, key or grant that ends is owed to every service as a revocation, so a service that holds
an answer drops it ([RUNNING.md](RUNNING.md) §4).

## The order

The rate limiter is a `registerSyncAdvice`, not a Drogon filter, because a pre-routing advice that returns a response binds to
the observer overload and is silently dropped. The sync join point runs ahead of routing, so the order is: the listener's own
paths, preflight, rate limit, then the route, which authenticates and authorizes.

## Still open

- **Rolling-session write amplification.** `AuthService::revalidate` calls `refreshSession`, a database write, on every
  authenticated call, with no throttle. That is a write per read. Roll only when a session is near its expiry.

## Rules that do not expire

- Only `caddy` publishes a port, which `deploy_production_test.py` holds the compose file to.
- Never read the acting user from the request body or a client field: always from the server-resolved session.
- The `wm_session` cookie is `SameSite=Lax`, which blocks cross-site POST. Don't loosen it to `None` without CSRF tokens.
