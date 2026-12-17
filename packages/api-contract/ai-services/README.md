# AI services answers

Whether Coach, Talk and Echoes may use an AI service, as [Turning on an AI feature](../../../docs/design/ios/ai-consent.md)
draws it and the account's door `/v1/me/ai-services` keeps it. These vectors pin the rules every client applies to
those answers. The design is the oracle: a disagreement changes the implementation, never an expectation.
The web claims every file (`web/test/platform/ai-services/corpus.test.js`) and fails on one it does not claim. The
iPhone claims the same files.

## Files

| File | Cases |
|---|---|
| `answering.json` | 9: a person's answer, signed in and out, what waits for the account, the write it sends and what it drops |
| `sign-in-merge.json` | 15: the moment an account signs in, and the account's answers read, at sign-in and at every read after |
| `put-replies.json` | 9: a write's reply adopted |
| `asks.json` | 9: the ask each use raises |
| `choices.json` | 8: what each choice in an ask answers |
| `settings.json` | 4: the switches Settings draws |

Each file is an array of `{name,input,expect}` with unique names, compared whole by JCS equality.

## Forms

An answer is the wire's: `{answer,answeredAt}`, `answer` one of `unasked`, `on` and `off`, and `answeredAt` epoch
milliseconds, null exactly while `unasked`. The answers are `{coach,talk,echoes}`, each an answer, as
`GET /v1/me/ai-services` and every `PUT` reply carry them; a feature the client does not know is passed over.

The device copy is `{answers,givenSignedOut,pending}`. `givenSignedOut` lists the features whose answer this device's
person gave while signed out; every other answer on the device was mirrored from an account. `pending` is null, or
`{account,features}`: the account an answer was given under while signed in, and the features whose answer here has
not landed on it. A feature is in at most one of the two, and both lists are in the order coach, talk, echoes.
A write is `{feature,answer,answeredAt}`: the `PUT /v1/me/ai-services/{feature}` it sends, with its body. `dropped`
lists the features whose answer waited for another account and is let go, never written anywhere.

| File | Input | Expect |
|---|---|---|
| `answering.json` | `{device,account,feature,answer,at}`; `account` null signed out, `answer` `on` or `off` | `{device,write,dropped}`, `write` null signed out |
| `sign-in-merge.json` | `{device,account:{id,answers}}`; `answers` null before any read of the account has landed | `{device,writes,dropped}`, writes in feature order |
| `put-replies.json` | `{device,account,written,reply}`; `written` a write, `reply` the answers | `{device}` |
| `asks.json` | `{answers,use}`; `use` one of `send-to-coach`, `press-talk`, `open-journal` | `{ask}`: null, or `{feature,kind}`, `kind` `ask` or `blocking` |
| `choices.json` | `{ask,choice}`; `choice` one of `turn_on`, `not_now`, `dismissed`, `leave_off` | `{answer}`: `on`, `off` or null; `{error:true}` for a choice the ask does not offer |
| `settings.json` | `{answers}` | `{switches}`: `[{feature,on}]` in feature order |

## Rulings

- **A person's answer** is given at the device's clock, or a millisecond after the answer it replaces where the clock
  reads earlier, so the later answer is always the newer. Signed out, it is the device's own: it is given signed out
  and takes its feature out of what waits. Signed in, it is the account's: it waits for that account and is sent. A
  device copy waits for one account at a time, so an answer under another account drops what waited for the first.
- **Sign-in before the read.** The moment an account signs in, before any read of it lands, the merge runs on no
  answers (`answers` null): an answer given signed out and one waiting for this account stand, every other feature is
  unasked, nothing is written and what waited for another account is dropped. A read that fails or is slow so never
  lets one account's mirrored answers decide another's uses; at worst a returning person is asked again, and that
  answer is written with its time. No account id is kept for it.
- **The merge** runs on every read of the account's answers: at sign-in, at the tab's return and once the browser is
  back online. Feature by feature, an answer waiting for this account is kept where it is newer than the account's;
  where the account is unasked, an answer given signed out is kept and becomes the account's; otherwise the account's
  stands and the device follows, a tie and an unasked account included. So an answer mirrored from one account never
  reaches another: that account is asked. Every feature kept from the device is written and waits until its reply
  lands; after the merge nothing on the device is given signed out. What waited for another account is dropped.
- **A reply** carries what the account stores. The written feature waits no more unless it was answered again here
  since it was sent; every feature then resolves as the merge does, with nothing written, and an answer given signed
  out that the account holds unasked stays given signed out for the next read. A time the server clamped is adopted.
  A reply for an account other than the one waiting changes nothing.
- **Asks.** Coach's send and Talk's press ask while their feature is not on: unasked and off ask alike. The journal's
  open asks, blocking, while Echoes is unasked, so Echoes left off never asks again. An ask names one feature and its
  answer touches that feature only.
- **Choices.** *Turn on* answers on. *Not now* and an ask dismissed (Escape, the backdrop, a swipe) record nothing.
  The blocking ask offers only *Turn on* and *Leave off*, which answers off.
- **Settings** draws a switch per feature, on only where the feature is on: unasked draws off. Turning a switch is a
  person's answer.
