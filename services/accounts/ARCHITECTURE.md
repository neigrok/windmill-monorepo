# Accounts service — architecture

The accounts every product shares: who a person is, how they sign in, and which devices they are signed in on. The design,
its decisions and what is still to be built are in
[accounts-service.md](../../docs/foundation/accounts-service.md); this says how the service is made.

## The crates

| Crate | Holds | Depends on |
|---|---|---|
| `domain` | what an account, a session, a sign-in mail, a door, an Apple ticket, a nonce of Google's, an agent's key and its connection are, and what may be done to them; the traits of what is outside | nothing of ours |
| `storage` | one repository a table, `Database::commit`, the migrations | `domain` |
| `vendors` | Apple, Google, the seal of Apple's tokens, the mail service, the machine's clock and randomness | `domain` |
| `actions` | one file an action: load, decide, write | `domain`, `storage` |
| `server` | the routes, the settings, the binary `windmill-accounts` | all of them |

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
2. `routes/request_line.rs` writes one line for each request, with its route, outcome, status and time.
3. A route takes `Visitor` where it serves a person. That reads the credentials as every service does
   (`SentCredentials`) and rolls the session forward, once a minute at most.
4. A body's fields are read by type, and one of the wrong type is a missing one.

5. The Apple doors and a phone's Google door take JSON from a listed page or from an app (`PagePolicy`), so no other site reaches them with a
   person's cookies.

## Apple and Google

`Apple::verify` proves the token an app sends: Apple's signature, this app, this nonce, the time. `Google::verify` does the same for the
statement a phone is given, and the nonce in it is one this service gave (`GoogleNonce`), taken by the first who brings it.
A statement is judged before its nonce, so a failed one takes none. A credential whose session has ended is refused there
before either, since its sender asked for a door to that account and not for another account. A code is redeemed at the
provider itself, over TLS and with the service's own secret, so the token that comes back is read without its signature. A
proven `Identity` opens the account its door was made for, and otherwise the one at its address, which then has the door.
With neither, Google makes an account, and Apple leaves a ticket: its person says whether they have one already. Accounts
never merge, so a door that opens another is refused.

Apple's refresh token is kept sealed (`Seal`), in the boxes the C++ server writes, and is owed back when its door goes. Why a
provider's answer proved nobody is in the request's line; the person is told only that it failed.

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

A secret prints nowhere: `Token` and `SignInCode` have no text for a log, and only a digest is stored.

## Checking it

```sh
export ACCOUNTS_TEST_DATABASE_URL="postgresql://$(whoami)@127.0.0.1:5432/postgres"
./check-dependencies.sh && cargo clippy --all-targets -- -D warnings && cargo test && cargo build
cd ../.. && ACCOUNTS_SERVER="$PWD/services/accounts/target/debug/windmill-accounts" \
  python3 -m unittest discover -s services/accounts/tests/wire -p 'provider_*_test.py'
```

Without the variable the PostgreSQL tests are not built. `tests/wire` starts the program it is given and judges it by HTTP
and by the rows other programs read. It judges the C++ server whole, and this service by the parts it has:
`.github/workflows/accounts.yml` names them.
