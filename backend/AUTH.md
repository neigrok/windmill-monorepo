# Auth

Passwordless. One door keyed by email, 15-minute single-use links — every mint also carrying a
6-digit code twin a native app types instead of tapping — and 90-day rolling sessions. This file
is the contract the frontend consumes and the operator's wiring reference.

## Shape

```
domain/Auth.{h,cpp}                 email parsing, verdicts, lifetimes — pure, no I/O
application/AuthService.{h,cpp}     the lifecycle pipeline (load → domain → persist → email)
ports/AuthRepository.h              users + magic_links + sessions persistence
ports/SessionReplicas.h             each session's latest replica at each product service, which the service reports
ports/EmailSender.h                 sendMagicLink / sendForkLink / sendSignInCode
ports/TokenGenerator.h              mint() / mintCode() / digestOf()
adapters/postgres/PgAuthRepository  the SQL
adapters/crypto/OpenSslTokenGenerator  32B RAND_bytes → url-safe base64; SHA-256 hex digest;
                                       mintCode() → 6 decimal digits, rejection-sampled (no bias)
adapters/email/ResendEmailSender    Resend HTTP API — 'magic-link' / 'magic-link-fork' /
                                       'magic-code' stored templates
adapters/http/AuthApi               the REST surface + session cookie
adapters/clock/SystemClock          wall clock (tests inject a fake)
```

Secrets (link token, session token) travel in the URL / cookie or an opted-in native response body; only their SHA-256 digest is stored,
so a database leak resurrects nothing.

## Endpoints

All JSON. The session rides in an `HttpOnly` `wm_session` cookie; `Authorization: Bearer <secret>`
is also accepted (API, native apps, tests). The copy in every reply below is the house copy: it is
written on the server, and clients render what they are given rather than composing their own.

### `POST /v1/auth/magic-link` — request a link (or, through the app door, a code)

Request `{ "email": "sam@example.com", "forkOf": "t_1a2b3c", "door": "app" }` — `email` alone is the
common case. `forkOf` (optional) is a tree id riding the credential: verify plants a copy of that
tree into whatever account signs in, and it is dropped silently when longer than 64 chars. `door`
(optional): `"app"` makes the mail carry the row's 6-digit code instead of the link; absent or any
other value sends the link mail. Every mint stores BOTH credentials on the one `magic_links` row —
either spends it, and one mint is one unit of the 9-per-window budget whichever mail it sends.

| Result | Status | Body |
|---|---|---|
| Mail sent | `200` | `{ "status": "sent" }` |
| Address unfinished | `400` | `{ "error": "That address looks unfinished — check the ending.", "code": "invalid_email" }` |
| Too many in a row | `429` | `{ "error": "That's a few links in a row. Check your spam folder first — or try again in 10 minutes.", "code": "rate_limited" }` |
| Mail provider down | `502` | `{ "error": "Can't reach windmill.works", "detail": "Nothing you've written is lost.", "code": "unreachable" }` |

### `POST /v1/auth/verify` — complete a link

Request `{ "token": "<the secret from the emailed URL>" }`. A client that keeps no cookie adds
`"sessionTransport": "bearer"`; the successful body then also carries `"session": "<secret>"`.
Omitting this opt-in leaves the web response unchanged, including every cookie line.

| Result | Status | Body / effect |
|---|---|---|
| Valid | `200` | `{ "user": { "id", "email", "name" } }` + `Set-Cookie: wm_session=…` |
| Expired / used / unknown | `410` | `{ "error": "That link has expired", "detail": "Links work once and last 15 minutes.", "code": "expired" }` |
| The address's account still being erased | `503` | `{ "error": …, "code": "account-erasing" }` + `Retry-After: 1`; the link stays unspent |

The account is created here on first sign-in. Expired, already-used and unknown collapse to one
screen, so nothing leaks. A successful verify may also carry `"forkedTree": "<tree id>"` when the
link rode in with a `forkOf`; a fork that cannot be planted degrades to a plain sign-in rather than
blocking the door. The session's transaction owes the roadmap service the plant
(one an account and source) and the answer makes it once: `forkedTree` comes from its `200`, and a
busy or slow service answers a plain sign-in while the plant stays owed and the copy arrives by
sync ([RUNNING.md](RUNNING.md) §4, the calls owed to the product services). The request waits on the
plant 5 s at most and holds no IO thread meanwhile: the plant runs on workers of its own, and when they are too
full to take it the sign-in answers plain at once. A server told to stop answers every sign-in still waiting plain,
before it stops serving, the plant left owed.

### `POST /v1/auth/verify-code` — complete a code (the app door)

Request `{ "email": "sam@example.com", "code": "483201" }`. The iOS engine client adds
`"sessionTransport": "bearer"` to receive the session secret in the successful response body.

| Result | Status | Body / effect |
|---|---|---|
| Valid | `200` | `{ "user": {…} }` (+ `forkedTree` when one rode the row) + `Set-Cookie: wm_session=…`; with `sessionTransport: "bearer"`, also `"session": "<secret>"` |
| Wrong / expired / used / exhausted / unknown email | `410` | `{ "error": "That code didn't work", "detail": "Check the digits, or send a fresh one.", "code": "expired" }` |
| Missing email or code | `400` | `{ "error": "Missing code", "code": "bad_request" }` |

The lookup is the NEWEST live row for the address — unspent, unexpired, fewer than 5 attempts — so a
resend supersedes the code before it. A wrong guess spends one attempt on that row (one atomic
`UPDATE … SET attempts = attempts + 1 RETURNING attempts`); at 5 the row is dead and a fresh request
is the remedy. A right guess burns the row through the same atomic `consumed_ms` flip the link uses,
then runs the identical `mintSessionFor` tail (find-or-create, revival in grace or erasure past it,
90-day rolling session). Every failure collapses to the one 410 body, so the endpoint cannot be
probed for which addresses hold pending codes or accounts.

Only the exact string `"bearer"` opts in. Web and Android requests without it retain their exact
serialized response body and cookie lines, covered by `AuthApiTest`. The secret in the native body
is the live cookie's secret; store it in Keychain and send `Authorization: Bearer <secret>`.
Native clients discard the cookies, including the expiry lines for retired cookie scopes.

A 6-digit code has 10⁶ states, so the bound is the defense, not the digest at rest: 15-minute life,
single use, 5 attempts per row, and a per-IP bucket on `/v1/auth/verify-code` (10/min, burst 10, in
`main.cpp`'s sync advice).

#### The reviewer's account

A store's reviewer has no inbox to read a code from, and Windmill has no passwords. `WINDMILL_REVIEWER_EMAIL` names the
one address whose code never changes, `WINDMILL_REVIEWER_CODE`: a request there mails nothing, answers `sent` and sets that
code on the row, so the reviewer asks for a code and types the one the store was given. All else is as for any address: the
row's 15 minutes, its single use, its 5 attempts and the 9 requests a window, so a stranger who knew the address could try
45 codes in ten minutes. The account holds invented data alone, and the server refuses to start on an owner's address.
The address and the code are secrets: neither is written in this repository. `tools/reviewer-account/set-up.sh` draws them,
deploys with them and fills the account. Unset both once no review needs them.

### `GET /v1/me`

```json
{ "user": { "id", "email", "name" }, "session": "<id>",
  "signInMethods": [{ "kind": "email", "email": "sam@example.com" }, { "kind": "apple", "email": "<email_at_link>", "relay": true }],
  "roadmapReplica": "rp_…", "gymReplica": null, "journalReplica": null }
```

answers `200` when the request's credentials resolve (the window of each session they name rolls forward), else `401 {}`.
Email is first; bound providers follow. Apple is absent when unbound. Its address and relay flag
describe the door at attachment, not the account's email or the latest sign-in token.

`/v1/me` reads its caller as every door does (Native surface notes): the `Bearer` scheme in any case,
and served through the cookie's session when the request sends one, else the bearer's. Two session
cookies, two `Authorization` lines, a credential that carries no token, a cookie and a bearer of two
accounts, or a credential no live session holds answer `401 {}`.

`session` is the id of the session the request is served through, the one `DELETE /v1/sessions/{id}` ends. An agent's key is
no session, so it answers `401` here as at every door of the account.

`roadmapReplica`, `gymReplica` and `journalReplica` are the replica this session last pushed each product for, `null` until
its first push there. The product's service reports it through the internal listener's
`PUT /internal/sessions/{sid}/replicas/<service>` ([roadmap-service.md](../docs/foundation/roadmap-service.md) §8.2, §8.5),
which records it on the session's row, and it goes with the row. A browser compares each with the replicas its own store of
that product has held, so it can tell that the store was cleared
([web-device-parity.md](../docs/foundation/web-device-parity.md) §7). The phones ignore them.

### `DELETE /v1/sessions/{id}`

Ends one session of the caller's account, by the id `GET /v1/me` and `GET /v1/sessions` answer.

| Result | Status |
|---|---|
| The caller's session ended, the one the request came on included | `204` |
| No live session holds the id: a repeat, with its dead cookie too, or an id that never was | `204` |
| The id is a live session of another account | `404` |
| Nobody signed in, and the id is a live session | `401` |

### `POST /v1/auth/logout`

Ends the session of every token the request sends, each token proof of its session, whatever shape the
credentials take: two session cookies, a cookie and another account's bearer, a token whose session has
expired, whose row goes too. Every session, key and grant ends by one path: with no product service configured
its row goes at once; with one or more, the row is marked revoked in the same transaction, which owes each service its
revocation, and goes once every one has acknowledged it. Marked, it is gone to every reader here, and no refresh
revives it ([RUNNING.md](RUNNING.md) §4, the calls owed to the product services). It expires the cookie in every one of its scopes (Frontend integration)
and answers `204` to every request, one whose credentials carry no token included (none, another
scheme, a bare `wm_session`, an empty `Bearer`), which ends nothing.

### `DELETE /v1/me`

Request `{ "account": "<the account id shown in the confirmation>" }`, with the caller's session.
The server compares that id with the authenticated account before closing anything. A different
account answers `409 { "error": …, "code": "account-mismatch" }`; a missing, empty or non-string
id answers `400` with code `malformed`. Both refusals retain every account, session and cookie.
Signed out answers `401`.

A match closes that account with a 30-day grace, revokes all its sessions, grants and API keys in the
same database transaction, clears the session cookie, and answers
`200 { "closingOn": "<ISO UTC>", "closesMs": <epoch ms> }`. A write
whose request authenticated before the close, such as a sync push in flight at a product's service, may still commit after
it; it lands in the closed account, comes back with it or goes with its erasure. An API key, an OAuth
code or an OAuth token never does: each is stored only while its account is open, read under a lock
the close's lock on the account excludes, and a key only while the session minting it is live too, so
a mint that meets a close answers `401` and stores nothing.

#### Recoverable deletion

Native callers persist the following complete request privately before sending `DELETE /v1/me`
with their session. The existing request containing only `account` remains supported.

```json
{
  "account": "<confirmed account UUID>",
  "operationId": "<new random UUID>",
  "proof": "<32 cryptographically random bytes as 64 lowercase hex characters>",
  "requestedAtMs": 1792940000000
}
```

Both UUIDs use canonical lowercase spelling. `requestedAtMs` is a positive integer below 2^53,
captured once with the operation. The account, operation id, proof and instant never change on a
retry. The phone seals the proof in its account-pinned pending-deletion record; it sends the tuple
only in the JSON body, never a URL, log or event. A new operation is admitted only when its instant
is less than five minutes from the server clock, read once the account row is locked, so a request
held at the lock behind a stale answer is stale too. A known matching receipt can be read throughout
its retention period regardless of that admission window.

Closure, the immutable receipt and the revocation of all the account's sessions, grants (with their
OAuth codes and tokens) and API keys commit in one database transaction. The session is rechecked
under the account lock; a second request authenticated before revocation cannot close it again,
including with a different operation id.
The legacy close also preserves the first active close deadline. Only an explicit restoration
clears that deadline and permits a later, newly confirmed operation.

Success is `200` with the exact shape
`{ "state": "closed", "closesMs": <epoch ms>, "closingOn": "<ISO UTC>", "receiptExpiresMs": <epoch ms> }`.
This proves that this operation committed, not that the account remains closed now. Reading or
resubmitting a matching old operation after restoration returns its original receipt, without
revoking the new session or an API key created since, clearing its cookie, closing the account again
or extending any deadline.

`POST /v1/account-deletion/result` takes the same JSON tuple and requires no account session.
Its capability reads only that operation's receipt. It never authenticates a session, reads account
content, changes credentials or restores/closes an account. Its `200` response is identical to the
close response. A wrong account, operation id, proof or instant, a missing receipt, and an expired
receipt all answer the same `404 { "state": "unavailable", "code": "unavailable" }`.
Unavailable proves neither closure nor failure: the close might still be in flight, the request
might never have arrived, or the receipt might no longer exist. Keep the pending account fence and
use this read endpoint for recovery; do not mint a new close operation or sign in to check.

Every recoverable response is `Cache-Control: private, no-store`. The remaining answers are:

| Status | Body | Meaning |
|---|---|---|
| 400 | `{ "state": "refused", "code": "malformed" }` | This malformed request made no mutation. |
| 409 | `{ "state": "refused", "code": "account-mismatch" }` | The close request names another account; this attempt made no mutation. |
| 409 | `{ "state": "refused", "code": "clock-ahead" }` | An unseen close request is at least five minutes ahead; this attempt made no mutation. Correct the clock before a newly confirmed operation. |
| 401 | `{ "state": "pending", "code": "unauthenticated" }` | The close session is unavailable. Recover the original operation; a successful close revokes this same session. |
| 503 | `{ "state": "pending", "code": "temporarily_unavailable" }` | Storage/transport failed. Recover the original operation; commit may have preceded the failure. |

`pending` describes an unknown client outcome, not a persisted server job. A lost response, any
unrecognized 5xx, and a refusal concerning a changed/malformed retry never disprove an earlier
possibly committed request. A close request older than the admission window with no matching
live receipt answers the same unavailable response, so receipt expiry cannot turn a replay into
a new close. Do not change `requestedAtMs` to bypass that boundary.

Receipts are readable for 35 days from the first close. They store only the account UUID, operation
UUID, SHA-256 of the domain-separated proof, original request instant, close deadline and receipt
expiry. No email, session token, raw proof or product content is retained. They survive the account's
30-day erasure so a late phone can confirm its owed local cleanup. The hourly retention sweep
removes expired rows in bounded batches; expiry is enforced on reads even before that sweep runs.
The proof grants no access after expiry. Post-expiry confirmation can be unavailable permanently.

Closure increments a durable OAuth account generation. Codes and refresh grants keep the generation
that admitted them; token insertion and access require a live account with that same generation.
Code admission rechecks the original session under the account lock, and the code keeps that session's
digest: the token exchange spends the code and reads the session in one statement, and a code whose
session has been signed out, revoked or has expired, or a code that names none, as one issued before
codes named their session, exchanges for nothing. A pre-close authorization,
consumed code or rotated refresh cannot acquire credentials after closure or restoration. Initial
grant metadata and its token commit together. Restoration does not reset the generation.

Any sign-in before `closesMs` brings the account back with everything it holds, but not the
credentials the close revoked: a restored account has no API key and no connected tool, and the
person creates keys and connects tools again. From `closesMs` on, the close is final:
the account is erased in one transaction with every row of this database that names it, by the
first sign-in that meets it or by `ClosedAccountSweep` (hourly, 100 accounts a pass), whichever
comes first. A sign-in after that starts a new, empty account on the same address or door.
`closesMs` is `users.closes_at`, written with the close. An account closed before that column
existed was promised an unlimited undo; the deploy that adds the column dates it 30 days from that
deploy, never sooner than its own 30, and until a deploy dates it no close without a `closes_at`
is final.

With product services configured, an account whose close turned final first owes each of them its erasure
(`DELETE /internal/accounts/{id}`), in a transaction that read the close final under the account's lock, and its rows
here, its address and doors included, go only once every one has answered `204`. A sign-in that meets that account
meanwhile, by link, code, Apple or the link door, answers `503 { "code": "account-erasing" }` with `Retry-After: 1`
before it spends the link, code or Apple ticket it came with, so the same request signs in once the erasure is done;
Google's callback, whose code Google has spent already, bounces to `/?signin=account-erasing`, which the web's sign-in
door words; a callback refused otherwise bounces to `/?signin=google_failed`. The call is made
within a second and retried from 1 s doubling to 5 min.

An owed erasure is never undone by a sign-in, whatever its clock read and however many of the services have answered. A sign-in that read the close as not yet final may
reach the account after the sweep, on a later clock, owed its erasure. Every owing of an erasure holds the account's
`users` row, and so does every revive (`reviveUser`, `signInApple`, `redeemAppleTicket`), which asks
`ServiceOwing::erasureOwed` once it holds the row, before it commits: whichever holds the row first decides. A revive that
came first leaves the sweep a standing account and nothing to owe; one that came second rolls back and the sign-in answers
the same `503 account-erasing`. An account is revived before its link or code is spent, and in the transaction that
spends an Apple ticket, so what the refused sign-in came with is unspent.

Rows that a foreign key to `users` does not cascade from are named in `PgAuthRepository::endFinalClose`: telemetry and
feedback, the account's own, plus feedback left signed out with its address (an open account's feedback stays whatever
address it typed). The delete of the `users` row,
here or when an empty account is folded into another, records the unbind the account owes the
subscription service through a trigger, and the subscriptions share wakes the service's sweep once the
erasure commits ([subscriptions.md](../docs/foundation/subscriptions.md) §6.4). The delete of an Apple door that
holds a refresh token records the revoke it owes Apple the same way ([Apple's tokens](#apples-tokens)). Five kinds of
row stay: `ai_installation_accounts` keeps the account's id, with no address or content, so an installation stays
bound to the account that signed in on it (`platform/ai_installations/`); pending sign-in credentials belong to the
address and go at their expiry; account-closure receipts retain their narrow result until their 35-day expiry; the
owed unbind keeps the id alone until the subscription service takes it; the owed Apple revoke keeps the sealed token
alone, no id, until Apple takes it or 30 days pass.
The retention sweep collects both expiring kinds, and the owed Apple revokes 30 days old. `PgAuthRepositoryTest`
inventories every table with an account-shaped column and fails on unexpected survivors.

Erasure reaches this database, and each product's at its service. Events already forwarded to Amplitude, Sentry's issues and
logs, Resend's delivery records and database backups keep what they hold until their own retention
ends. At Apple it revokes the refresh token the account's Apple door holds; an account whose door holds none revokes
nothing, and Windmill stays authorized in that person's Apple Account until they stop it there
([Apple's tokens](#apples-tokens)).

### `POST /v1/auth/apple` — the authorization-code door

Request `{ "authorizationCode": "<from ASAuthorizationController>", "name": "Sam Gold" }`. The name
is Apple's, and Apple sends it exactly once — on the first authorization for that Apple ID — so it
arrives here or never; it seeds a NEW account and never renames an existing one.

| Result | Status | Body |
|---|---|---|
| Signed in | `200` | `{ "user": {…}, "session": "<secret>", "created": bool, "privateEmail": bool }` + `Set-Cookie` |
| No subject binding or account at the verified address | `200` | `{ "appleTicket": "<secret>", "expiresAt": <epoch ms> }`; no session or cookie |
| Already signed in — the door was bound to the caller | `200` | `{ "user": {…}, "attached": true }` |
| Signed in, that Apple ID opens another account with data | `409` | `{ "error": …, "code": "identity-taken" }` |
| Signed in, the takeover's fence release moved: it outlasted its 30 s hold, a later link of the account that Apple ID opens took it over, a release of it was answered, or that account's erasure is owed | `503` | `{ "error": …, "code": "unavailable" }` + `Retry-After: 1`, the error naming which; nothing moves |
| Signed in, a product service gave no answer to its footprint or fence, or was busy or stopping | `503` | `{ "error": "the <service> service did not answer the <footprint\|fence>: <fault>; try again in a moment", "code": "unavailable" }`, or `"the <service> service is busy or stopping and did not answer the <footprint\|fence>; try again in a moment"` for its own `503`, + `Retry-After: 1`; nothing moves |
| Apple refused or did not answer within 3 s, or the identity is unusable | `401` | `{ "error": "apple sign-in could not be completed" }` |
| Not configured (any of the four env vars missing) | `404` | `{ "error": "apple sign-in is not configured" }` |

`session` is the same secret as the cookie, returned in the body so a native client can keep it and
send it as `Authorization: Bearer`. An unmatched sign-in returns only an Apple ticket, for relay
and real addresses alike. Nothing is created or bound until the person answers. The ticket lasts
15 minutes, is single use and is stored only by its digest in `apple_tickets`, alongside the verified
subject, email, relay flag and once-only name. A ticket alone authenticates no request.

### `POST /v1/auth/apple/native` — the identity-token door

This route exists only with `APPLE_NATIVE_ENABLED=1` and a nonempty `APPLE_CLIENT_ID`; otherwise it
is an ordinary `404`. Request
`{ "identityToken": "<ASAuthorizationAppleIDCredential.identityToken as UTF-8>", "nonce": "<raw nonce>", "authorizationCode": "<ASAuthorizationAppleIDCredential.authorizationCode as UTF-8>", "name": "Sam Gold" }`.
Before authorization, generate a fresh cryptographically random nonce, retain it for this attempt,
and set `ASAuthorizationAppleIDRequest.nonce` to its lowercase SHA-256 hex digest. Post the original
nonce here. `name` is optional and seeds a new account only.

`authorizationCode` is optional and never a reason to refuse. Where the server keeps Apple's tokens, it redeems the
code at Apple's token endpoint once the identity token verifies, and the refresh token Apple grants the same subject
travels with the identity, sealed: onto the door, or onto the Apple ticket until the person answers it
([Apple's tokens](#apples-tokens)). A code that is absent, not a string, longer than 1024 bytes, refused by Apple,
unanswered within 3 s or granted to another subject keeps nothing, and the sign-in answers as it would without one.
Apple's keys and its token endpoint each have 3 s, so a sign-in's two calls to Apple stay inside the 8 s the app waits.
Apple redeems a code once, so the app sends each code once: a sign-in it replays after a paused session, once the
person has confirmed the account by email, carries no code, and the token the first redemption sealed onto the Apple
ticket follows it to the door it attaches.

The server fetches Apple's signing keys from `https://appleid.apple.com/auth/keys` over HTTPS and
verifies the RS256 signature and key id, issuer, bundle-id audience, expiry, issue time, optional
not-before time and hashed nonce. Client tokens never enter the payload-only parser used after a
trusted authorization-code exchange. A malformed body answers `400`; rejected token, keys or
provider response answers the same `401` as the authorization-code door. Successful bodies,
cookie lines, subject resolution, relay-email flags and authenticated attachment behavior share
that door's response pipeline. A matched signed-out sign-in includes `session` for Bearer use;
an unmatched one includes only `appleTicket` and `expiresAt`.

A verified subject with no email may open its existing `user_identities` binding, but cannot create
an account or bind a new door. Any supplied address must be verified. Normal Apple identity tokens
include the email on subsequent authorizations too; only the name arrives once. See
[Apple's authentication contract](https://developer.apple.com/documentation/signinwithapple/authenticating-users-with-sign-in-with-apple).

`AppleIdentityVerifier` is an injected port. HTTP tests use a fake verifier, and verifier tests use
locally generated RSA keys and a fixed clock; neither requires Apple secrets or an Apple network
response. Production has no fake-verifier environment switch.

### `POST /v1/auth/apple/create` — answer Create account

Request `{ "appleTicket": "<secret>" }`. A live ticket creates an account, binds its Apple door and
mints a session in one transaction. The normal Apple success body carries `created: true`,
`privateEmail`, `user` and `session`, with the session cookie. Redemption serializes by Apple subject;
creation spends every competing ticket for that subject, so their answers are `410 apple-ticket-expired`.
If the verified email gained an account meanwhile, create also answers `410`; repeat Apple sign-in
to open that account. A subject bound elsewhere
meanwhile answers `409 identity-taken` without creating or changing an account.

Missing, unknown, spent and expired tickets all answer `410` with
`{ "error": "Continue with Apple again", "detail": "Apple's sign-in lasts 15 minutes, and this one ran out. Nothing was created.", "code": "apple-ticket-expired" }`.

### `POST /v1/auth/verify-code` with `appleTicket` — answer Use my account

The optional `appleTicket` carries the Apple sign-in into email proof. The order is strict:

1. Check the ticket first. A dead ticket answers the same `410 apple-ticket-expired`, without
   consuming the code or a guess attempt.
2. Check the code. Wrong, expired, used, exhausted and unknown codes keep the one collapsed `410`
   refusal above: "That code didn't work" / "Check the digits, or send a fresh one."
3. Spend a valid code. An existing account at the proven address gains the Apple door and a session;
   the usual code success body gains `appleAttached: true`. `sessionTransport: "bearer"` also returns
   `session`; the session cookie is set either way. Ticket consumption, binding and session creation
   commit together. A subject bound to another account answers `409 identity-taken`, changing neither
   account. No account answers `404 { "error": "No account at this email", "code": "no-account" }`:
   the code is spent, nothing is created, and the ticket stays live for another address or Create account.

`/v1/auth/magic-link` keeps sending to any valid address, regardless of account existence.

### `DELETE /v1/me/sign-in-methods/apple`

Requires the caller's session cookie or Bearer credential. Deletes only the caller's Apple
bindings and answers `204`, or `404` if none exist; signed out answers `401`. The account, email
door, other providers and sessions remain. Removing Apple does not close an account. A removed door that held a
refresh token owes Apple its revoke ([Apple's tokens](#apples-tokens)).

### AI services: `GET /v1/me/ai-services`, `PUT /v1/me/ai-services/{feature}`

The account's answers to the asks before Coach, Talk and Echoes use an AI service
([ai-consent.md](../docs/design/ios/ai-consent.md), "The answers"; `platform/ai_consent/`). Each feature (`coach`,
`talk`, `echoes`) holds an answer, `unasked`, `on` or `off`, and the time it was given, epoch ms, `null` while
unasked. Both doors read the caller as `/v1/me` does, and both answer the account's answers whole, `Cache-Control:
no-store`:

```json
{"coach":{"answer":"unasked","answeredAt":null},"echoes":{"answer":"off","answeredAt":1797000000000},"talk":{"answer":"on","answeredAt":1797000000000}}
```

`PUT` takes `{"answer":"on"|"off","answeredAt":<epoch ms>}` for the feature its path names and answers `200` with the
answers as they stand after it. The last answer given wins: one whose `answeredAt` is no later than the stored one's
changes nothing, and the reply carries what is stored, which the device adopts. An unasked feature takes any answer. An
`answeredAt` more than five minutes ahead of the server's clock counts as given at the server's now, so a device clock
far ahead cannot hold an answer above every later one. The store keeps the same guard under racing writes: a row is
replaced only by a later answer (`ai_consent`, `PgAiConsent`). With journal's service configured, an answer about Echoes
that is stored is owed to it in the same transaction ([RUNNING.md](RUNNING.md) §4, the calls owed to the product
services).

| Refusal | Code | When |
| --- | --- | --- |
| `401` | `unauthenticated` | the request's credentials resolve to no signed-in account (`GET` and `PUT`) |
| `404` | `unknown-feature` | the path names a feature other than `coach`, `talk` or `echoes` |
| `400` | `malformed` | the body is no JSON object; `answer` is not `on` or `off` (`unasked` is no answer a device can give); `answeredAt` is not a whole number above 0 and below 2^53 |
| `503` | `ai-services-unavailable` | `GET` only: the answers could not be read; its `ai.consent.read` line fails and Sentry hears it |

Each refusal carries its sentence under `error`, naming the value it refused, and writes nothing. A `PUT` is the write `ai.consent.answer`: one line
per request, `ok`, `unchanged` for an answer that changed nothing, or the refusal's code, labelled with the feature
and the answer it carried ([OBSERVABILITY.md](OBSERVABILITY.md)).

The backend signs a pass for the feature's background work only while its answer is on: journal's service asks for Echoes'
at the internal listener, and is refused `409` for an account whose Echoes is unasked or off. Coach and Talk run on the
devices, which honour their own answers. An account's erasure
takes its answers (`on delete cascade`).

### `POST /v1/auth/link` — fold this account into the one the link names

Request `{ "token": "<the secret from an emailed URL>" }`, sent **while holding a session**.

| Result | Status | Body |
|---|---|---|
| Linked | `200` | `{ "user": {…}, "session": "<secret>", "linked": true }` + `Set-Cookie` |
| Already the same account | `200` | `{ "user": {…}, "linked": false }` |
| The caller's account holds data | `409` | `{ "error": …, "code": "account-not-empty" }` |
| Expired / used / unknown link | `410` | `{ "error": "That link has expired", "code": "expired" }` |
| No caller | `401` | `{ "error": "sign in to link this account" }` |
| The link's account still being erased | `503` | `{ "error": …, "code": "account-erasing" }` + `Retry-After: 1`; the link stays unspent |
| The fold's fence release moved: it outlasted its 30 s hold, a later link of the caller's account took it over, a release of it was answered, or that account's erasure is owed | `503` | `{ "error": …, "code": "unavailable" }` + `Retry-After: 1`, the error naming which; the link stays unspent |
| A product service gave no answer to the caller's footprint or fence, or was busy or stopping | `503` | `{ "error": "the <service> service did not answer the <footprint\|fence>: <fault>; try again in a moment", "code": "unavailable" }`, or `"the <service> service is busy or stopping and did not answer the <footprint\|fence>; try again in a moment"` for its own `503`, + `Retry-After: 1`; the link stays unspent |

Whether the caller's account holds data is asked twice: before anything is written, and again in the one transaction
that spends the link and folds the account, holding both accounts' rows, so data written in between refuses the fold
`409` too. Only a fold that commits spends the link: a refusal, a failure and a busy answer leave it unspent. The
caller's row is deleted on success, and its session with it — which is why a fresh one comes back in the reply. Its AI
services answers go with the row; the device that held them gives them to the account it joined at sign-in, where that
account is unasked ([AI services](#ai-services-get-v1meai-services-put-v1meai-servicesfeature)).

Also on this surface: `PATCH /v1/me`,
`GET /v1/sessions`, `DELETE /v1/sessions/{id}`, `DELETE /v1/sessions`, and Google's two redirects
`GET /v1/auth/google/start` · `GET /v1/auth/google/callback`.

## Identities — one account, many doors

The Windmill account is an email address: one `users` row, `email citext unique`. Magic link,
Google and Apple all resolve onto it.

Four rules govern every door:

1. **Continue with Apple never makes a second account by surprise.** When Apple finds no account,
   nothing is created until the person answers (the Apple ticket).
2. **Accounts that both hold data never merge.** A door moves to another account only when the
   account it leaves holds nothing (`AccountFootprint::anyData`).
3. **Nothing is said about an address until the person proves it with a code.** No answer reveals
   whether an address has an account to someone who has not read that address's mail.
4. **The email door always exists.** Every account is an email address, so Apple is added beside
   email and can be removed without locking anyone out.

### `user_identities` — the key that outlives an address

```sql
create table if not exists user_identities (
  provider      text not null check (provider in ('google','apple')),
  subject       text not null,
  user_id       uuid not null references users(id) on delete cascade,
  email_at_link text not null default '',   -- what the provider said when we linked; never re-read
  relay         boolean not null default false,
  created_at    timestamptz not null default now(),
  refresh_token_sealed text,                -- Apple's refresh token, sealed; both or neither
  seal_key      text,                       -- the id of the key that sealed it
  primary key (provider, subject)
);
create index if not exists user_identities_user on user_identities (user_id);
```

The provider-issued subject IS the identity; the email is only a hint, consulted once, to find an
account that already exists. `(provider, subject)` is the primary key, so a provider that changes
the address behind an account — an Apple relay rotated, a Google primary email moved — still
resolves to the same user.

Apple's Hide My Email returns `<opaque>@privaterelay.appleid.com`. The name arrives exactly once,
on the first authorization; the email remains in subsequent identity tokens. A subject-only
identity resolves only an already-bound door.

### Apple's tokens

With the Sign in with Apple key (`APPLE_TEAM_ID`, `APPLE_KEY_ID`, `APPLE_PRIVATE_KEY`) and `APPLE_TOKEN_SEAL_KEY` both
set, the server keeps the refresh token Apple grants when it redeems an authorization code, at either Apple door, so it
can revoke it later. It is kept only sealed — AES-256-GCM under the seal key, named by the key's id — in the door's
`user_identities` row, or in an Apple ticket until the ticket is spent, when the ticket drops it; an expired ticket's
goes with the ticket. A sign-in a ticket held may end instead on a door attached to a signed-in account: once the door
is bound, the attach spends every ticket of the subject, and a door that holds no token takes the newest live one's, so
the code that ticket redeemed is never sent to Apple again. A door that holds a token keeps its own, which may be sealed
under a newer key than a ticket's. The bind and the spend are two transactions, the bind first: a refused attach leaves
the tickets live, and a crash between the two leaves the door bound without the ticket's token and the tickets live
until they lapse with theirs. A sign-in that brings a newer token replaces the one kept, which is not revoked:
Apple revokes a whole authorization at once ([TN3194](https://developer.apple.com/documentation/technotes/tn3194-handling-account-deletions-and-revoking-tokens-for-sign-in-with-apple)),
the newer token's included.

Every delete of an Apple door that holds a token — an erasure, `DELETE /v1/me/sign-in-methods/apple` — records the
revoke it owes Apple in `owed_apple_revokes`, through a trigger in the deleting transaction: the sealed token alone,
with no account id. A door moved to another account (the resolution ladder below) keeps its token and owes nothing.
`AppleRevokeSweep` posts the token to Apple's `/auth/revoke` as soon as an erasure commits and every minute after, the
longest owed first, the wait for each doubling from one minute to at most an hour. Apple's 200 and its
`invalid_grant`, a token it holds no authorization for, settle it; any other answer, or none, keeps it owed. The
retention sweep gives up a revoke owed 30 days and deletes its token, whether or not the keys to send it are set. A
revoke never holds up the erasure or the removal that owes it. Since Apple revokes the whole authorization, a revoke
that lands late, after the person removed the door or was erased and then signed in with Apple again, ends the new
authorization too.

An account whose Apple door holds no token — every account that signed in before the server kept them, and every one
while either key is unset — revokes nothing at erasure, and Windmill stays authorized in that person's Apple Account
until they stop it there.

With either key unset the server starts, both Apple doors answer as they do without tokens, no token is kept and
none is revoked; one INFO `apple tokens: kept=no …` line at start says which setting is unset. A key set but malformed —
a team id or key id that is not ten capital letters and digits, a `.p8` that is not an unencrypted PKCS#8 P-256 key,
a seal key that is not 32 bytes, or a team id, key id or key set without the other two — refuses to start. The `.p8`
is read as its file holds it or with its line breaks removed, the form one `.env` line carries. A revoke owed while
the keys were set waits for them, at most 30 days. A token sealed under a seal key since replaced cannot be opened:
its revoke stays owed as `unsealable`, should the old key come back, is reported once rather than hourly, since every
attempt answers alike, and is given up after 30 days.

### The resolution ladder

The subject resolves first. A known `(provider, subject)` opens its bound account regardless of
address or name changes. With no binding, a verified address finds an existing account and binds
the door. Google also creates on an unmatched verified address; Apple returns a ticket instead.
Apple relay addresses follow the same ladder. Unverified addresses never find or create accounts.
A subject-only Apple identity can only open or reuse its existing binding.

**A provider sign-in performed while already signed in attaches to the caller.** A free Apple door
binds to that account; an already-owned door is unchanged. If Apple opens another account whose
`AccountFootprint::anyData` is false, its Apple door moves to the caller and the empty account is
deleted, with all its sessions revoked. The database locks only the two account rows, then rechecks the footprint in the deletion
transaction. Ownership foreign keys and the non-FK writers hold account key-share locks; unrelated
accounts can keep writing. An account with data is untouched
and answers `409 identity-taken`. Sign-in methods retain the original `email_at_link` and relay flag.
Google attachment refuses an identity owned by another account.

### The link door

The legacy `POST /v1/auth/link` endpoint consumes an emailed link while the caller holds a
session. It is independent of the Apple-ticket question. The server resolves the token to user A
and compares it with caller B:

| Case | Outcome |
|---|---|
| A == B | no-op, `200` |
| A != B and **B has no data** | every `user_identities` row of B moves to A, B is deleted, a session for A is returned |
| A != B and B has data | `409 account-not-empty` |

**Merge only while provably empty. Never write a general account merger.**

`AuthService` asks a platform port and never a table:

```cpp
// platform/ports/AccountFootprint.h
struct AccountFootprint {
  virtual ~AccountFootprint() = default;
  virtual bool anyData(const UserId&) = 0;
};
```

`PgAccountFootprint` takes a list of `{table, ownerColumn}` probes over the platform's own tables and runs them as one
`UNION ALL`, and asks every configured product service for its product; both lists are named in `main.cpp`. Identifiers
cannot be bound as parameters, so the constructor validates each against `[a-z_][a-z0-9_]*` and throws — a malformed probe
takes the server down at boot rather than reaching a query.

**A table missing from that probe list, or a product whose service is not configured, reports an account empty that is not,
and the link door then deletes real data.** The list is the review surface, and an empty one is refused at construction.

The probes cover feedback, Windmill One entitlements, the grants its paid periods owe and MCP/OAuth credentials.
`sessions` and `user_identities` are the doors, not an account's data; `magic_links` and
`apple_tickets` are pending credentials without user ownership. `events` and `server_errors` are telemetry,
excluded from emptiness.

With product services configured, an account the probes find empty is asked of each of them too, roadmap first, then gym,
then journal (roadmap-service.md §8.5), and an answer that is no `200` with a boolean `holds` fails the link, never reads
as empty. What follows is said of one service; a link draws one order for all its fences, folds only where every service
fenced, and otherwise owes the release of each at once, whichever of them refused or gave no answer.
Each door that drops an account, the email link and the Apple takeover, asks it twice:
- before it writes anything, unlocked, at `GET …/footprint`, which changes nothing, so a plain refusal fences nothing;
- only where the platform's own probes find it empty, in the transaction that drops the account, with both accounts'
  rows locked, at `POST …/fence` with `{"order":N}` (`ServiceFootprint::fenceUnlessHolding`), which answers as the
  footprint does and, where the account holds nothing there, fences it: the service refuses every push, hello and
  socket of the account until a release of that order or a later one, or the account's erasure.

Ordering is the guarantee. Each link draws one fence order `N` from the platform sequence `roadmap_fence_orders`
(positive, at most 2^53 − 1), and its fence and every attempt at its release carry that `N`; the service keeps the
greatest order it has seen for the account and lets no fence or release below it undo a later one. So a link never
waits for another link's release: a release still on its way lands below the later link's fence and changes nothing.
A fence the service answers `409 fence-superseded` came with an order at or below one it keeps, so it never stood: a
later fence or release of the account reached the service first. The link rolls back, worded from how its release moved
(below); where nobody moved it, the service keeps an order `roadmap_fence_orders` has not reached, which went back
(RUNNING.md, restoring a database): the link fails and the failure is reported.

The fence's release (`DELETE …/fence` with the same `{"order":N}`, the owed kind `release-fence`) is owed before the
fence is asked, in a transaction of its own (`ServiceOwing::fencesAsked`), due 30 s later (`OwedCall::kFenceHoldMs`),
long enough that a healthy link commits first. It takes over whatever release of the account is owed, held by another
link, waiting on a backoff or claimed by a sweep. Its order is drawn once every owing of the account's release before
it has committed, so it is above all of theirs and no two links share one. Where the account's erasure is owed already
nothing is owed: the link asks no fence and ends by the rows it locks. Then one of two endings:
- **The drop commits.** Its transaction owes the account's erasure, which replaces its owed name, its plants and its
  release, and deletes the release at the version it was owed at (`ServiceOwing::accountDropped`). Where that release
  moved before the link held the account's row (`ServiceOwing::releaseMoved`, read before the fence is asked, so a
  link overtaken while it waited on the row asks the service nothing), before the fence stood (it came back superseded,
  `ServiceOwing::fenceSuperseded`) or before the drop committed, the drop rolls back and the door answers `503` with
  nothing changed and its link unspent, worded from how the release moved, read from the account's rows:
  - **the erasure owed** (`ErasureOwed`): the account's final close owed its erasure in place of the release, so its
    rows go once the service erased it;
  - **overtaken by a later link** (`OvertakenByLink`): the row owes a greater order, a later link of the account's,
    which took it over;
  - **the hold outlasted** (`HoldOutlasted`): the row still owes this link's order at a later version, so a sweep
    claimed it after the 30 s hold and its call may have lifted the fence already;
  - **a release answered** (`ReleaseAnswered`): the row is gone, or made again since by an earlier link's ending, with
    no erasure owed, the service having answered a release at this link's order or a later link's.
- **Anything else** — a refusal (the probes or the service holding data), a fence that gave no answer, any failure, a
  rollback above — owes this link's release again, due at once, in a transaction of its own (`ServiceOwing::accountKept`),
  as an upsert that makes the row again where a sweep finished it meanwhile and that leaves a row owing a greater order,
  a later link's, as it is; `owed=now` is logged only where it wrote.

Every owing of an account's release or erasure, and the removal of its release, takes the account's release lock before
it touches the account's owed rows. So it reads what the one before it committed: no release is ever owed beside an owed
erasure, which a release landing first would undo by reopening the fence. And none holds a row that another holds the
lock to reach, so a fold and a later link of its account never deadlock. A link that finds the erasure owed when it owes its release answers by the rows it locks: `401` "sign in to link
this account" where an earlier link folded its account, `409` `identity-taken` where an earlier takeover moved the
Apple ID, and `503` "… is being erased" while a final close's erasure is owed. An erasure the service answers before
the link holds those rows leaves none, so the link answers `401` and the takeover `409` then too. Were the row to
outlast that answer, the link still answers `503` "… is being erased": it holds no release to drop the account in place
of, and its retry owes one.

A footprint or fence that gave no answer at all (a timeout, no connection) answers `503 unavailable` worded from the
door and the fault, with Retry-After 1 s, and is no unexpected failure; any other answer that is no footprint fails the
link as an internal error and is reported.

A link that deletes the account owes each service its erasure and the revocation of every credential it held, in the
deleting transaction. With no product service configured, nothing is asked and nothing is owed.

Apple POST doors and verify-code with an Apple ticket require the `application/json` media-type essence. Requests
carrying cookies must supply an Origin from the same allowlist used for credentialed CORS;
any supplied untrusted Origin is refused before authentication or writes. Cookie-authenticated
Apple removal also requires JSON; native Bearer removal needs no body or Content-Type.
Native requests without cookies or Origin remain allowed.
Matched Apple sign-in binds, revives and inserts its session in one transaction, after minting
its session secret; an insert failure rolls back the binding and revival.

### Native surface notes

- A session is sent as the `wm_session` cookie or as `Authorization: Bearer <session-secret>`, and
  `AuthService` keys every session by its token's digest, whichever carried it. The iOS
  client keeps each account's secret in the Keychain (`KeychainTokenStore`).
- Every door that reads a session, every one that admits an AI principal among them, reads credentials as sent
  (`docs/foundation/engine.md` §9.1), from every header line the request was received with: the patched Drogon's
  `HttpRequest::headerOccurrences()` (`third_party/drogon`), read by `SentCredentials::fromOccurrences`
  (`platform/domain/Credentials.h`) and resolved by `SentCaller` (`Caller.cpp`). Every
  `Authorization` line and every `wm_session` piece of every `Cookie` line is a credential, a bare one
  included; header names fold ASCII case only, and only space and tab are trimmed. Each token is held
  as its digest from the parse on, so the session a request is served through is a digest, never a
  secret. They resolve only as at most one `Authorization: Bearer <token>` (the scheme in any case) and
  at most one `wm_session=<token>` (the token verbatim), each held by a live session, naming one
  account. A door that serves an account alone answers anything else `401`. A JSON door that serves
  anonymous callers too (Apple sign-in, feedback, events) serves one credential no live session holds as anonymous, as a
  browser sends once its session is revoked or expires, and answers every other credential that fails
  `401 unauthenticated`. `GET /v1/me` and the AI doors refuse a lapsed credential too, and
  serve no request that sends a credential as anonymous. Logout ends the session of every token it is
  sent (`POST /v1/auth/logout`).
- Each token's session is looked up with nothing written. A request served as an account rolls
  forward, and heals the user agent of, the one session it is served through; a request whose
  credentials fail writes no session. A session keeps no address a request came from.
- The Android app signs in by code: mint with `door: "app"`, post the typed digits to
  `/v1/auth/verify-code`, capture the session from `Set-Cookie`. A pasted magic link still works through `/v1/auth/verify`
  (sign-in) or `/v1/auth/link` (the merge above).
- The iOS client uses the same `door: "app"` mint, adds `sessionTransport: "bearer"` to
  `/v1/auth/verify-code` or `/v1/auth/verify`, and captures `session` from the response body.
- App Store guideline 5.1.1(v) requires in-app account deletion wherever Sign in with Apple ships;
  settings has close-with-grace.

## The link URL

`AuthService` builds `${WINDMILL_APP_URL}/#/auth?token=<secret>`. The token lives in the URL
**fragment**, so it never reaches server logs — the SPA reads `location.hash` and POSTs it to
`/v1/auth/verify`.

## Frontend integration

- Call every auth endpoint with `credentials: 'include'`. The server grants credentialed CORS only to
  allow-listed origins — the app's own origin (`WINDMILL_APP_URL`) plus any in
  `WINDMILL_ALLOWED_ORIGINS`. Any other origin gets no `Allow-Origin`; the Apple mutation and code doors also enforce
  Origin and JSON at the handler boundary.
- In production the cookie's `Domain` is the registrable domain (`WINDMILL_COOKIE_DOMAIN`), so `app`
  and `api.app` share it. On `https` origins the cookie is `Secure`.
- The cookie's scopes (engine.md §9.1 Session cookie scopes) are host-only, the configured `Domain`
  (`WINDMILL_COOKIE_DOMAIN`), and every `Domain` the deployment set it in before
  (`WINDMILL_COOKIE_RETIRED_DOMAINS`). `SessionCookieScopes` (`platform/domain/Auth.h`) names each once,
  whatever its case or leading dot. A response that sets `wm_session` writes the live cookie in the
  configured scope first, then expires it in every other scope; a response that clears it expires it
  in every scope. A variant left in another scope would ride beside the live cookie, and two session
  cookies serve no account at any door; this way it never outlives the next sign-in or sign-out, which
  clears the cookie whatever the request sends.
- The live cookie is written first because the Android app lifts the first `wm_session` a response
  sets. Where the `Domain` equals the host that answers sign-in, as in production (`windmill.works`),
  every client must keep a host-only and a `Domain` cookie apart, as Chrome does for a host under a
  registrable domain, read the first `wm_session` of a response, as the Android app does, or keep no
  cookie, as the iOS sync engine's transport does, which sends its token as `Authorization: Bearer`. A
  store that took the two as one cookie would lose the live one to the expiry after it.
- A host with no registrable domain configures no `Domain`: at `localhost` Chrome files
  `Domain=localhost` as host-only, so the expiry after the live cookie removes it. The server refuses
  to start (`refusing to start: …`) with a `Domain`, current or retired, that is an IP address (an IPv6
  literal, or a name whose last label is a decimal or `0x` number), a single label, a name whose last
  label is `localhost`, or not a host name of letters, digits, `-` and `.` with at most one leading
  dot, each read with space and tab trimmed around it. Local runs keep the cookie host-only.

## Operator env

| Var | Purpose | Default |
|---|---|---|
| `RESEND_API_KEY` | Resend key; without it, sends are refused → `502` | — |
| `RESEND_FROM` | Verified sender, on a domain verified in Resend. Never Resend's shared `onboarding@resend.dev` outside a scratch box: Resend accepts it only for the account owner and rejects every other recipient `422`, so sign-up breaks for everyone except the person testing it. The deploy guards it | — |
| `RESEND_BASE_URL` | Provider origin override for isolated integration fixtures, as `tools/local-stack` plays the provider; use a local origin and dummy key, never hosted credentials | `https://api.resend.com` |
| `WINDMILL_APP_URL` | The app's public origin: the base of the magic-link URL and of every other link the server hands out; always a trusted CORS origin | `http://localhost:5173`, the port the web dev server is pinned to (compose: `https://${DOMAIN_APP}`) |
| `WINDMILL_COOKIE_DOMAIN` | Cookie `Domain`; empty = host-only. Every sign-in and sign-out also expires the cookie in each other scope: host-only, and each retired `Domain`. A `Domain` the server refuses (Frontend integration) stops it at startup | compose: `${DOMAIN_APP}` |
| `WINDMILL_COOKIE_RETIRED_DOMAINS` | Every `Domain` the deployment set the session cookie in before the current one, comma-separated. Add the old one here whenever `WINDMILL_COOKIE_DOMAIN` changes | compose: `${WINDMILL_COOKIE_RETIRED_DOMAINS:-}`, from the GitHub variable of the same name; empty |
| `WINDMILL_ALLOWED_ORIGINS` | Extra credentialed-CORS origins beside the app's own, comma-separated | — |
| `ROADMAP_PLATFORM_SECRET` · `GYM_PLATFORM_SECRET` · `JOURNAL_PLATFORM_SECRET` | The bearer each product service presents to the internal listener's doors ([RUNNING.md](RUNNING.md) §4); any one set opens that listener, and each opens its own service's doors alone. No whitespace or control characters, and no two of these and the three below equal; no minimum length, so generate each as `openssl rand -hex 32` | — (listener off) |
| `GYM_INTERNAL_URL` · `GYM_INTERNAL_SECRET`, `JOURNAL_INTERNAL_URL` · `JOURNAL_INTERNAL_SECRET` | The same as roadmap's two below, for gym's and journal's services, under the same rules: names, renames, erasures, revocations and fences are asked of and owed to each, and journal is owed each answer about Echoes too. Production sets each with its service | — (nothing owed to them) |
| `ROADMAP_INTERNAL_URL` · `ROADMAP_INTERNAL_SECRET` | The roadmap service's internal listener, an http(s) origin, and the bearer its doors take ([RUNNING.md](RUNNING.md) §4, the calls owed to it). Both set, every session, key and grant that ends is marked and its revocation owed to the service, an account's name, rename and final erasure are owed to it, so is the plant of a fork a sign-in followed, a sign-up's fork is described by it, and a link asks it for the account's footprint. Production sets them to the service on `internal-doors`. One without the other, a URL that is no origin, or a secret with whitespace or a control character refuses to start | — (nothing owed; credentials go at once) |
| `WINDMILL_INTERNAL_ADDRESS` | Where the internal listener listens: a host and a port, an IPv6 host in brackets, never `PORT`'s. The host is resolved once at start, the first IPv4 address taken; production sets `server-internal:8081`, the server's alias on `internal-doors`. Set without any service's secret, malformed or unresolvable, it refuses to start | `127.0.0.1:8081` |
| `WINDMILL_REVIEWER_EMAIL` · `WINDMILL_REVIEWER_CODE` | The address a store's reviewer signs in with and the six digits that always open it ([The reviewer's account](#the-reviewers-account)). One alone, a malformed one or an owner's address refuses to start | — (no such account) |
| `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` | Google sign-in; unset → the routes bounce to the app | — |
| `APPLE_CLIENT_ID` | The bundle identifier Sign in with Apple is issued for | — |
| `APPLE_NATIVE_ENABLED` | Mount the native Apple identity-token door when exactly `1` and `APPLE_CLIENT_ID` is configured | off |
| `APPLE_TEAM_ID` · `APPLE_KEY_ID` | The team, and the id of the Sign-in-with-Apple key | — |
| `APPLE_PRIVATE_KEY` | The `.p8` key's PEM contents, as is or with its line breaks removed, used to sign each ES256 client secret | — |
| `APPLE_TOKEN_SEAL_KEY` | 32 random bytes as unpadded base64url, the key Apple's refresh tokens are sealed under ([Apple's tokens](#apples-tokens)) | — |

The authorization-code door stays dark until all four Apple inputs land: `configured()` is false
and `/v1/auth/apple` answers `404`. A team id, key id or key set without the other two, or any of them malformed,
refuses to start. The client secret is minted per call to Apple, an exchange or a revoke (ES256, one-hour life),
rather than stored. The native identity-token door needs the bundle identifier and explicit enable
flag, plus outbound HTTPS to Apple's key endpoint; it does not need a team key or client secret.

### Apple sign-in activation

Compose defaults the native enable flag to `0` and the bundle identifier to empty.
[deploy.yml](../.github/workflows/deploy.yml) passes both from the repository variables
`APPLE_NATIVE_ENABLED` and `APPLE_CLIENT_ID`, which mount the native identity-token door wherever
both are set. It passes the team id, key id, private key and seal key from the repository secrets `APPLE_TEAM_ID`,
`APPLE_KEY_ID`, `APPLE_PRIVATE_KEY` and `APPLE_TOKEN_SEAL_KEY`, the key written on one line, which the server reads
as it reads the PEM. With all four set, the authorization-code door is mounted and Apple's tokens are kept sealed
and revoked ([Apple's tokens](#apples-tokens)). The render refuses the key's three set in part, or a seal that is
not 32 bytes as unpadded base64url, before anything reaches the host.

Native identity-token activation requires the Apple Developer app identifier for the app's actual
bundle id, the team's signing configuration and `com.apple.developer.applesignin` entitlement.
Set `APPLE_CLIENT_ID` to that identifier and `APPLE_NATIVE_ENABLED` to `1`. The phone sends the authorization
code beside the identity token from the build that carries it; an older build's sign-in keeps no Apple token, and
its door is deleted with nothing owed to Apple. Keep `APPLE_TOKEN_SEAL_KEY` stable: a new seal leaves every token
kept and every revoke still owed unsealable.

Verify first authorization, an existing account and a relay-email account from a signed app.
Unsigned simulator launches and unit tests cannot verify Apple's flow. Identity resolution and
account linking use the rules above.

## MCP OAuth consent

`/oauth/authorize` validates the request and redirects to the web `/#/oauth/authorize` route. A client that never registered,
or a `redirect_uri` its client did not, is not sent back anywhere: the route is given `error=invalid_client` or
`error=invalid_redirect_uri` and nothing of the request, and shows a card whose one way on is Windmill.
[OAuthConsent.jsx](../web/src/shell/auth/OAuthConsent.jsx) requires a session, reads the registered client
from `/v1/oauth/client`, checks the redirect against its registered URIs, a loopback one on any port,
and offers a switch for each product
the scope reaches, Roadmap and Gym where it names none, all on. The title names the tool by where the answer
goes: Claude or ChatGPT only for their own callbacks, "a tool on this computer" for loopback, otherwise the
redirect's host. The name a client registered is never shown there: anyone can register any name. It posts the
unchanged `client_id`, `redirect_uri`, `code_challenge`, `resource` and `state`, plus `approve`, to
`/v1/oauth/decision` and follows its returned `redirect`. The `scope` it posts is always written out: the
`<product>:<level>` words of the products left on, never one the client did not ask for where it asked for
some. A lapsed session returns to sign-in; an invalid request requires restarting from the MCP client.

The server revalidates the redirect and owns codes, PKCE and tokens. The screen handles no token or
code exchange. A token is bound to the one MCP resource there is, `<WINDMILL_API_URL>/mcp`
([agents-gateway.md](../docs/foundation/agents-gateway.md) D-8). A request may name that URI, its bare origin or nothing:
`/oauth/authorize`, `/v1/oauth/decision` and `/oauth/token` refuse any other `resource` with `invalid_target` (RFC 8707 §2).
Of the `scope` a request names, it is granted the words that are scopes of that day, and one that names none is granted every
one of them, written out; the token's answer says which. Where nothing named is a scope, `/oauth/authorize` sends the client
`invalid_scope` (RFC 6749 §4.1.2.1) before anybody is asked, and `/v1/oauth/decision` refuses it the same. A refresh token
that would open nothing, bound to another resource or sharing no scope with its grant, is refused with `invalid_grant`, so the
client signs in again. What a credential grants is in [AUTHZ.md](AUTHZ.md).

## The Resend templates

`ResendEmailSender` calls `POST /emails` at `RESEND_BASE_URL` (default `https://api.resend.com`)
with a stored template id —
`magic-link` (`template.variables.magic_link`), `magic-link-fork` (plus `tree_title` / `tree_meta`),
or `magic-code` (`template.variables.sign_in_code`). It sends `from`, which takes precedence over
the template's default, and **omits `subject`** so the template owns it.

**Each template must define its own subject.** With the payload omitting it, a template with no
default subject makes the send fail and the endpoint returns its generic `502` refusal. Provider
response bodies are not read or logged.

**Operator step, not doable from this repo: the `magic-code` template must exist in the Resend
dashboard before any app release ships the code door.** A missing template makes every `door:"app"`
send fail into the 502 brick; a template pasted without the `{{{sign_in_code}}}` variable renders a
mail with an empty slot and no local test fails. Paste-source: `web/emails/magic-code.html` / `.txt`.

Any non-2xx response (or a network error) refuses delivery, which the endpoint surfaces as the `502`.

## Lifetimes (`domain/Auth.h`, one source of truth)

Link 15 min · single-use · 9 per email per 10 min · session 90 days, rolling. The 6-digit code lives
ON its link's row and inherits all of it, plus its own bound: 5 attempts, then the row is dead.
