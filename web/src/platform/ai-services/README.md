# AI services

Whether Coach, Talk and Echoes may use an AI service, as [Turning on an AI feature](../../../../docs/design/web/ai-consent.md)
draws it. Gym, roadmap and the journal ask through it, the shell's dialog answers it and Settings turns its switches, so it
belongs to no product. It holds no copy.

| File | Holds |
|---|---|
| `answers.js` | The pure model: `Answer`, the three `AiServiceAnswers`, the `Ask` a use raises and what each choice in it answers, and the `DeviceCopy` with which answers were given signed out and what waits for the account: a person's answer, the merge at every read of the account, a write's reply adopted. [`packages/api-contract/ai-services/`](../../../../packages/api-contract/ai-services/README.md) pins every rule; `test/platform/ai-services/corpus.test.js` claims each file |
| `accountDoor.js` | The wire: `AiServicesIn` (the account's answers, a feature this client does not know passed over), `AnswerOut` (a `PUT` body), `HttpAccountDoor` over `GET /v1/me/ai-services` and `PUT /v1/me/ai-services/{feature}`, and its `AccountDoorFailure` |
| `aiServices.js` | `AiServices`, the page's one store (`pageAiServices(API_BASE)`), and the copy's storage form, `StoredCopyIn` and `StoredCopyOut` |
| `react.js` | `useAiServiceAnswers` (the snapshot), `useAskSignal` (a signal that aborts as the asking component unmounts) and `useOpeningAsk` (whether a room that asks as it opens holds its input) |

## The store

- **The device copy** lives in `localStorage` under `windmill:ai-services`. It outlives every sign-in, sign-out and
  account change: no product's `forgetDevice` takes it. Another tab's change arrives through the `storage` event.
- **Signed in**, the shell's settle calls `signedInAs(account)` (`shell/auth/AuthProvider.jsx`). The stored copy carries
  `mirrorsSession`, set once an account's answers land and cleared when the store sees signed out or a sign-in starts
  (`signInStarts()`: Google's start in `SignInDoor.jsx`, a verified link in the auth provider). A page that opens with it
  set is the session the copy mirrors, an offline reload included, and keeps the copy; any other sign-in holds only answers
  given signed out or waiting for that account, the rest unasked, until a read lands. Then the store reads the
  account's answers, merges them and writes what the merge took from the device: an answer waiting for this account, and
  where the account is unasked one given here signed out, never one mirrored from another account. It reads again on the
  window's `focus` and `online`, one read queued at a time. A person's answer is written at once; one that finds no
  connection waits in the copy, and the next read writes it. The door's requests run one at a time, each on the copy as
  the last left it; a write sends the feature's answer only while it still waits, so none is sent twice. An answer read
  or written for an account that has left is dropped, and one that waited for it is let go and told
  (`ai_consent_dropped`). A `404` the door did not word `unknown-feature` is a door not yet deployed: lost, quiet.
- **An ask** (`ask(use)`) waits for the first read of the account the shell settled, so an answer given elsewhere is
  never asked again, then raises the use's ask where the copy says so. The snapshot's `asking` is the ask standing;
  the shell's dialog closes with the person's choice (`answer(choice)`), and the use goes on where its feature is on.
  `asksAt(use)` answers the same question at once, from the copy as it stands, for a decision that cannot wait. One ask
  stands at a time: a use whose feature already stands joins it, another feature's waits its turn, checked again as it
  comes. A use that leaves before the answer aborts the `signal` it passed (`useAskSignal`): its ask is taken down or
  taken out of the queue unanswered, and the use hears false.
- **The dialog** is the shell's: `shell/ai-services/AiServiceAskHost.jsx`, mounted once in `App.jsx`, draws the standing
  ask with `AiServiceAsk.jsx` and hands the person's choice to `answer(choice)`. The host, Settings' section, the auth
  provider and the journal take the store as `aiServices`, the page's by default, so a test hands them the one it plays.
- **Uses**: `send-to-coach` (every Coach send, gym and roadmap, a picture's among them, once no refusal of the send's own
  stands and before any request leaves; Send is `aria-busy` while it waits, and the Coach engine's `TurnRunner` checks
  `asksAt` before every round, so Coach turned off mid-turn sends no new round), `press-talk` (a press of journal Talk,
  after Talk's own checks and the first read, before the microphone: the press opens no take, and the room asks once the
  pointer has lifted; a quick open needs Talk on) and `open-journal` (the journal's mount, inert while the ask may come,
  withdrawn as it unmounts).

Events and failures are in [OBSERVABILITY.md](../../../OBSERVABILITY.md#ai-services).
