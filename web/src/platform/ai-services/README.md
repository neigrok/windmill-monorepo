# AI services

Whether Coach, Talk and Echoes may use an AI service, as [Turning on an AI feature](../../../../docs/design/web/ai-consent.md)
draws it. Gym, roadmap and the journal ask through it, the shell's dialog answers it and Settings turns its switches, so it
belongs to no product. It holds no copy.

| File | Holds |
|---|---|
| `answers.js` | The pure model: `Answer`, the three `AiServiceAnswers`, the `Ask` a use raises and what each choice in it answers, and the `DeviceCopy` with what waits for the account: a person's answer, the merge at every read of the account, a write's reply adopted. [`packages/api-contract/ai-services/`](../../../../packages/api-contract/ai-services/README.md) pins every rule; `test/platform/ai-services/corpus.test.js` claims each file |
| `aiServices.js` | `AiServices`, the page's one store (`aiServicesOf(API_BASE)`), and `HttpAccountDoor`, `GET /v1/me/ai-services` and `PUT /v1/me/ai-services/{feature}` |

## The store

- **The device copy** lives in `localStorage` under `windmill:ai-services`. It outlives every sign-in, sign-out and
  account change: no product's `forgetDevice` takes it. Another tab's change arrives through the `storage` event.
- **Signed in**, the shell's settle calls `signedInAs(account)` (`shell/auth/AuthProvider.jsx`), and the store reads the
  account's answers, merges them and writes what the merge took from the device. It reads again on the window's `focus`
  and `online`. A person's answer is written at once; one that finds no connection waits in the copy, and the next read
  writes it. The door's requests run one at a time, each on the copy as the last left it, and an answer read or written
  for an account that has left is dropped.
- **An ask** (`ask(use)`) waits for the first read of the account the shell settled, so an answer given elsewhere is
  never asked again, then raises the use's ask where the copy says so. The snapshot's `asking` is the ask standing;
  the shell's dialog closes with the person's choice (`answer(choice)`), and the use goes on where its feature is on.
  `asksAt(use)` answers the same question at once, from the copy as it stands, for a decision that cannot wait. A use that
  leaves before the answer aborts the `signal` it passed: its ask is taken down unanswered, and the use hears false.
- **The dialog** is the shell's: `shell/ai-services/AiServiceAskHost.jsx`, mounted once in `App.jsx`, draws the standing
  ask with `AiServiceAsk.jsx` and hands the person's choice to `answer(choice)`. A test host mounts it over the store it plays.
- **Uses**: `send-to-coach` (every Coach send, gym and roadmap, a picture's among them, once no refusal of the send's own
  stands and before any request leaves), `press-talk` (a press of journal Talk, after Talk's own checks and before the
  microphone: the press opens no take, and the room asks once the pointer has lifted) and `open-journal` (the journal's
  mount, withdrawn as it unmounts).

Events and failures are in [OBSERVABILITY.md](../../../OBSERVABILITY.md#ai-services).
