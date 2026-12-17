# Turning on an AI feature — Web

Status: ✅ Ready for dev, approved by the owner on 2026-12-16. Drawn that day and redrawn after the owner's answer
that each ask names only the feature that asks, then in the owner's "Turn on" wording.

The web behaves as the iPhone does (owner ruling Q3, 2026-12-13). It shows the same ask at the same moments,
with the same words, the same per-feature answers and the same three switches. There is no server-only gate.
The model, the words and the events are [the iPhone's](../ios/ai-consent.md): each ask names one feature, and its
answer touches that feature only. This file holds only what differs on the web.

The boards are in [9W · Turning on an AI feature · web](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=721-2716)
on the Shell file's Web page. Each board is drawn Night and Day, and each NOTE names the HTML element of every part.

| Board | What it draws | Size | Night | Day |
|---|---|---|---|---|
| 9W.0 | READ ME: the model, what differs, the flow | — | [`721:2717`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=721-2717) | — |
| 36Wa | Coach asks on a public roadmap, signed out: the Coach row alone | 1440 | [`722:2749`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=722-2749) | [`723:2964`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=723-2964) |
| 36Wb | The same ask as a bottom sheet over roadmap Coach | 390 | [`722:2857`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=722-2857) | [`723:3009`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=723-3009) |
| 36Wc | The journal asks about Echoes at its first open, blocking | 1280 | [`722:2925`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=722-2925) | [`723:3038`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=723-3038) |
| 36Wd | The journal's ask as a bottom sheet | 390 | [`722:2996`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=722-2996) | [`723:3075`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=723-3075) |
| 37Wa | Coach, Turn on: the question goes | 390 | [`724:3110`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-3110) | [`724:3315`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-3315) |
| 37Wb | Coach, Not now: the question waits | 390 | [`724:3139`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-3139) | [`724:3339`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-3339) |
| 37Wc | The journal after Turn on: a new echo under today's page | 1280 | [`724:3171`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-3171) | [`724:3368`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-3368) |
| 37Wd | The journal after Leave off: the earlier echo stays | 1280 | [`724:3214`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-3214) | [`724:3410`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-3410) |
| 38Wa | Settings › AI & connections › AI services, signed in, mixed | 1440 | [`724:12496`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-12496) | [`724:13008`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-13008) |
| 38Wb | Settings signed out: AI & connections with AI services only, all off | 390 | [`724:12682`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-12682) | [`724:13047`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=724-13047) |

The dialog is one local component set, `AI consent / Dialog`
([`721:2858`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=721-2858)), with six variants:
Kind=Ask, Feature=Coach; Kind=Ask, Feature=Talk; and Kind=Blocking, Feature=Echoes, each at Layout=Centered and
Layout=Sheet. It is built from the library Button (md, Primary and Secondary) and the Instrument icons. The Settings boards
reuse the shipped Settings row, Group label and Ctl / Switch from
[Settings and Connect AI tools](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=458-686).

## What differs

**The dialog.** A `<dialog>` opened with `showModal()`, labelled by its `<h2>` and described by its `<p>`.

- Focus lands on the `<h2>` (`tabindex="-1"`), so neither button is pre-chosen. Tab reaches *Privacy policy*,
  then the refusal, then *Turn on*.
- The asking feature is the one `<li>` of a `<ul>`, a fact, not an input. Its icon is `aria-hidden`, from the
  Instrument set: `messages-square` for Coach, `mic` for Talk and `quote` for Echoes. Coach takes `messages-square`
  because the shipped web has no single Coach glyph (the roadmap's Coach verb is `Sparkle`, the gym's Coach button
  is `MessagesSquare`), and `messages-square` matches the gym and the iPhone's two bubbles. The roadmap's verb keeps
  its sparkle.
- *Privacy policy* is `<a href="/privacy.html#processors" target="_blank" rel="noopener">`.

**Two widths.**

| Width | Shape | Buttons |
|---|---|---|
| 640 px and wider | centred, 440 px wide, over `::backdrop` | one row, equal width, the refusal then *Turn on* at the row's end |
| below 640 px | a bottom sheet, full width, top corners `radius/frame`, no drag handle | stacked, *Turn on* over the refusal, so the refusal sits nearest the thumb |

**Closing it.**

- **Ask** (Coach, Talk): Escape (the dialog's `cancel` event) and a click on `::backdrop` act as *Not now*. The web
  has no swipe, so the bottom sheet draws no handle.
- **Blocking** (the journal): the `cancel` event is prevented, so Escape does nothing. `::backdrop` takes no click,
  there is no close button, and the journal under it is `inert` until an answer.
- The buttons close the dialog with the answer as its return value: `dialog.close("turn_on")`, `"not_now"` or
  `"leave_off"`. Escape and a backdrop click close it with an empty return value, read as *Not now*. After either,
  focus returns to Coach's `<textarea>`, with the question still in it, or to the Talk button.

**Motion.** The backdrop fades in over 150 ms and the dialog rises 8 px as it fades. With
`prefers-reduced-motion`, it only fades.

**Where Coach asks.** At Send in gym Coach, in roadmap Coach and on a public roadmap from the gallery, signed in
or out (36Wa). While the ask is on its way or stands, Send is disabled and `aria-busy`, so a second Enter waits with it. The gallery stays on the web, so the web's Coach ask also covers Coach on a public roadmap signed
out; the iPhone's first release has no gallery.

**Where Talk asks.** At the press on the journal rail's Talk button, as on the iPhone, option (i). A press while
Talk is off starts no take and opens no microphone. The dialog opens when the pointer lifts, and a hold that the
dialog takes ends like a lift. After *Turn on*, the next press is the first take, then the browser's microphone
prompt. Talk's checks in [Talk — Web Journal](journal-talk.md) run first. Talk's own boards are not redrawn.

**Where the journal asks.** As the journal mounts while Echoes is unasked, whatever Coach and Talk hold, before
first-run's empty page takes input (36Wc). While the account's first read is on its way and this browser holds Echoes
unasked, the journal is `inert`; the read then raises the ask or lets the journal take input. The web journal shows an echo as a passage under its page, not as a count, so 37Wc and 37Wd draw the
passage: a new one after *Turn on*; after *Leave off*, none under today's page and the earlier one still in place.

**Where the answers live.**

- **Signed in:** they are the account's. A flip or an answer is an account write, so the iPhone shows the same.
- **Signed out:** they are this browser's, in `localStorage`.

At sign-in, feature by feature, the account's answer stands. Where the account is unasked, only an answer given in
this browser while signed out becomes the account's; one the browser kept from another account stays for signed-out
use and never enters this one, which is asked. At a sign-in, until the account's answers are read, that kept answer
decides nothing: the feature asks. A page that opens on the session this browser last read keeps its answers, so an
offline reload asks nothing again. Sign-out keeps them.

An answer given signed in that has not reached its account when another account signs in here is let go, since the
first account's session is gone: the browser sends `ai_consent_dropped` for it and writes it nowhere.

**Settings.**

- **Signed in (38Wa):** AI & connections gains a group after AI allowance and before Connected tools. Its Group
  label is an `<h3 id="ai-services">` reading *AI services*, with no count. Under it, the three Settings rows are a
  `<ul>`. Each row has its feature's Instrument icon as Mark, the sheet's title and subtitle, and the shipped Ctl / Switch
  as Control: the design system's `Switch`, a checkbox with `role="switch"`, labelled by the row. Under the group is the *Privacy policy* link.
  The section's purpose line becomes *Your AI allowance, the AI services Coach, Talk and Echoes use, and the tools
  that reach your account.*
- **Signed out (38Wb):** Settings gains an AI & connections section holding only AI services, with the purpose line
  *The AI services Coach, Talk and Echoes use in this browser.*
- A switch flips with its own transition and is saved at once, with no confirm and no Save. An unasked feature
  draws off.

## Words

The iPhone's, letter for letter, plus the two Settings purpose lines above:

- *Turn on Coach?* · *Turn on Talk?* · *Turn on echoes?*
- *It works with an AI service we use. Everything else works without it.*
- *Coach* · *Chats and photos, with the roadmap, log or notes they’re about*
- *Talk* · *Your voice, as you speak*
- *Echoes* · *Journal pages, after you save*
- *Privacy policy*
- *Turn on* · *Not now* · *Leave off*
- *AI services*

## Events

The iPhone's three events, with the same labels: `ai_consent_shown`, `ai_consent_answered` and
`ai_consent_changed`. On the web, Escape and a backdrop click send `answer` `dismissed`, and a backdrop click is a
press and a lift both outside the dialog's box. The web adds `ai_consent_dropped` with `feature` for an answer let go
at another account's sign-in.

## Open questions

None.
