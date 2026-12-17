# Turning on an AI feature — iOS

Status: ✅ Ready for dev, approved by the owner on 2026-12-16, after the owner's rulings of 2026-12-12,
2026-12-13 and 2026-12-16, in the owner's "Turn on" wording. The web behaves the same
way; [its file](../web/ai-consent.md) gives only what differs.

The boards are in [9 · Turning on an AI feature](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=688-8469)
on the Shell file's iOS page. Each board is drawn Dark and Light.

| Board | What it draws | Dark | Light |
|---|---|---|---|
| 9.0 | READ ME: the rules, the answer by feature, the flow | [`688:8470`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=688-8470) | — |
| 36a | Coach asks: the Coach row alone, signed out | [`689:8474`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=689-8474) | [`693:9444`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9444) |
| 36b | Talk asks: the Talk row alone | [`689:8594`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=689-8594) | [`693:9468`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9468) |
| 36c | The journal asks about Echoes at its first open, blocking | [`689:8674`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=689-8674) | [`693:9482`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9482) |
| 36d | The journal's ask at the largest text (AX5) | [`690:8692`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=690-8692) | [`714:9744`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=714-9744) |
| 37a | Coach, Turn on: the question goes | [`692:8733`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=692-8733) | [`693:9493`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9493) |
| 37b | Coach, Not now: the question waits | [`692:8801`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=692-8801) | [`693:9520`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9520) |
| 37c | The journal after Turn on | [`692:8869`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=692-8869) | [`693:9542`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9542) |
| 37d | The journal after Leave off | [`715:9574`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=715-9574) | [`715:9597`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=715-9597) |
| 38a | You, signed in: the AI services row | [`693:8840`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-8840) | [`693:9551`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9551) |
| 38b | The AI services page, all on | [`693:9028`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9028) | [`693:9629`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9629) |
| 38c | The AI services page, mixed | [`716:9672`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9672) | [`716:9820`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9820) |
| 38d | The AI services page, all off | [`716:9743`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9743) | [`716:9891`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9891) |
| 38e | You, signed out: the same row | [`693:8941`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-8941) | [`693:9689`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9689) |

The sheet is one local component set, `AI consent / Sheet`
([`712:9609`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=712-9609)), with three variants:
Kind=Ask, Feature=Coach; Kind=Ask, Feature=Talk; and Kind=Blocking, Feature=Echoes. Its description and every
board's NOTE name the SwiftUI element of each part.

## Why there is an ask

Coach, Talk and Echoes share a person's data with an AI service we use:

| Feature | What it shares |
|---|---|
| Coach, in the gym and the roadmap | questions, the conversation, photos, and the roadmap or the workout log and notes they are about |
| Talk | speech, streamed as the person speaks |
| Echoes | journal pages, after each save |

App Review Guideline 5.1.2(i) says: "You must clearly disclose where personal data will be shared with third
parties, including with third-party AI, and obtain explicit permission before doing so." So the ask keeps three
facts in view: the row says what the feature shares, the line says that an AI service we use receives it, and the
*Privacy policy* link names the companies. Nothing is shared before the person turns the feature on.

**No company is named on any screen.** The *Privacy policy* link opens
[`privacy.html#processors`](../../../web/public/privacy.html), which names each service and what it receives. The
backend can therefore change service without an app release. That section of the policy must be updated, and
live, before any change of service reaches a person's data.

## The answers

Each feature has its own answer: Coach, Talk and Echoes. An answer is in one of three states:

- **Unasked.** Nothing is shared. This is where everyone starts, including people who used Coach or the journal
  before this ships; their next use asks.
- **On.** The feature works as it does today.
- **Off.** Nothing new is shared.

Six rules make the whole model:

1. **Each ask names one feature,** the one that asks, and its answer touches that feature only. A sheet whose
   *Turn on* covered more than it named would mislead.
2. **Coach and Talk** ask at their use while they are off: *Turn on* or *Not now*. *Turn on* switches that feature
   on. *Not now*, or a swipe down, records nothing, and the next use asks again. At their use, unasked and off
   behave alike.
3. **The journal** asks about echoes whenever it opens while Echoes is unasked, so once, whatever Coach and Talk
   hold. The ask blocks: *Turn on* or *Leave off*. *Turn on* switches Echoes on; *Leave off* records it off.
4. **Echoes left off never asks again.** The person turns it on in Settings.
5. **Settings** has a switch for each feature. Turning one on is that feature's yes; an unasked feature draws off.
6. **Off is immediate.** A request already on its way finishes; nothing new is shared. Echoes found before stay on
   screen and still open.

### Signed in, signed out

Signed in, the answers are the account's. They are account settings, so they follow the person to every phone
and to the web. Signed out, they are this phone's.

- **The moment an account signs in**, the phone keeps only the answers given on it signed out; every other feature
  stands unasked until the account's answers are read, so a returning person may be asked again, never answered for.
- **At sign-in**, feature by feature: where the account has an answer, it stands and the phone follows it.
  Where the account is unasked, only an answer the person gave on this phone while signed out becomes the account's.
  An answer the phone kept from another account stays for signed-out use but never enters this one, which is asked.
- **Sign-out keeps the answers.** The phone keeps the answers it showed while signed in (38e).
- **An answer that has not reached its account** when another account signs in is let go: it is written nowhere,
  and the phone sends `ai_consent_dropped` for it.
- **The server honours the account's answers** for anything it does on its own: Echoes reads a saved page only
  while the account's Echoes is on. Coach and Talk are asked on the device before any request leaves it.

## The sheet

A `.sheet` in the shell palette, `.presentationBackground(ShellPalette.canvas)`, with a fitted detent:
`.presentationDetents([.height(fitted)])`. At accessibility text sizes (36d) the detent is `.large`, and the
content scrolls in a `ScrollView` under the two buttons, which stay pinned in `.safeAreaInset(edge: .bottom)`
behind the system's soft scroll edge.

| Part | SwiftUI | Words |
|---|---|---|
| Title | `Text`, `.title.bold()` | *Turn on Coach?* · *Turn on Talk?* · *Turn on echoes?* |
| Line | `Text`, `.body`, ink-dim | *It works with an AI service we use. Everything else works without it.* |
| Row | one `Label { Text(title); Text(subtitle) } icon: { Image(systemName:) }`, the asking feature's | see below |
| Link | `Link` to `https://windmill.works/privacy.html#processors`, with `arrow.up.forward` | *Privacy policy* |
| Yes | `Button(.glassProminent)`, `.tint(ShellPalette.brand)`, `.controlSize(.large)`, full width | *Turn on* |
| Refusal | `Button(.glass)`, the same size, last in the reach band | *Not now* (Ask) · *Leave off* (Blocking) |

| Variant | Symbol | Row title | Row subtitle |
|---|---|---|---|
| Kind=Ask, Feature=Coach | `bubble.left.and.bubble.right` | *Coach* | *Chats and photos, with the roadmap, log or notes they’re about* |
| Kind=Ask, Feature=Talk | `mic` | *Talk* | *Your voice, as you speak* |
| Kind=Blocking, Feature=Echoes | `quote.opening` | *Echoes* | *Journal pages, after you save* |

The row sits alone in one `List(.insetGrouped)` `Section`. It is a fact, not a control. Its symbol draws in ink,
as it does on the AI services page.

**At AX5 (36d)** the title takes two lines and the line five, so the row's subtitle meets the soft scroll edge
and the *Privacy policy* link sits below the fold, one scroll down. The words are not shortened for it: the
buttons stay pinned, and the link is reached as any scrolled content is.

**Kind=Ask** (Coach, Talk): `.presentationDragIndicator(.visible)`. A swipe down is *Not now*. There is no xmark.

**Kind=Blocking** (the journal): `.interactiveDismissDisabled()`, `.presentationDragIndicator(.hidden)`, no
xmark and no toolbar. The dimmed journal under it takes no touch. Only *Turn on* or *Leave off* closes it.

The rules the sheet keeps:

- Nothing is pre-chosen.
- The refusal is as large as *Turn on* and sits last, nearest the thumb.
- No company and no retention sentence is on screen; both live in the privacy policy, one tap away.

**Motion.** The sheet rises and falls on the system's spring. The journal's sheet rises with the journal under
the system dim. There are no haptics beyond the system's.

## Words

The owner's wording of 2026-12-16, in [the voice](../communication.md#voice): the person is the subject and
acts, the words are plain, and nothing frightens.

- **The title asks to turn the feature on.** The person switches on something of theirs; no screen asks them to
  send anything away. Each title names its own feature: *Turn on Coach?*, *Turn on Talk?*, *Turn on echoes?*
  The journal's title says *echoes* in lower case, as the journal speaks of the passages; the row and the switch
  name the feature *Echoes*.
- **The line holds the disclosure and the reassurance.** *It works with an AI service we use* says that a third
  party receives what the row lists, without naming it. *Everything else works without it* is true by rule 6 and
  by [After the answer](#after-the-answer). It is the product's one first-person *we*, the exception
  [Voice](../communication.md#voice) names: the service is Windmill's choice, not the person's, so Windmill is the
  honest subject.
- **The buttons.** *Turn on* repeats the title's verb. *Not now* records nothing. *Leave off* is the journal's
  clear, final refusal: it says what stays true, and asks nothing again.
- **Settings is *AI services*:** the services the features use, with a switch each.
- Never on screen: a company's name, a retention period, or a word that casts the service as more than a
  service Windmill uses.

## When each feature asks

The ask comes at the moment of use. It never comes on launch, on a timer or as a banner, and nothing counts
refusals.

**Coach (36a).** At Send, or at a photo send, while Coach is off, and before anything leaves the phone. Signed
out, it comes before the device key is fetched. Roadmap Coach raises the same sheet, stacked over its own sheet;
a shared roadmap opened from a link asks the same way from its cover. The iPhone's first release has no public
gallery, so no gallery entry is drawn.

**Talk (36b), option (i).** The sheet comes before any take begins:

- A press while Talk is off starts no take and opens no microphone. The sheet opens when the finger lifts, as
  sign-in's door does.
- A hold that the sheet takes ends like a lift.
- The ask comes after Talk's checks 1–6 in [Talk — iOS](journal-talk.md) (signed out, offline, a retired build,
  no Windmill One, no funded period, allowance used), and before the system's microphone prompt.
- After *Turn on*, the next press is the first real one: a slow open, then the system's microphone prompt.

Option (i) is drawn because consent is a decision, not a step inside a gesture. Talk's own boards are not
redrawn.

**The journal (36c, 36d).** As the journal opens while Echoes is unasked, whatever Coach and Talk hold: on the
first open, on a new phone signed out, or on the first open after this ships for someone who wrote before. It does
not ask when the account already answered about Echoes on another device or on the web. It comes before first
open's ink notes (05.8P), which draw in after the answer.

## After the answer

| Ask | Turn on | Refusal |
|---|---|---|
| Coach | Coach switches on. The waiting question goes at once, with no second press (37a). | *Not now* or a swipe: the question stays in the field, unsent (37b). Nothing is recorded; the next Send asks again. |
| Talk | Talk switches on. The next press is the first take. | *Not now* or a swipe: the room is as it was. The next press asks again. |
| The journal | Echoes switches on. The journal is as it always is; each saved page gets its echoes, and a day's count appears in its date row once they are found (37c). | *Leave off*: Echoes stays off. The journal opens at once, whole. Today's page saves and syncs but gets no count; earlier counts stay and still open (37d). |

No answer touches another feature. A no leaves the gym, the journal and the roadmap whole; only the feature that
asked waits for a yes.

## Changing it later

**The row (38a, 38e).** You › Settings has a row *AI services*, after Connected log:
`NavigationLink { LabeledContent("AI services") { HStack of symbols } }`. The value is the symbols of the features
that are on, in `.secondary`: `bubble.left.and.bubble.right` for Coach, `mic` for Talk, `quote.opening` for
Echoes. When none is on, the value is `Text("Off")`. VoiceOver reads the row as words, for example "AI services,
Coach and Talk on". Signed out, the row holds this phone's answers.

**The page (38b, 38c, 38d).** The row pushes `AIServicesView`, titled *AI services* inline:

- `Form { Section { … } footer: { Link("Privacy policy") } }`, `.tint(ShellPalette.brand)`;
- three `Toggle(isOn:) { Label { Text(title); Text(subtitle) } icon: { Image(systemName:) } }`, one each for
  *Coach*, *Talk* and *Echoes*, with the sheet's subtitles;
- the three symbols draw in ink, `.foregroundStyle(.primary)`, so the switches carry the only tint.

There is no explanatory footer: what is shared is each row's subtitle, and who receives it is the policy.

**A flip** is saved at once, with no confirm and no Save.

- **Off:** immediate. Coach and Talk raise their own ask at their next use; Echoes finds nothing new and never
  asks again; earlier echoes stay.
- **On:** works at once. Echoes catches up with the pages that are due.

## Events

These are proposed for the build, with allowlisted labels only. The answer labels follow the buttons:

- `ai_consent_shown`, with `feature` (`coach`, `talk` or `echoes`);
- `ai_consent_answered`, with `feature` and `answer` (`turn_on`, `not_now`, `dismissed` or `leave_off`);
  `dismissed` is a swipe down, which acts as *Not now*;
- `ai_consent_changed`, with `feature`, `to` (`on` or `off`) and `where` (`ask` or `settings`).

## Open questions

None. The owner approved the boards on 2026-12-16; Voice names the line's *we* as its one exception.
