# The ask before an outside AI — iOS

Status: a proposal awaiting the owner, redrawn on 2026-12-16 after the owner's rulings of 2026-12-12 and 2026-12-13.
Nothing here is built. The web behaves the same way; [its file](../web/ai-consent.md) gives only what differs.

The boards are in [9 · The ask before an outside AI](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=688-8469)
on the Shell file's iOS page. Each board is drawn Dark and Light.

| Board | What it draws | Dark | Light |
|---|---|---|---|
| 9.0 | READ ME: the rules, the answer by feature, the flow | [`688:8470`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=688-8470) | — |
| 36a | Coach asks first, all three listed, signed out | [`689:8474`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=689-8474) | [`693:9444`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9444) |
| 36b | Talk asks, Talk alone | [`689:8594`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=689-8594) | [`693:9468`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9468) |
| 36c | The journal asks at its first open, blocking | [`689:8674`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=689-8674) | [`693:9482`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9482) |
| 36d | The journal's ask at the largest text (AX5) | [`690:8692`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=690-8692) | [`714:9744`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=714-9744) |
| 37a | Coach, Allow: the question sends | [`692:8733`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=692-8733) | [`693:9493`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9493) |
| 37b | Coach, Not now: the question waits | [`692:8801`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=692-8801) | [`693:9520`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9520) |
| 37c | The journal after Allow | [`692:8869`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=692-8869) | [`693:9542`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9542) |
| 37d | The journal after Don’t allow | [`715:9574`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=715-9574) | [`715:9597`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=715-9597) |
| 38a | You, signed in: the Outside AI row | [`693:8840`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-8840) | [`693:9551`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9551) |
| 38b | The Outside AI page, all on | [`693:9028`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9028) | [`693:9629`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9629) |
| 38c | The Outside AI page, mixed | [`716:9672`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9672) | [`716:9820`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9820) |
| 38d | The Outside AI page, all off | [`716:9743`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9743) | [`716:9891`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9891) |
| 38e | You, signed out: the same row | [`693:8941`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-8941) | [`693:9689`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9689) |

The sheet is one local component set, `AI consent / Sheet`
([`712:9609`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=712-9609)), with the variants
Kind=Ask, Rows=Three; Kind=Ask, Rows=One; and Kind=Blocking, Rows=Three. Its description and every board's NOTE
name the SwiftUI element of each part.

## Why there is an ask

Coach, Talk and Echoes send a person's data to an outside AI service:

| Feature | What it sends |
|---|---|
| Coach, in the gym and the roadmap | questions, the conversation, photos, and the roadmap or the workout log and notes they are about |
| Talk | speech, streamed as the person speaks |
| Echoes | journal pages, after each save |

App Review Guideline 5.1.2(i) says: "You must clearly disclose where personal data will be shared with third
parties, including with third-party AI, and obtain explicit permission before doing so." So each feature says
plainly what it sends, and nothing is sent before a yes.

**No provider is named on any screen.** The ask says *an outside AI service*, and its *Privacy policy* link
opens [`privacy.html#processors`](../../../web/public/privacy.html), which names each provider and what it
receives. The backend can therefore switch providers without an app release. That section of the policy must be
updated, and live, before any provider switch reaches a person's data.

## The answers

Each feature has its own answer: Coach, Talk and Echoes. An answer is in one of three states:

- **Unasked.** Nothing is sent. This is where everyone starts, including people who used Coach or the journal
  before this ships; their next use asks.
- **On.** The feature works as it does today.
- **Off.** Nothing new is sent.

Seven rules make the whole model:

1. One ask serves all three features. It lists the feature that raised it, then every other feature that is
   still unasked, in the order Coach, Talk, Echoes. The journal's ask lists Echoes first.
2. **Allow** turns on every listed feature.
3. **Not now** on Coach's or Talk's ask, or a swipe down, records nothing. The next use asks again.
4. **The journal asks** whenever it opens while Echoes is unasked, so once. The ask blocks, and its refusal is
   **Don’t allow**, which turns every listed feature off.
5. **Off Echoes never asks again.** Off Coach and off Talk ask at their next use, listing themselves and anything
   still unasked. The person is reaching for them, so the ask is the way back.
6. **Settings** has a switch for each feature. Turning one on is that feature's yes; an unasked feature draws off.
7. **Off is immediate.** A request already on its way finishes; nothing new is sent. Echoes found before stay on
   screen and still open.

So a person who says Allow on Coach's first ask has said yes to all three, and the journal never asks. A person
who opens the journal first answers there, and Coach then asks only if Coach was turned off. Talk asks only
signed in and after the journal, so in practice it lists Talk alone.

### Signed in, signed out

Signed in, the answers are the account's. They are account settings, so they follow the person to every phone
and to the web. Signed out, they are this phone's.

- **At sign-in**, feature by feature: where the account has an answer, it stands and the phone follows it.
  Where the account is unasked, the phone's answer becomes the account's.
- **Sign-out keeps the answers.** The phone keeps the answers it showed while signed in (38e).
- **The server honours the account's answers** for anything it does on its own: Echoes derives from a saved page
  only while the account's Echoes is on. Coach and Talk are asked on the device before any request leaves it.

## The sheet

A `.sheet` in the shell palette, `.presentationBackground(ShellPalette.canvas)`, with a fitted detent:
`.presentationDetents([.height(fitted)])`. At accessibility text sizes (36d) the detent is `.large`, and the
content scrolls in a `ScrollView` under the two buttons, which stay pinned in `.safeAreaInset(edge: .bottom)`
behind the system's soft scroll edge.

| Part | SwiftUI | Words |
|---|---|---|
| Title | `Text`, `.title.bold()` | *Send to an outside AI service?* |
| Line | `Text`, `.body`, ink-dim | *The rest of Windmill works without it.* |
| Coach row | `Label { Text(title); Text(subtitle) } icon: { Image(systemName: "bubble.left.and.bubble.right") }` | *Coach* · *Chats and photos, with the roadmap, log or notes they’re about* |
| Talk row | the same, `mic` | *Talk* · *Your voice, as you speak* |
| Echoes row | the same, `quote.opening` | *Echoes* · *Journal pages, after you save* |
| Link | `Link` to `https://windmill.works/privacy.html#processors`, with `arrow.up.forward` | *Privacy policy* |
| Allow | `Button(.glassProminent)`, `.tint(ShellPalette.brand)`, `.controlSize(.large)`, full width | *Allow* |
| Refusal | `Button(.glass)`, the same size, last in the reach band | *Not now* (Ask) · *Don’t allow* (Blocking) |

The rows sit in one `List(.insetGrouped)` `Section`. They are facts, not controls. At AX5 each subtitle wraps
under its title, and the link ends the scrolled content.

**Kind=Ask** (Coach, Talk): `.presentationDragIndicator(.visible)`. A swipe down is Not now. There is no xmark.

**Kind=Blocking** (the journal): `.interactiveDismissDisabled()`, `.presentationDragIndicator(.hidden)`, no
xmark and no toolbar. The dimmed journal under it takes no touch. Only Allow or Don’t allow closes it.

The rules the sheet keeps:

- Nothing is pre-chosen.
- The refusal is as large as Allow and sits last, nearest the thumb.
- No provider and no retention sentence is on screen; both live in the privacy policy, one tap away.

**Motion.** The sheet rises and falls on the system's spring. The journal's sheet rises with the journal under
the system dim. There are no haptics beyond the system's.

## When each feature asks

The ask comes at the moment of use. It never comes on launch, on a timer or as a banner, and nothing counts
refusals.

**Coach (36a).** At Send, or at a photo send, while Coach is not on, and before anything leaves the phone. Signed
out, it comes before the device key is fetched. Roadmap Coach raises the same sheet, stacked over its own sheet;
a shared roadmap opened from a link asks the same way from its cover. The iPhone's first release has no public
gallery, so no gallery entry is drawn.

**Talk (36b), option (i).** The sheet comes before any take begins:

- A press while Talk is not on starts no take and opens no microphone. The sheet opens when the finger lifts, as
  sign-in's door does.
- A hold that the sheet takes ends like a lift.
- The ask comes after Talk's checks 1–6 in [Talk — iOS](journal-talk.md) (signed out, offline, a retired build,
  no Windmill One, no funded period, allowance used), and before the system's microphone prompt.
- After Allow, the next press is the first real one: a slow open, then the system's microphone prompt.

Option (i) is drawn because consent is a decision, not a step inside a gesture. Talk's own boards are not
redrawn.

**The journal (36c, 36d).** As the journal opens while Echoes is unasked: on the first open, on a new phone
signed out, or on the first open after this ships for someone who wrote before. It does not ask when the account
already answered on another device or on the web, or when Allow on Coach's ask turned Echoes on. It comes before
first open's ink notes (05.8P), which draw in after the answer.

## After the answer

| Ask | Allow | Refusal |
|---|---|---|
| Coach | Every listed feature turns on. The waiting question sends at once, with no second press (37a). | *Not now* or a swipe: the question stays in the field, unsent (37b). Nothing is recorded; the next Send asks again. |
| Talk | Talk turns on. The next press is the first take. | *Not now* or a swipe: the room is as it was. The next press asks again. |
| The journal | Every listed feature turns on. The journal is as it always is; each saved page gets its echoes, and a day's count appears in its date row once they are found (37c). | *Don’t allow*: every listed feature turns off. The journal opens at once, whole. Today's page saves and syncs but gets no count; earlier counts stay and still open (37d). |

A no leaves the gym, the journal and the roadmap whole. Only the three features wait for a yes.

## Changing it later

**The row (38a, 38e).** You › Settings has a row *Outside AI*, after Connected log:
`NavigationLink { LabeledContent("Outside AI") { HStack of symbols } }`. The value is the symbols of the features
that are on, in `.secondary`: `bubble.left.and.bubble.right` for Coach, `mic` for Talk, `quote.opening` for
Echoes. When none is on, the value is `Text("Off")`. VoiceOver reads the value as words, for example "Coach and
Talk on". Signed out, the row holds this phone's answers.

**The page (38b, 38c, 38d).** The row pushes `OutsideAIView`, titled *Outside AI* inline:

- `Form { Section { … } footer: { Link("Privacy policy") } }`, `.tint(ShellPalette.brand)`;
- three `Toggle(isOn:) { Label { Text(title); Text(subtitle) } icon: { Image(systemName:) } }`, one each for
  *Coach*, *Talk* and *Echoes*, with the sheet's subtitles.

There is no explanatory footer: what is sent is each row's subtitle, and who receives it is the policy.

**A flip** is saved at once, with no confirm and no Save.

- **Off:** immediate. Coach and Talk ask at their next use; Echoes derives nothing new and never asks again;
  earlier echoes stay.
- **On:** works at once. Echoes catches up with the pages that are due.

## Events

These are proposed for the build, with allowlisted labels only:

- `ai_consent_shown`, with `feature` (`coach`, `talk` or `echoes`: the feature that raised the ask) and `listed`
  (`1`, `2` or `3`);
- `ai_consent_answered`, with `feature` and `answer` (`allow`, `not_now`, `dismissed` or `dont_allow`);
- `ai_consent_changed`, with `feature`, `to` (`on` or `off`) and `where` (`ask` or `settings`), sent once for each
  feature whose answer changed.

## Open questions

1. Should Allow on Coach's first ask also turn on Talk and Echoes, so the journal does not ask? (yes / no)
   Recommended and drawn: yes. The ask lists all three, and a shared screen whose Allow covered only one of its
   rows would mislead. With no, Allow turns on the raising feature alone, every ask lists one feature, and the
   shared screen becomes three.
