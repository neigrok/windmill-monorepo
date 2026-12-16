# AI services answers

Whether Coach, Talk and Echoes may use an AI service, as [Turning on an AI feature](../../../docs/design/ios/ai-consent.md)
draws it and the account's door `/v1/me/ai-services` keeps it. These vectors pin the rules every client applies to
those answers. The design is the oracle: a disagreement changes the implementation, never an expectation.
The web claims every file (`web/test/platform/ai-services/corpus.test.js`) and fails on one it does not claim. The
iPhone claims the same files.

## Files

| File | Cases |
|---|---|
| `answering.json` | 8: a person's answer, signed in and out, what waits for the account and the write it sends |
| `sign-in-merge.json` | 9: the account's answers read, at sign-in and at every read after |
| `put-replies.json` | 8: a write's reply adopted |
| `asks.json` | 9: the ask each use raises |
| `choices.json` | 8: what each choice in an ask answers |
| `settings.json` | 3: the switches Settings draws |

Each file is an array of `{name,input,expect}` with unique names, compared whole by JCS equality.

## Forms

An answer is the wire's: `{answer,answeredAt}`, `answer` one of `unasked`, `on` and `off`, and `answeredAt` epoch
milliseconds, null exactly while `unasked`. The answers are `{coach,talk,echoes}`, each an answer, as
`GET /v1/me/ai-services` and every `PUT` reply carry them.

The device copy is `{answers,pending}`. `pending` is null, or `{account,features}`: the account an answer was given
under while signed in, and the features whose answer here has not landed on it, in the order coach, talk, echoes.
A write is `{feature,answer,answeredAt}`: the `PUT /v1/me/ai-services/{feature}` it sends, with its body.

| File | Input | Expect |
|---|---|---|
| `answering.json` | `{device,account,feature,answer,at}`; `account` null signed out, `answer` `on` or `off` | `{device,write}`, `write` null signed out |
| `sign-in-merge.json` | `{device,account:{id,answers}}` | `{device,writes}`, writes in feature order |
| `put-replies.json` | `{device,account,written,reply}`; `written` a write, `reply` the answers | `{device}` |
| `asks.json` | `{answers,use}`; `use` one of `send-to-coach`, `press-talk`, `open-journal` | `{ask}`: null, or `{feature,kind}`, `kind` `ask` or `blocking` |
| `choices.json` | `{ask,choice}`; `choice` one of `turn_on`, `not_now`, `dismissed`, `leave_off` | `{answer}`: `on`, `off` or null; `{error:true}` for a choice the ask does not offer |
| `settings.json` | `{answers}` | `{switches}`: `[{feature,on}]` in feature order |

## Rulings

- **A person's answer** is given at the device's clock, or a millisecond after the answer it replaces where the clock
  reads earlier, so the later answer is always the newer. Signed in, it waits for that account and is sent; signed out,
  it is the device's alone and takes its feature out of what waits. An answer under another account than the one
  waiting replaces what waits: a device copy waits for one account at a time.
- **The merge** runs on every read of the account's answers: at sign-in, at the tab's return and once the browser is
  back online. Feature by feature, where the account is unasked the device's answer is kept and becomes the account's;
  an answer waiting for this account is kept where it is newer than the account's; otherwise the account's stands and
  the device follows, a tie included. Every feature kept from the device that the account does not hold is written,
  and waits until its reply lands. An answer waiting for another account merges as the device's own.
- **A reply** carries what the account stores. The written feature waits no more unless it was answered again here
  since it was sent; every feature then resolves as the merge does, with nothing written. A time the server clamped
  is adopted. A reply for an account other than the one waiting changes nothing.
- **Asks.** Coach's send and Talk's press ask while their feature is not on: unasked and off ask alike. The journal's
  open asks, blocking, while Echoes is unasked, so Echoes left off never asks again. An ask names one feature and its
  answer touches that feature only.
- **Choices.** *Turn on* answers on. *Not now* and an ask dismissed (Escape, the backdrop, a swipe) record nothing.
  The blocking ask offers only *Turn on* and *Leave off*, which answers off.
- **Settings** draws a switch per feature, on only where the feature is on: unasked draws off. Turning a switch is a
  person's answer.
