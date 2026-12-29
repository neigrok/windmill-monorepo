# Accounts service — architecture

The accounts every product shares: who a person is, how they sign in, and which devices they are signed in on. The design,
its decisions and what is still to be built are in
[accounts-service.md](../../docs/foundation/accounts-service.md); this says how the service is made.

## The crates

| Crate | Holds | Depends on |
|---|---|---|
| `domain` | what an account, a session and a sign-in mail are, and what may be done to them; the traits of what is outside | nothing of ours |
| `storage` | one repository a table, `Database::commit`, the migrations | `domain` |
| `vendors` | the mail service, the machine's clock and randomness | `domain` |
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
- a sign-in that meets a close is judged again, on the closed account.

A mail is kept before it is sent. One that cannot be sent answers `502`, and the next one replaces its code.

## A request

1. `PublicLayer` of `service_web` answers a preflight and counts the client's address, which the edge names.
2. `routes/request_line.rs` writes one line for each request, with its route, outcome, status and time.
3. A route takes `Visitor` where it serves a person. That reads the credentials as every service does
   (`SentCredentials`) and rolls the session forward, once a minute at most.
4. A body's fields are read by type, and one of the wrong type is a missing one.

A secret prints nowhere: `Token` and `SignInCode` have no text for a log, and only a digest is stored.

## Checking it

```sh
export ACCOUNTS_TEST_DATABASE_URL="postgresql://$(whoami)@127.0.0.1:5432/postgres"
./check-dependencies.sh && cargo clippy --all-targets -- -D warnings && cargo test && cargo build
cd ../.. && ACCOUNTS_SERVER="$PWD/services/accounts/target/debug/windmill-accounts" \
  python3 -m unittest discover -s services/accounts/tests/wire -p 'sign_in_test.py'
```

Without the variable the PostgreSQL tests are not built. `tests/wire` starts the program it is given and judges it by HTTP
and by the rows other programs read. It judges the C++ server whole, and this service by the parts it has:
`.github/workflows/accounts.yml` names them.
