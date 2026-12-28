# One account change over several stores

The vectors of engine.md §7.10's order across a host's stores: which store takes which step next, from where each
store stands. `../reference/generate.mjs` generates them from `../reference/client/account-change.js`. They follow the
conventions of [the golden corpus](../corpus/README.md) and stand beside it, not in it: the client library's runner
(`packages/sync`) claims both files, while the web and the iPhone keep an order as code of their own and claim them with
the library (sync-client.md §12).

## order.json

`input` is where a change stands:

- `remembers`: what remembers a sign-in under way. `stores` is the browser's order, where every store holds the
  browser's session and the seat binds first. `seat` is a phone's, where the seat alone holds `pendingSignIn` and binds last.
- `stores`: `[{name, standing}]` in the host's order (§2.4), the seat first.
- `credentials`: the accounts whose credential the host keeps itself. A browser keeps none.
- `change`: what is asked. `resume` goes on with what an earlier change left undone. `signIn` and `cancelSignIn` take an
  `account` or a browser's `session`, `signOut` an `account` and a `choice`, `close` a deleted `account`.
- `question`, of a `signIn` or a `signOut`: absent until the one question for every store was put; then `asked`, the
  stores it was put for, and `stands`, whether each was read again since the answer and held no work the question did not
  count. A `cancelSignIn` names the stores of its question in `asked`.

`expect.step` is the step to take now. The host takes it and asks again.

| `step` | What the host does |
|---|---|
| `cancelSignIn` | The client step on `store`, by `account` or by `session`. |
| `forgetCredential` | Deletes its credential of `account`. |
| `signOut` | The client step on `store`. `leaves` is `keep`; `discard`, of the work the question counted there, and `otherwise` says what follows where that work changed: `ask` the person again, or `keep` it; or `discardAll`, of the work as it stands. |
| `clear` | Clears what a sign-out of `account` left outside the store's rows, then `clearCleanup` on `store` with `token`. |
| `beginSignIn` | The client step on `store`. |
| `askSignIn` | A hello as `account` for each of `stores`, side by side, and the client step on each; one question for all. |
| `checkSignIn`, `checkSignOut` | Reads the work of each of `stores` again (`askSignIn`, or `signOut` without a choice). Work the question did not count is asked about; otherwise the question `stands`. |
| `signIn` | The client step on `store`, with the answers and with `asks`. |
| `beginSignOut` | Ends the holds and flushes each of `stores`, side by side, and counts what is left; one question for all. |
| `discardUnsent` | The client step on `store`. |
| `endSession` | Asks the server to end `session`, and once it answered, the client step on `store`. |
| `signedIn` | Nothing: `account` is signed in, and signs out first by the person's word. |
| `signOutOpen` | Nothing: a sign-out is open in `store`, and ends first. |
| `overtaken` | Nothing: another tab, or a later session, went first. The page reads the account again. |
| `done` | Nothing is left to do. |

## steps.json

Client steps of one store, in the form of the golden corpus (*Client steps*), with three steps it does not run:

- `{op: 'beginSignIn', account}`: a sign-in begins before any service is asked. A store nobody is signed in to remembers
  it (`pendingSignIn`); one signed in to that account ends its pause (§8.2); another account's, or an open sign-out, throws.
  Answers `null`.
- `{op: 'askSignIn', holdsRecords}`: ends every hold and answers `{complete: false, due}`, what a `signIn` would ask, and
  remembers nothing. A store an account is signed in to, or with an open sign-out, throws.
- `{op: 'standing'}`: where the store stands, as `order.json` gives it: the `account` signed in or `null`, `authPaused`,
  the `dormant` replicas, and of the device's record `pendingSignIn`, `session`, `signOut` and `cleanupOwed` where they stand.

`signIn` by an `account` takes `asks` here as it does by a `session`: with `false` it waits for nobody, and work its
answers do not cover joins the account whole.
