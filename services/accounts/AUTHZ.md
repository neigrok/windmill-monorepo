# Authz: what a credential opens

[AUTH.md](AUTH.md) says who a person is and how a session is made. This says what a request may do once it brings a
credential. This service holds no roadmap, workout or page. Whose a record is, who may read one and what an agent may write
are its product's rules: [roadmap-service.md](../../docs/foundation/roadmap-service.md),
[gym-service.md](../../docs/foundation/gym-service.md) and [journal-service.md](../../docs/foundation/journal-service.md).

## What each credential opens

| Credential | Opens |
|---|---|
| A session: the `wm_session` cookie, or its secret as a bearer | The account's own doors here, and each product's sync and REST at its service |
| An agent's key | The MCP resource, `<WINDMILL_API_URL>/mcp`: every product and level there was on the day it was made. No door here |
| An OAuth access token | The same resource, by the scopes that both it and its connection name. No door here |
| An installation's credential, in `X-Windmill-Installation` | An AI pass for an app nobody is signed in on, and its own two doors under `/v1/ai/installations` |
| A product service's secret | The internal listener's doors, as that service alone |

A door reads and writes the caller's own rows. The account comes from the credential, never from a body or a query. The one
door that takes an account's id, `DELETE /v1/me`, holds it against the caller's. An id of another account's row is answered
as one that is not there.

A stored scope opens the products and levels it names and nothing else, so a product that joins later is closed to every key
and connection made before it ([agents-gateway.md](../../docs/foundation/agents-gateway.md) D-9). A tool signed in again
changes its connection, not the tokens it holds: signed in for less, each opens less, once the 30 s a service keeps an answer
are over; signed in for more, none opens more than it was issued for.

## How a product service knows

It holds no credential of its own. It asks the internal listener what a token is, for the app or for MCP, and is told the
account, the credential's id and, for an agent, the grants on that service's own product; or that it is unknown
([RUNBOOK.md](RUNBOOK.md#the-internal-listener)). A session, key or connection that ends is owed to every service, so one
that remembers an answer drops it ([RUNBOOK.md](RUNBOOK.md#what-it-owes)).

## The order

A request passes the preflight, the address's limit, then its route, which reads the credential and decides. Where a page
could bring a person's cookie, the route judges the page too ([AUTH.md](AUTH.md#every-door), "Pages").

## Rules that do not expire

- Only `caddy` publishes a port, which `backend/test/deploy/deploy_production_test.py` holds the compose file to. The
  internal listener is on `internal-doors`, which Caddy is not on.
- Never read the acting account from anything but the credential.
- The `wm_session` cookie is `SameSite=Lax`, which keeps another site from posting with it. Don't loosen it to `None` without
  CSRF tokens.
