# Operating the accounts service

The [architecture](ARCHITECTURE.md) says how the service is made, [AUTH.md](AUTH.md) what its public doors take and answer,
[AUTHZ.md](AUTHZ.md) what a credential opens, and [OBSERVABILITY.md](OBSERVABILITY.md) which lines it writes. In production
it is the compose service `server`, on the database `windmill`. How it is deployed, its secrets and its backups are in
[deploy/README.md](../../deploy/README.md).

Never paste a session token, a cookie, a mailed link or code, any `…_SECRET`, `…_TOKEN` or `…_KEY`, or a person's address
into tickets, chat or logs. The service's own lines name none of them.

## Build and local checks

[ARCHITECTURE.md](ARCHITECTURE.md#checking-it) has the commands for the crates. `tests/wire` starts the built program on
databases of its own and judges it by HTTP. From the repository root, with `psql` and `openssl` on the path:

```sh
ACCOUNTS_SERVER="$PWD/services/accounts/target/debug/windmill-accounts" \
  python3 -m unittest discover -s services/accounts/tests/wire -p '*_test.py'
```

`ACCOUNTS_TEST_DATABASE_URL` names the PostgreSQL they make their databases on, `postgresql:///postgres?host=/tmp` when
unset. With `WINDMILL_AI` naming a built `windmill-ai`, a paid month is also funded at the AI service itself.

The image builds from the repository root, with the shared packages as named contexts:

```sh
docker build --build-context sync=packages/sync --build-context service=packages/service -t windmill-accounts services/accounts
```

## Run it on this machine

`tools/local-stack/local_stack.py` runs every service behind one origin, on throwaway databases, with an account signed in
([the verify skill](../../.claude/skills/verify/SKILL.md)). Take it for anything that needs a roadmap, a workout, a page or a
phone: an iPhone simulator signs in there with `-server http://127.0.0.1:18600` and the code `482913`.

This is the accounts service alone. It makes and migrates its tables as it starts, so an empty database is enough:

```sh
createdb -h /tmp --template=template0 --encoding=UTF8 windmill
cd services/accounts
DATABASE_URL="postgresql:///windmill?host=/tmp" PORT=8088 \
  WINDMILL_APP_URL=http://localhost:5173 WINDMILL_API_URL=http://localhost:8088 \
  ROADMAP_INTERNAL_URL=http://127.0.0.1:8087 ROADMAP_INTERNAL_SECRET=dev-roadmap-in ROADMAP_PLATFORM_SECRET=dev-roadmap-out \
  GYM_INTERNAL_URL=http://127.0.0.1:8089 GYM_INTERNAL_SECRET=dev-gym-in GYM_PLATFORM_SECRET=dev-gym-out \
  JOURNAL_INTERNAL_URL=http://127.0.0.1:8091 JOURNAL_INTERNAL_SECRET=dev-journal-in JOURNAL_PLATFORM_SECRET=dev-journal-out \
  WINDMILL_REVIEWER_EMAIL=john@example.com WINDMILL_REVIEWER_CODE=123456 \
  cargo run --bin windmill-accounts
```

The three product services need not run: what they are owed waits, a `WARN` line for each try. No mail is sent without
`RESEND_API_KEY`, so sign in as [the reviewer](AUTH.md#the-reviewers-account), whose code is known:

```sh
API=http://localhost:8088; JSON='Content-Type: application/json'
curl -s $API/v1/auth/magic-link -H "$JSON" -d '{"email":"john@example.com","door":"app"}'
SESSION=$(curl -s $API/v1/auth/verify-code -H "$JSON" \
  -d '{"email":"john@example.com","code":"123456","sessionTransport":"bearer"}' | jq -r .session)
curl -s $API/v1/me -H "Authorization: Bearer $SESSION"
curl -s http://127.0.0.1:8081/internal/credentials/resolve -H 'Authorization: Bearer dev-roadmap-out' -H "$JSON" \
  -d "{\"token\":\"$SESSION\",\"audience\":\"app\"}"
```

`npm run dev` in `web/` finds it at `http://localhost:8088`, or where `VITE_API_BASE_URL` says; only the account's own
screens work there.

## Configuration

A variable set to nothing counts as unset. Every setting the service cannot start by stops it before it listens: one line on
stderr, `windmill-accounts: <why>`, naming the variable and never its value, and exit `1`.
`windmill-accounts --check-settings` does only that and ends; a deploy asks it before it replaces anything.

**Where it listens and who it serves**

| Variable | Default | Holds |
|---|---|---|
| `DATABASE_URL` | required | the PostgreSQL URL of its database |
| `WINDMILL_HOST`, `PORT` | `0.0.0.0`, `8080` | the public listener, which only Caddy reaches |
| `WINDMILL_INTERNAL_ADDRESS` | `127.0.0.1:8081` | the internal listener, a host and a port. Production names the service's alias on `internal-doors`, `server-internal:8081`, so it answers there only |
| `WINDMILL_APP_URL` | required | the app's origin: the base of mailed links, the first origin allowed, and by its `https` whether cookies are `Secure` |
| `WINDMILL_API_URL` | required | the origin the doors are reached at: the OAuth issuer, the MCP resource `<it>/mcp`, Apple's and Google's return addresses. In production the same as the app's |
| `WINDMILL_ALLOWED_ORIGINS` | none | more origins, comma-separated, each as a browser sends it |
| `WINDMILL_COOKIE_DOMAIN`, `WINDMILL_COOKIE_RETIRED_DOMAINS` | none | the session cookie's `Domain`, and every one it had before, comma-separated ([AUTH.md](AUTH.md#in-a-browser)) |
| `WINDMILL_OWNER_EMAILS` | none | the people building this, comma-separated: they hold Windmill One |
| `WINDMILL_REVIEWER_EMAIL`, `WINDMILL_REVIEWER_CODE` | none | [the reviewer's account](AUTH.md#the-reviewers-account), both or neither |

**The product services.** For each of `ROADMAP`, `GYM` and `JOURNAL`, all required:

| Variable | Holds |
|---|---|
| `<PRODUCT>_INTERNAL_URL` | the service's internal listener, such as `http://gym-internal:8089` |
| `<PRODUCT>_INTERNAL_SECRET` | the bearer this service sends there |
| `<PRODUCT>_PLATFORM_SECRET` | the bearer that service sends here |

The six secrets must all differ and hold no blank or control character.

**Signing in**

| Variable | Default | Holds |
|---|---|---|
| `RESEND_API_KEY` | none | the mail service's key. Without it every mail is refused, `502` |
| `RESEND_FROM` | `Windmill <login@windmill.works>` | the sender, on a domain verified at Resend. Never `onboarding@resend.dev`: Resend delivers it to the account's owner alone, so sign-up breaks for everyone but the person testing it |
| `APPLE_CLIENT_ID` | none | the app's bundle identifier |
| `APPLE_NATIVE_ENABLED` | off | `1` opens the door for the token an iPhone app is given |
| `APPLE_TEAM_ID`, `APPLE_KEY_ID`, `APPLE_PRIVATE_KEY` | none | the Sign in with Apple key, all three or none. The `.p8` as its file has it or on one line |
| `APPLE_TOKEN_SEAL_KEY` | none | 32 random bytes as unpadded base64url, which [Apple's tokens](AUTH.md#apples-tokens) are sealed under. Keep it |
| `APPLE_BROWSER_CLIENT_ID` | none | the Services ID for Apple's page in a browser. Needs `APPLE_CLIENT_ID` and the key |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | none | sign-in with Google. One alone leaves it off, without a word |
| `ANDROID_APP_CERTIFICATES` | none | the SHA-256 fingerprints of the certificates the Android app is signed by, as Google Play writes them (`AB:CD:…`), comma-separated. They open the doors of a [restore key](AUTH.md#on-a-persons-next-phone) |

**Windmill One and the AI services**

| Variable | Default | Holds |
|---|---|---|
| `SUBSCRIPTIONS_INTERNAL_URL`, `SUBSCRIPTIONS_INTERNAL_TOKEN`, `AI_INTERNAL_URL`, `AI_FUNDING_SECRET` | none | the subscriptions' ledger and the AI service's grants door, each with its bearer: all four or none. Without them nobody can buy Windmill One, and a line at start says so |
| `SUBSCRIPTIONS_PURCHASABLE_STORES` | none | where the paid line is open: `app_store`, `play_store`, comma-separated |
| `AI_PASS_PRIVATE_SEED` | none | the Ed25519 seed passes are signed with, as unpadded base64url. Without it no pass is given |
| `AI_PASS_KID` | with the seed | the key's id: 1 to 32 lowercase letters, digits or `-` |
| `AI_PASS_MIN_VERSIONS` | with the seed | a JSON object, the oldest version served of each use: `{"gym.coach":1,"journal.talk":1,"roadmap.coach":1}`. A use it does not name is refused |
| `AI_PASS_ENVIRONMENT` | by `WINDMILL_APP_URL` | `production` or `development`. An `https` app is always `production`, where a published test key is refused |
| `AI_INSTALLATIONS_ENABLED` | `false` | whether an app nobody has signed in on may use AI |
| `AI_INSTALLATION_IP_HMAC_KEY` | with the switch | 32 bytes or more, under which a network's address is hashed |
| `AI_INSTALLATION_ISSUES_PER_DAY`, `AI_INSTALLATION_GENERATIONS_PER_HOUR` | `10`, `30` | what one network may have: new installations a day, signed-out passes an hour |

**Telemetry**

| Variable | Default | Holds |
|---|---|---|
| `SENTRY_DSN`, `SENTRY_ENVIRONMENT`, `SENTRY_RELEASE` | none | where errors are reported; the image can carry the release |
| `AMPLITUDE_API_KEY`, `AMPLITUDE_HOST` | none, `api2.amplitude.com` | product analytics; `api.eu.amplitude.com` for the EU |
| `WINDMILL_EVENTS_RETENTION_DAYS`, `WINDMILL_FEEDBACK_RETENTION_DAYS`, `WINDMILL_SERVER_ERROR_RETENTION_DAYS` | `180`, `365`, `180` | how long those rows are kept; `0` is for good |

`RESEND_BASE_URL`, `APPLE_BASE_URL`, `GOOGLE_BASE_URL` and `GOOGLE_KEYS_BASE_URL` put a played vendor in place of the real
one, for tests.

## The start and the stop

The service reads its settings, migrates its database, binds both listeners and says "the accounts service serves". The
migrations are in `migrations/`, forward only; one already run is never changed, since its checksum is kept.

At `SIGTERM` the listeners take nothing new and what is on its way has 5 s. What was not told to another service is still
owed in the database, and is told after the next start. The exit code is `0`.

## The internal listener

The product services call it on `internal-doors`. Each request carries
`Authorization: Bearer <that service's PLATFORM_SECRET>`, and the secret says which service asks.

| Door | Answers |
|---|---|
| `GET /health` | `200 {"status":"serving"}`, open to all, and asks nothing of the database |
| `POST /internal/credentials/resolve` `{"token","audience"}` | Whose a token is: `session`, `mcpKey`, `oauthToken` or `unknown`. `audience` is `app` or `mcp`; keys and OAuth tokens open `mcp` alone |
| `PUT /internal/sessions/{id}/replicas/{product}` `{"replica"}` | `204`: the copy that session last pushed from, for the asking service's own product. `404` when the session has ended |
| `POST /internal/ai-passes` `{"account","feature":"echoes"}` | Journal alone: `{"pass","expiresAt"}` to write Echoes with. `409` with `feature_unasked` or `feature_off` by the person's answer, `404` for an account that is closed or gone |

Everything else is a bare status: `401` for no secret, a wrong one, or another service's door; `400` for a body it cannot
read; `503` while the database is away, or for a pass where no key signs them. A `401` in production means the two containers
hold different secrets. The wire is in [roadmap-service.md](../../docs/foundation/roadmap-service.md) §8.

## What it owes

What another service must hear is written in the transaction that made it true, and told until it is heard. So a service that
is down loses nothing, and nobody waits for it but an ending: a session's row stays, already dead, and an erased account's
address stays taken, until all three product services have answered.

| Owed | Table | Looked at | Tried again |
|---|---|---|---|
| Names, answers about Echoes, ends, erasures and roadmap copies, to the product services | `owed_service_calls` | each second | after 1 s, doubling to 5 min |
| Paid months, to the AI service | `period_grants` | each second | after 1 min, doubling to 1 h |
| Erased accounts, to the subscriptions service | `owed_subscription_unbinds` | every 10 s | after 1 min, doubling to 1 h |
| Revokes, to Apple | `owed_apple_revokes` | every 10 s | after 1 min, doubling to 1 h, for 30 days |

The kinds in `owed_service_calls` are `put-account`, `put-echoes` (journal's), `revoke-credential`, `erase-account` and
`plant-signup-fork` (roadmap's).

## When something is stuck

Commands run in `~/windmill` on the host, and `psql` stands for `docker compose exec db psql -U windmill windmill`.

**It does not start.** `docker compose logs --tail 50 server` ends with `windmill-accounts: <why>`. A deploy names a bad
setting before it replaces anything. For an address that does not resolve see
[the deploy README](../../deploy/README.md#the-product-services).

**Everything answers `503 busy`.** The database is away: `docker compose ps db`.

**Sign-ins at one address answer `503 account-erasing`.** Its closed account is being erased, and a product service has not
answered. What is owed, and why:

```sql
select service, kind, attempts, last_outcome, to_timestamp(next_at_ms / 1000) as next_at
from owed_service_calls where not acknowledged order by service, id;
```

`last_outcome` is the status, or `unreachable`, `timeout`, `cut`, `network` or `too-large`. Mend that service; the call goes
by itself.

**A line `accounts.owed <service> <kind>` with the outcome `stopped`.** The service answered `400`, which it would answer
again, so the call waits for a person. Mend what it refused, then make the call due:

```sql
select id, service, kind, attempts, last_outcome from owed_service_calls where next_at_ms is null and not acknowledged;
update owed_service_calls set next_at_ms = 0, version = version + 1 where id = <id>;
```

An acknowledged call has no `next_at_ms` either: it waits for the other two services and not for you.

**The outcome `fault`** is an answer no healthy service gives, such as `401` (the secrets differ) or `500`. The call is tried
again.

**A purchase does not show.** Read the `accounts.ledger` lines and
[Windmill One: the entitlement copy](../../deploy/README.md#windmill-one-the-entitlement-copy).

**No mail arrives.** `POST /v1/auth/magic-link` with the outcome `failed` has Resend's answer in `error`. An `ok` was taken
by Resend: look in its dashboard, then at [the templates](AUTH.md#the-mails).

**Apple's revokes stay owed.** `answer` in `accounts.owed apple revoke` says why: `unconfigured` is a missing key, seal or
identifier, `unsealable` a token sealed under another `APPLE_TOKEN_SEAL_KEY`, which only the old key opens.

## After a restore

[Restore a database backup](../../deploy/README.md#restore-a-database-backup) has the steps. One more is this
service's, before it starts on the restored database. Each name it tells carries a number from the sequence
`roadmap_name_orders`, and a product service drops a name numbered below the one it holds. A restored sequence may have gone
back, so read the greatest number each product's database holds:

```sql
select coalesce(max(name_order), 0) from sync.accounts;
```

and set the sequence past the greatest of the three, here `<greatest>`:

```sql
select setval('roadmap_name_orders', greatest(<greatest> + 1, (select last_value from roadmap_name_orders)));
```
