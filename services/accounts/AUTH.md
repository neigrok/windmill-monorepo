# Auth

How a person signs in, and every public door of the account: what each takes and what it answers. Windmill has no passwords.
An account is an email address, opened by a mailed link or code, by Apple or by Google, and a sign-in makes a session that
lasts 90 days from its last use.

What each credential opens is in [AUTHZ.md](AUTHZ.md), how the service is made in [ARCHITECTURE.md](ARCHITECTURE.md), its
settings and how to run it in [RUNBOOK.md](RUNBOOK.md).

## Every door

Requests and answers are JSON. A field that is missing, a field of another type and a body that is no JSON object are the
same to a door: the field was not sent.

**Refusals** carry `{ "error", "detail"?, "code"? }`. `error` and `detail` are sentences written for the person, and clients
show them as they are; `code` is for the program. The OAuth doors answer `{ "error": <code>, "error_description"? }` instead.
Any door can also answer:

| Status | `code` | When |
|---|---|---|
| `429` | `rate_limited` | More than 25 requests a second from one address, past a burst of 50, or past a door's own limit |
| `503` | `busy` | The database is away, or the same rows kept moving. Send it again shortly |
| `500` | `internal` | The service failed, and the failure is reported |
| `503` | `account-erasing` | A sign-in at an address whose closed account is still being erased, with `Retry-After: 1`. The link, code or ticket it came with stays unspent, so the same request works once the erasure is done |

**The session** is sent as the `wm_session` cookie or as `Authorization: Bearer <secret>`. A request may carry one of each:
both must be live and of one account, and the cookie's is the one served. Two of a kind, a malformed one or two accounts
serve nobody. `events`, `feedback`, `apple` and `apple/native` also take people who are not signed in: there a single
credential whose session has ended counts as none, and any other that fails is `401 unauthenticated`. Every other door of an
account answers `401`. Being used rolls a session forward, written at most once a minute. The request's user agent is kept
with the session; its address is not.

**Pages.** The doors that a page of another site must not reach with a person's cookie are the Apple doors, `google/nonce`,
`google/native`, removing either one, the three of a restore key, `verify-code` with an Apple ticket, `oauth/decision` and
`ai/passes`. There a request with a cookie or an `Origin` must come from a listed origin, else `403 untrusted-origin`. Those
that take a body also ask for `Content-Type: application/json`, else `415 unsupported-media-type`. An app that sends neither
a cookie nor an `Origin` is let through.

## Signing in by mail

### `POST /v1/auth/magic-link`

`{ "email", "forkOf"?, "door"? }`. With `"door": "app"` the mail holds a 6-digit code for an app to ask for; otherwise it
holds a link. One request makes both, and either spends both. `forkOf` is the id of a public roadmap, at most 64 bytes,
dropped if longer: whoever completes the sign-in gets a copy of it.

| Result | Status | Body |
|---|---|---|
| Mail sent, whether or not the address has an account | `200` | `{ "status": "sent" }` |
| Address unfinished | `400` | code `invalid_email`, "That address looks unfinished — check the ending." |
| 9 unspent mails to the address in the last 10 minutes, or the door's limit | `429` | code `rate_limited`, "That's a few links in a row. Check your spam folder first — or try again in 10 minutes." |
| The mail service did not take it | `502` | code `unreachable`, "Can't reach windmill.works", detail "Nothing you've written is lost." |

The door takes one request in 20 s from an address, past a burst of 30, and one in 2 s from everyone together, past a burst
of 60. The link is `<WINDMILL_APP_URL>/#/auth?token=<secret>`: the secret is in the fragment, which a browser sends to no
server.

### `POST /v1/auth/verify`

`{ "token", "sessionTransport"? }` completes a link.

| Result | Status | Body |
|---|---|---|
| Signed in | `200` | `{ "user": { "id", "email", "name" }, "session"?, "forkedTree"? }` and the session cookie |
| No token | `400` | code `bad_request`, "Missing token" |
| Expired, used or unknown | `410` | code `expired`, "That link has expired", detail "Links work once and last 15 minutes." |

The first sign-in at an address makes its account, and one at a closing account opens it again. `session`, the cookie's own
secret, is in the body only when `sessionTransport` is `"bearer"`: a client that keeps no cookies stores it and sends it as a
bearer.

`forkedTree` is the id of the copied roadmap. The copy is owed to the roadmap service in the transaction that signs the
person in, and the request waits 5 s for it. A copy not made by then, or one that cannot be made, leaves the field out, and a
late one arrives by sync.

### `POST /v1/auth/verify-code`

`{ "email", "code", "sessionTransport"?, "appleTicket"? }` completes a code. The answer is that of `verify`.

| Result | Status | Body |
|---|---|---|
| No email or no code | `400` | code `bad_request`, "Missing code" |
| Wrong, late, used, out of tries, or an address nothing was sent to | `410` | code `expired`, "That code didn't work", detail "Check the digits, or send a fresh one." |
| More than one request in 6 s from an address, past a burst of 10 | `429` | code `rate_limited`, "rate limited" |

The code tried is that of the newest mail to the address that still takes one. Each mail's code takes 5 tries; its link works
on after them. All refusals of a code read alike, so nobody learns here which addresses have accounts.

With `appleTicket` the code proves whose account an Apple sign-in belongs to ("Use my account"):

1. The ticket is judged first. A dead one is `410 apple-ticket-expired` and costs the code no try.
2. Then the code, with the refusals above.
3. An account at the address gets the Apple door and a session in one transaction, and the answer gains
   `"appleAttached": true`. No account there is `404 no-account`, "No account at this email". An Apple ID that meanwhile
   opens another account is `409 identity-taken`. Both spend the code and leave the ticket live.

### The reviewer's account

A store's reviewer has no inbox of ours to read. `WINDMILL_REVIEWER_EMAIL` names one address whose code is always
`WINDMILL_REVIEWER_CODE`: a request there mails nothing, answers `sent` and sets that code. All else is as for any address,
the 15 minutes, the single use, the 5 tries and the 9 requests included, so a stranger who knew the address could try 45
codes in ten minutes.

The account holds invented data alone, and the service does not start with an owner's address there. The address and the code
are secrets, written nowhere in this repository. `tools/reviewer-account/set-up.sh` draws them, deploys with them and fills
the account. Unset both once no review needs them.

## Signing in with Apple

Three doors take what Apple gives, and answer alike:

| Result | Status | Body |
|---|---|---|
| Signed in | `200` | `{ "user", "session", "created": bool, "privateEmail": bool }` and the session cookie |
| Nobody signed in, and no account has this Apple ID or its address | `200` | `{ "appleTicket", "expiresAt" }`, with no session |
| Somebody signed in, and the door is now theirs | `200` | `{ "user", "attached": true }` |
| That Apple ID already opens another account | `409` | code `identity-taken` |
| Apple refused, did not answer in 3 s, or proved nobody usable | `401` | "apple sign-in could not be completed" |
| The door is not set up | `404` | "apple sign-in is not configured" |

A ticket makes nothing and opens nothing: its person says whether they have an account already. It lasts 15 minutes and works
once.

- **`POST /v1/auth/apple`** `{ "authorizationCode", "name"? }` redeems Apple's code. It needs `APPLE_CLIENT_ID` and the Apple
  key. Without a code it is `400`.
- **`POST /v1/auth/apple/native`** `{ "identityToken", "nonce", "authorizationCode"?, "name"? }` checks the token an app was
  given: Apple's RS256 signature, the issuer, the app, the times and the nonce. It needs `APPLE_NATIVE_ENABLED=1` and
  `APPLE_CLIENT_ID`. The app draws a random nonce, gives Apple its lowercase SHA-256 hex and sends the nonce itself here. A
  token over 16384 bytes or a nonce over 256, or either missing, is `400`. The authorization code only serves to keep Apple's
  refresh token ([below](#apples-tokens)) and is never a reason to refuse.
- **`POST /v1/auth/apple/browser`** finishes a sign-in on Apple's own page, for the Android app. The walk there and back is
  in [ARCHITECTURE.md](ARCHITECTURE.md#apple-in-a-browser).

Apple gives the person's name once, at their first authorization, so an app sends it then or never. It names a new account
and never renames one.

### `POST /v1/auth/apple/create`

`{ "appleTicket" }` answers "Create account": the account, its Apple door and a session are made in one transaction, and the
answer is that of a sign-in, with `created: true`. A ticket that is missing, unknown, spent or late, or whose address has
gained an account meanwhile, is `410 apple-ticket-expired`: "Continue with Apple again", detail "Apple's sign-in lasts 15
minutes, and this one ran out. Nothing was created." An Apple ID that has gained an account is `409 identity-taken`.

### `DELETE /v1/me/sign-in-methods/apple`

Removes the caller's Apple door: `204`, `404` if there is none, `401` signed out. The account, its sessions and its other
doors stay.

## Signing in with Google

- **In a browser**, `GET /v1/auth/google/start` goes on to Google, and Google comes back to `GET /v1/auth/google/callback`,
  which ends at `/#/` signed in, at `/?signin=google_failed`, or at `/?signin=account-erasing`. The state is in the cookie
  `wm_oauth_state` for 10 minutes. Without `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`, `start` goes straight to `/#/`.
- **On a phone**, `POST /v1/auth/google/nonce` gives `201 { "nonce", "expiresAt" }`, good for 15 minutes and one sign-in. The
  app hands it to Google and sends what Google signs to `POST /v1/auth/google/native` `{ "identityToken" }`. The answers are
  those of Apple's doors, but never a ticket: an unknown verified address gets an account at once. Refusals are `400` for no
  token, `401 google-failed`, `410 google-nonce-expired` ("Continue with Google again"), `409 identity-taken`, and `404` when
  not set up.
- **`DELETE /v1/me/sign-in-methods/google`** answers as Apple's does.

## On a person's next phone

An Android phone that is set up from another gets the app's records, but no session: a phone's session never leaves it. What
does come along is a **restore key**, a WebAuthn key that Google Play services make for our app and carry over
([Restore Credentials](https://developer.android.com/identity/sign-in/restore-credentials)). The service keeps its public
half with the session that was signed in when it was made.

- **`PUT /v1/me/restore-key`** `{ "answer" }` keeps the key a phone has just made: `204`, also when it is sent again. `answer`
  is the registration that Google's services gave, as they wrote it. A session keeps one key, the last: each that they make has
  an id of its own, so the one before opens nothing from then on. It is
  `400 restore-key-unfit` if the key is not for this app by one of its certificates, not for `windmill.works`, not of P-256, or
  kept by another session, and `401` signed out.
- **`POST /v1/auth/restore/challenge`** gives `201 { "challenge", "expiresAt" }`, good for 15 minutes and one sign-in.
- **`POST /v1/auth/restore`** `{ "answer" }` takes that challenge signed by the key, and signs the phone in with a session of
  its own: `200 { "user", "session" }` and the session cookie, like `verify`. A challenge that is spent, late or not ours is
  `410 restore-challenge-expired`. Everything else that opens nothing is `401 restore-key-refused`, whatever the reason, and
  leaves the challenge unspent.

**The key hangs on its session.** Signing out, ending that device from another, the 90 days and closing the account each end
the key at once, with nothing done to it. Nor does it open a closing account again, as a sign-in by a person's own hand does:
a phone brings the key by itself while it is set up.

**A made key is taken without a challenge of ours.** Google's guide asks for one, but nobody signs that answer, so a challenge
in it would prove nothing. What says whose key it is, is the session it comes with.

**Trying without end** costs an address its turn: the two open doors together take one request in 6 s from it, past a burst
of 10, else `429 rate_limited`. There is no code to guess, only a signature.

All three are `404` until `ANDROID_APP_CERTIFICATES` is set. The domain's `assetlinks.json` plays no part.

## Identities

One account can have several doors: its email always, and one or more of Apple's and Google's. Four rules hold for each:

1. **The provider's own id for the person is the key**, not the address. `(provider, subject)` opens the account it was bound
   to, whatever became of the name or address since. Only an unknown one is looked up by address, and only by an address the
   provider verified.
2. **Continue with Apple never makes a second account by surprise.** It leaves a ticket, since Apple may give a relay address
   nobody knows. Google, which gives the real address, makes the account.
3. **Accounts never merge.** A door that opens one account opens no other until its account removes it or is erased. A
   sign-in with a provider while signed in gives the door to the caller's account, or is `409 identity-taken`.
4. **The email door cannot be removed**, so taking away another locks nobody out.

An identity with no address can open the door it has, and cannot make one. `GET /v1/me` lists the doors with the address and
relay flag the provider gave when each was bound.

### Apple's tokens

Apple asks that deleting an account revokes its authorization, and only a refresh token can do that. With the Apple key
(`APPLE_TEAM_ID`, `APPLE_KEY_ID`, `APPLE_PRIVATE_KEY`) and `APPLE_TOKEN_SEAL_KEY` set, the service keeps the refresh token
Apple gives for an authorization code:

- **Where:** sealed with AES-256-GCM, beside the door it came for, or beside the ticket until that is spent. The app and the
  browser are different identifiers at Apple, so a door keeps one token for each, the newest.
- **When it is revoked:** whenever the door goes, by removal or by erasure. The delete itself writes the revoke that is owed,
  the sealed token with no account beside it. The service asks Apple within ten seconds, then after one minute and twice as
  long each time, an hour at most.
- **When it is over:** Apple answers `200` or `invalid_grant`, or 30 days pass.

Apple revokes the whole authorization, not one token
([TN3194](https://developer.apple.com/documentation/technotes/tn3194-handling-account-deletions-and-revoking-tokens-for-sign-in-with-apple)),
so a late revoke also ends an authorization the person has given since. A door that holds no token owes nothing: Windmill
then stays in that person's Apple Account until they remove it there. Keep the seal key as it is: a token sealed under
another cannot be opened, so it is never revoked.

## The account

### `GET /v1/me`

```json
{ "user": { "id": "…", "email": "john@example.com", "name": "John Doe" },
  "signInMethods": [{ "kind": "email", "email": "john@example.com" },
                    { "kind": "apple", "email": "…@privaterelay.appleid.com", "relay": true }],
  "session": "…", "roadmapReplica": "rp_…", "gymReplica": null, "journalReplica": null }
```

`401 {}` when nobody is signed in. `session` is the id that `DELETE /v1/sessions/{id}` takes. Each `…Replica` is the copy
this session last pushed that product from, null before its first push. A browser compares it with what its own store holds,
to see that the store was cleared ([web-device-parity.md](../../docs/foundation/web-device-parity.md) §7).

### `PATCH /v1/me`

`{ "name" }` renames the account and answers `200 { "user" }`. A blank name, one over 80 bytes, or one with control or
text-direction characters is `400`. The new name is owed to the three product services.

### `DELETE /v1/me`

`{ "account": "<the id shown in the confirmation>" }` closes that account.

| Result | Status | Body |
|---|---|---|
| Closed, or closing already | `200` | `{ "closesMs", "closingOn": "2027-01-29T12:00:00Z" }`, and the session cookie is cleared |
| No account named | `400` | code `malformed` |
| Signed in to another account | `409` | code `account-mismatch` |
| Signed out, and the account is open, unknown or erased | `401` | "sign in to close your account" |

It is safe to send again. The close ends the session that asked for it, so a request repeated because its answer was lost
arrives signed out: an account that is closing is answered as the first time, whoever asks, with the same instant.

The close ends every session, agent's key and connected tool in the same transaction. **Until `closesMs`, 30 days on, any
sign-in opens the account again** with all it held, but none of those come back. After it the close is final: the account is
erased here and at the three product services, and its address is free for a new one.
[ARCHITECTURE.md](ARCHITECTURE.md#the-end-of-an-account) says how.

Three things outlast the erasure: which account an AI installation belongs to, by the account's id alone, so a closed account
buys no second free allowance; the word owed to the subscriptions service until it is taken; and the revoke owed to Apple.
What was already sent to Amplitude, Sentry and Resend, and what is in database backups, stays until its own retention ends.

### Sessions

| Door | Does | Answers |
|---|---|---|
| `GET /v1/sessions` | Lists the devices signed in | `{ "sessions": [{ "id", "userAgent", "lastSeenMs", "createdMs", "current" }] }` |
| `DELETE /v1/sessions/{id}` | Ends one | `204`, also for one that is gone; `404` for another account's; `401` when nobody is signed in and it is live |
| `DELETE /v1/sessions` | Ends all but the caller's | `204` |
| `POST /v1/auth/logout` | Ends the session of every token sent and clears the cookie | `204`, whatever was sent |

An ended session serves nobody from that moment. The product services are told, and its row goes when all three have heard.

### AI services

`GET /v1/me/ai-services` tells what the person answered when asked whether Coach, Talk and Echoes may use an AI service, and
`PUT /v1/me/ai-services/{feature}` takes an answer ([ai-consent.md](../../docs/design/ios/ai-consent.md)). Both answer all
three:

```json
{ "coach": { "answer": "unasked", "answeredAt": null },
  "talk": { "answer": "on", "answeredAt": 1797000000000 },
  "echoes": { "answer": "off", "answeredAt": 1797000000000 } }
```

`PUT` takes `{ "answer": "on" | "off", "answeredAt": <epoch ms> }`. The answer given last stands, not the one sent last: an
earlier or equal `answeredAt` changes nothing, and the device adopts what comes back. One more than five minutes ahead of the
service's clock counts as given now. Refusals: `401 unauthenticated`, `404 unknown-feature`, `400 malformed`.

Coach and Talk run on the device, which keeps to its own answer. Echoes are written on the server, so the journal service is
told each answer about them and is given a pass only while the answer is `on`.

## Agents

A person lets an agent in with a key they make, or by OAuth 2.1 from the agent itself. Both open the one MCP resource,
`<WINDMILL_API_URL>/mcp`, and nothing here. How the parts hold together is in [ARCHITECTURE.md](ARCHITECTURE.md#agents).

**Keys.** `POST /v1/mcp-keys` `{ "name" }` answers `201 { "id", "name", "token", "createdMs" }`, and the token is shown this
once. The name is cut to 60 bytes, and a blank one is "MCP key". `GET /v1/mcp-keys` lists
`{ "id", "name", "createdMs", "lastUsedMs" }`, and `DELETE /v1/mcp-keys/{id}` ends one, `404` when the caller has no such
key.

**OAuth.** The agent finds the doors at `/.well-known/oauth-authorization-server` or `/.well-known/openid-configuration`,
each also with `/mcp` after it.

| Door | Takes | Answers |
|---|---|---|
| `POST /oauth/register` | `redirect_uris`, `client_name` | `201` with a `client_id`. One to five redirects, each `https` or `http` on loopback, at most 512 bytes and without a fragment, else `400 invalid_redirect_uri`. `503` while 10000 programs registered within the hour wait for a person's yes |
| `GET /oauth/authorize` | The usual parameters, PKCE `S256` | `302` to the site's consent page, or back to the agent with an `error` |
| `GET /v1/oauth/client?client_id=` | | The program's registered name and redirects, for the consent page; `404 invalid_client` |
| `POST /v1/oauth/decision` | `client_id`, `redirect_uri`, `code_challenge`, `resource`, `scope`, `state`, `approve` | `{ "redirect" }` to follow; `401 login_required` when nobody is signed in |
| `POST /oauth/token` | A form, `authorization_code` or `refresh_token` | `{ "access_token", "token_type", "expires_in", "refresh_token", "scope" }`, or `400` with `invalid_grant`, `invalid_target` or `unsupported_grant_type` |
| `GET /v1/oauth/grants` | | `{ "grants": [{ "clientId", "name", "grantedMs", "lastUsedMs", "scope", "products" }] }`, the connected tools |
| `DELETE /v1/oauth/grants/{client}` | | `204`; the connection and all its tokens end |

- **Who asks is proven first.** An unknown client, or a redirect it did not register, is sent nowhere: the consent page shows
  `error=invalid_client` or `error=invalid_redirect_uri`. A loopback redirect may differ in its port.
- **The resource** is `<WINDMILL_API_URL>/mcp`. A request may name it, its bare origin or nothing; any other is
  `invalid_target`.
- **The scope** is words of `roadmap:` or `gym:` with `read`, `write` or `delete`, and none includes another. A request that
  names none is given all there are that day. Unknown words are left out, and if none is known it is `invalid_scope`. The
  token's answer says what was given.
- **The consent page**, [OAuthConsent.jsx](../../web/src/shell/auth/OAuthConsent.jsx), names the tool by where the answer
  goes, never by the name it registered, since anyone can register any name. It offers a switch for each product and always
  sends the scope written out.

## The other public doors

| Door | Described in |
|---|---|
| `GET /v1/subscription`, `POST /v1/subscription/app-store/claims` | [subscriptions.md](../../docs/foundation/subscriptions.md) §5.3 |
| `POST /v1/ai/passes` | [coach-engine.md](../../docs/foundation/coach-engine.md) §4.1 |
| `POST /v1/ai/installations`, `GET …/current`, `POST …/bind` | [gym_coach.md](../../docs/foundation/mobile/gym_coach.md) §8 |
| `POST /v1/events`, `POST /v1/feedback` | [OBSERVABILITY.md](OBSERVABILITY.md#what-the-apps-tell) |

## In a browser

- Call every door with `credentials: 'include'`. Only the origins of `WINDMILL_APP_URL` and `WINDMILL_ALLOWED_ORIGINS` are
  allowed to read an answer.
- The cookie is `HttpOnly`, `SameSite=Lax`, `Path=/`, and `Secure` when `WINDMILL_APP_URL` is `https`.
- Its `Domain` is `WINDMILL_COOKIE_DOMAIN`, or none. A browser keeps a cookie of another `Domain` beside it and sends both,
  and two session cookies serve nobody. So each answer that sets the cookie writes the live one first and then expires it in
  every other scope: the host alone, and each `Domain` in `WINDMILL_COOKIE_RETIRED_DOMAINS`. One that clears it expires it in
  all. A client that reads `Set-Cookie` itself takes the first `wm_session` ([engine.md](../../docs/foundation/engine.md)
  §9.1, "Session cookie scopes").
- When `WINDMILL_COOKIE_DOMAIN` changes, add the old one to `WINDMILL_COOKIE_RETIRED_DOMAINS`. A host with no registrable
  domain, such as `localhost`, has none: the service does not start with an IP address, a single label or a name ending in
  `localhost`.

## The mails

They are templates stored at Resend, called by id with their variables. The texts to paste there are in
[web/emails](../../web/emails/README.md).

| Template | Sent for | Variables |
|---|---|---|
| `magic-link` | A link | `magic_link` |
| `magic-link-fork` | A link that brings a roadmap's copy | `magic_link`, `tree_title`, `tree_meta` |
| `magic-code` | A code | `sign_in_code` |

The service sends `from` and leaves the subject to the template, so each template must define its own. A missing template, or
one with no subject, makes every such mail fail with the `502` above; one without its variable sends a mail with an empty
place, and no test of ours sees that.

## Turning on Apple's doors

1. Set `APPLE_CLIENT_ID` to the app's bundle identifier and `APPLE_NATIVE_ENABLED` to `1`. That alone opens the door the
   iPhone app uses.
2. Add the Sign in with Apple key and the seal key, so tokens are kept and revoked.
   [Apple's keys](../../deploy/README.md#apples-keys) says where each is made and which GitHub secret holds it.
3. Add `APPLE_BROWSER_CLIENT_ID`, the Services ID, for the Android app.
4. Check a first sign-in, an existing account and a Hide My Email account from a signed build. A simulator or an unsigned
   build cannot prove Apple's side.

## How long things last

| Thing | Lasts |
|---|---|
| A mail's link and code | 15 minutes, one use for the two; the code 5 tries |
| A session | 90 days from its last use |
| An Apple ticket, a walk to Apple's page, a Google nonce, a restore key's challenge | 15 minutes, one use |
| A restore key | as long as the session that kept it, or until that session keeps another |
| An OAuth code | 10 minutes, one use |
| An access token | 1 hour |
| A refresh token | 30 days, one use. Brought again within 30 s it is refused; later the whole connection ends |
| A closed account | 30 days, then it is erased |

A link, a session, an agent's key or a token is kept only as its SHA-256 digest, and a restore key only as its public half,
so a copy of the database opens nothing.
