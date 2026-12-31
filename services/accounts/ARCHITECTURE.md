# Accounts service — architecture

The accounts every product shares: who a person is, how they sign in, and which devices they are signed in on. The design,
its decisions and what is still to be built are in
[accounts-service.md](../../docs/foundation/accounts-service.md); this says how the service is made.

## The crates

| Crate | Holds | Depends on |
|---|---|---|
| `domain` | what an account, a session, a sign-in mail, a door, an Apple ticket, a walk to Apple's page, a challenge of ours, a restore key, an agent's key and its connection are, who holds Windmill One and what a paid month funds, what a service or Apple is owed, and what may be done to them; the traits of what is outside | nothing of ours |
| `storage` | one repository a table, `Database::commit`, the migrations, which begin with the whole schema | `domain` |
| `vendors` | Apple, Google, the answers of a restore key, the seal of Apple's tokens, the mail service, our other services' own doors, the machine's clock and randomness | `domain` |
| `actions` | one file an action: load, decide, write | `domain`, `storage` |
| `server` | the routes of both listeners, the sweeps, the follower of the subscriptions' ledger, the settings, the binary `windmill-accounts` | all of them |

`check-dependencies.sh` holds the table, and that `vendors` is named by `server` alone.

## A write

An `Action` loads through the repositories, the domain answers with entities, and one `Batch` saves them in one
transaction. Every entity carries the `version` it was loaded at, 0 for one that is new. A row that moved since, a key
another write took, and a row that is gone are all an `OptimisticLockingError`: `Action::run` begins the action again from
the loading, eight times at most, and then the caller is told `503`. No row is locked by hand.

So these hold without a word in an action:

- a link or a code is spent in the same transaction that makes the session;
- of five tries at a code sent at once, each counts;
- a sign-in that meets a close is judged again, on the closed account;
- a door opens one account, whichever of two asked for it first, and an Apple ticket makes one;
- a code or a refresh token brought twenty times at once gives one pair of tokens;
- a key or a connection made as its account closes is ended with it, since each saves the account as it was.

An answer that writes nothing can rest on a row that has moved. Where that would be told to a person wrongly, the action
saves the row as it was, and so is begun again.

A mail is kept before it is sent. One that cannot be sent answers `502`, and the next one replaces its code.

## A request

1. `PublicLayer` of `service_web` answers a preflight and counts the client's address, which the edge names.
2. `request_line.rs` writes one line for each request, with its route, outcome, status and time.
3. A route takes `Visitor` where it serves a person. That reads the credentials as every service does
   (`SentCredentials`) and rolls the session forward, once a minute at most.
4. A body's fields are read by type, and one of the wrong type is a missing one.

5. The Apple doors, a phone's Google door and a restore key's take JSON from a listed page or from an app (`PagePolicy`), so no other site reaches them with a
   person's cookies.

## Apple and Google

`Apple::verify` proves the token an app sends: Apple's signature, this app, this nonce, the time. `Google::verify` does the same for the
statement a phone is given, and the nonce in it is one this service gave (a `Challenge`), taken by the first who brings it.
A statement is judged before its nonce, so a failed one takes none. A credential whose session has ended is refused there
before either, since its sender asked for a door to that account and not for another account. A code is redeemed at the
provider itself, over TLS and with the service's own secret, so the token that comes back is read without its signature. A
proven `Identity` opens the account its door was made for, and otherwise the one at its address, which then has the door.
With neither, Google makes an account, and Apple leaves a ticket: its person says whether they have one already. Accounts
never merge, so a door that opens another is refused.

Apple's refresh token is kept sealed (`Seal`), one box for each identifier of ours at Apple
that its person signed in under (`AppleTokens`), since Apple forgets a token only under its own. When its door goes, a
trigger owes Apple the revoke of each (`AppleRevoke`), and `AppleRevokes` asks every ten seconds until Apple has forgotten
it. Why a provider's answer proved nobody is in the request's line; the person is told only that it failed.

### Apple in a browser

The Android app has no sheet of Apple's, so its person walks to Apple's page and back (`AppleWalk`, a row for 15 minutes).
The state is in the row and in no cookie, because Apple's page posts from its own site.

1. The app draws a verifier, keeps it, and opens `GET /v1/auth/apple/browser/start?challenge=<SHA-256 of it, lowercase hex>`.
   The browser goes on to Apple with a state and a nonce. A challenge of another form is `400`.
2. Apple posts to `POST /v1/auth/apple/browser/return`. The state is taken before Apple is asked, so a walk hears one answer.
   The code is redeemed, and the statement must be for the browser's identifier, for this nonce and in time.
3. The browser goes to `/signin/apple` on the app's origin with `?code=<return code>`, or with `?error=` and one word:
   `cancelled` by the person, `failed` where Apple proved nobody, `expired` where no walk waits for that answer.
4. The app sends `POST /v1/auth/apple/browser` `{"returnCode", "verifier"}`, with its session where one is signed in. The
   answer is that of the other Apple doors: a session, `attached`, or an `appleTicket`. A code that is spent, late or brought
   without its verifier is `410 apple-return-expired`; the last leaves the walk as it was, for whoever holds the verifier.
   A credential whose session has ended is `401`, and spends nothing.

### A key that comes along to the next phone

The doors are in [AUTH.md](AUTH.md#on-a-persons-next-phone).

- **A `RestoreKey` names its session and nothing else.** Its row goes with the session's, and until then
  `EnterByRestoreKey` finds the session as every door does, live and of an open account, or refuses. So no ending has to
  remember the key.
- **The new session stands beside the old one** (`Arrival::enter_beside`). The old one and the account are saved as they
  were loaded, so a sign-out or a close written meanwhile makes the sign-in begin again and be refused.
- **`RestoreKeys` reads Google's answers** (`vendors`): the app by its certificates, the domain, the key's kind, and what the
  signature is over. The domain sees a `MadeKey` or a `SignedChallenge` and asks a `SignatureJudge`.
- A `Challenge` names whose signature it waits for, so one given for Google's statement opens nothing here.

## Agents

An agent acts for a person with a key they made (`AgentKey`), or by OAuth 2.1. Then its program registers itself
(`AgentClient`), its person says yes on the site (`Consent`, a code for ten minutes, spent by the first who brings it), and it
gets a `TokenPair` under a `Connection`, of which an account has one for each client. Only a page of ours sends that yes.

- What a token opens is what both it and its connection name (`ToolScope`), so a yes to less narrows every token at once.
- A refresh token is spent for the next pair. Brought again within half a minute it is a retry and is refused; later it was
  copied, and the whole connection ends.
- An ended key or connection is marked and owed to each product service, and its row stays until they have heard. A
  connection's codes and tokens go at once.
- Every id and challenge is checked for its spelling before it reaches the database, and a redirect is read one way or
  refused (`RedirectUri`).

## The product services

They ask on a second listener, `WINDMILL_INTERNAL_ADDRESS`, which the edge does not reach (`server/src/internal`). Each has a
secret of its own, and all six, theirs and ours for them, must differ or the service does not start. A refusal is a bare
status.

- **Whose a credential is** (`ResolveCredential`): a session, a key, a connection's token, or unknown. A key or a token opens
  `mcp` alone. That it was used is noted once a minute at most.
- **What a session last pushed for** (`RecordReplica`), by its own product.

What they must hear is an `OwedCall`, written in the transaction that made it true: a name, an end, an erasure, the copy of
a followed roadmap. `OwedCalls` tells each service each second, in three lanes, so an erasure of half a minute holds up no
sign-out. A call is claimed over its version, told, and settled over the version of the claim (`TellCall`):

- a service that is away is asked again, after a second and then twice as long each time, five minutes at most;
- an answer that would stay the same stops the call, and is logged as an error;
- a teller that dies leaves the call to come due when its claim runs out, and every door takes a call twice as once;
- an end stands until all three have heard, and only then does the credential's row go (`CompleteRevocations`).

A sign-in that followed a roadmap tells its plant itself and waits five seconds for the copy. The sweep leaves that call
alone for its first fifteen, and makes the copy later where the sign-in could not.

## Windmill One

The subscriptions service alone hears from the stores. What it writes in its ledger is copied here, so that who holds
Windmill One is answered from our own tables while it is away (`ReadStanding`).

- `LedgerFollower` reads the ledger every five seconds (`FollowLedger`). A page is judged whole (`LedgerCopy`) and saved in
  one batch with the cursor it moves, so no event counts twice. The accounts it names are held for that transaction,
  so an erasure comes wholly before a page or after it.
- A word this service does not know changes nothing but the entitlement, and is logged as an error once. A page that
  leaves unclear who has access is refused.
- A ledger restored from a backup shows itself by another epoch or an earlier end. It is read to its newest event before
  the copy is replaced.
- Each production month that was paid for is a `PeriodGrant`. `OwedGrants` claims one, funds, reopens or closes it at the AI
  service and settles it (`BringGrant`); closes go first, and an answer is asked for again each day while the month
  runs. A refund or an erasure met on the way moves the row, so what was answered is judged on the grant as it became.
- An erased account's row leaves an `OwedUnbind` by a trigger, and `OwedUnbinds` tells the ledger until it has heard.
- A claimed purchase waits its turn behind the account's others (`ClaimLines`), and then up to five seconds until the copy shows
  it. Otherwise the answer is `202`, with nothing offered for sale meanwhile.

## The AI services

The AI service knows no accounts. What it is told of a caller is in a pass, signed here with Ed25519 for ten minutes
(`PassClaims`, `PassSigner`), under a key of which it holds the public half.

- `AiAnswers` are what a person said about Coach, Talk and Echoes, each with the time it was given: the last given stands,
  not the last sent. Journal is owed each about Echoes, and asks on the internal listener for a pass to write them, which it
  gets by the answer as it stands then (`CheckBackgroundUse`).
- An app nobody has signed in on asks as an `Installation`, by a credential of its own. The first account to sign in there
  takes it for good, and the row that says so outlives the account, so a closed one buys no second allowance. A pass saves
  the installation it is for, so none is given beside its binding.
- A network has so many installations a day and signed-out passes an hour (`NetworkAllowance`). It is named by a keyed digest
  for each window, so no address is kept.
- What an installation is told of its allowance is what the AI service's tiers fund, with nothing used. A test holds the
  two together.
- The apps know the pass door's codes by name, so whatever fails of ours is `503 unavailable` there (`PassError`).

## Telemetry

Apps tell what was done in them (`EventBatch`), signed in or not, under a key of their own sitting. An event that is no event is
left out and its siblings stay. No app can tell an event of ours or use a key of ours.

What an app told is in our table before the answer, and `EventTeller` passes it on to product analytics later: three tries, then it
is let go. An event of the service's own (`ServerEvent`) has no app to send it again, so `UntoldEvents` tells each until it is
heard, by the same id. The attempts of its row are its version.

`Feedback` is what a person wrote to us. A report on an answer of Coach's may be long, since it brings the answer with it.

## The end of an account

`CloseAccount` closes the account and ends its sessions, keys and connections in one batch. The account is loaded first and
saved, so a key or a sign-in made meanwhile makes the close begin again and is ended too. A sign-in within 30 days opens
the account, and brings none of those back.

The close ends the session that asked for it, so one asked again, its first answer lost, comes signed out. It names the
account, and a closing account is answered as the first time, whoever asks. An open one still takes its own session.

After that the close is final. The next sign-in there, or the hourly `Upkeep`, owes the erasure to every product service
(`OweErasures`); until all three have done it, a sign-in at the address is told to come back. Then `CompleteErasures` takes the
account's row, with what cascades from it, and its events, feedback and errors, and the address is free.

`Upkeep` also drops the rows whose time is over (`DropExpired`): mails, tickets, challenges, networks' counts, codes and tokens by
their own expiry, a spent token after 48 hours, a program nobody let in and a revoke Apple never took after 30 days, and events,
feedback and errors by the days the settings give, where 0 keeps them for good.

A secret prints nowhere: `Token` and `SignInCode` have no text for a log, and only a digest is stored.

## Checking it

```sh
export ACCOUNTS_TEST_DATABASE_URL="postgresql://$(whoami)@127.0.0.1:5432/postgres"
./check-dependencies.sh && cargo clippy --all-targets -- -D warnings && cargo test && cargo build
cd ../.. && ACCOUNTS_SERVER="$PWD/services/accounts/target/debug/windmill-accounts" \
  python3 -m unittest discover -s services/accounts/tests/wire -p 'provider_*_test.py'
```

Without the variable the PostgreSQL tests are not built. `windmill-accounts --check-settings` reads the settings, names
one the service does not start on, and ends; a deploy asks it before it replaces anything. `tests/wire` starts the program it is given and judges it by HTTP
and by the rows other programs read. It judges the binary and the image by the same cases.
