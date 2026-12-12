# The ask before an outside AI — iOS

Status: a proposal awaiting the owner. Nothing here is built.

The boards are in [9 · The ask before an outside AI](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=688-8469)
on the Shell file's iOS page, each Dark and Light:

- the READ ME is 9.0 ([`688:8470`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=688-8470));
- the first ask is 36a–36d ([9.1](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=688-8471));
- Allow and Not now are 37a–37c ([9.2](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=688-8472));
- the Settings row and its page are 38a–38d ([9.3](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=688-8473)).

The sheet is one local component, `AI consent / Sheet` (`688:8475`). Its description and every board's annotations
name the SwiftUI element of each part.

## Why there is an ask

Coach, Talk and Echoes send a person's data to an outside AI:

| Feature | What goes | To |
|---|---|---|
| Coach, in the gym and the roadmap | the question, the conversation, photos, and the log, notes or roadmap the question is about | Anthropic |
| Talk | the voice of a take, streamed as the person speaks | OpenAI |
| Echoes | journal pages, cut into passages after a save | Anthropic |

App Review Guideline 5.1.2(i) says: "You must clearly disclose where personal data will be shared with third
parties, including with third-party AI, and obtain explicit permission before doing so." The owner's direction is
one shared screen for all three, with an Allow button, shown before the first time any of them sends data. A
privacy policy alone is not enough.

## The answer

There is one answer for all three features. It has three states:

- **Unanswered.** Nothing has been sent, and the next use asks.
- **Allowed.** The features work as they do today.
- **Off.** Nothing new is sent.

Unanswered and off behave alike except in one way: Echoes asks on its own once while the answer is unanswered,
and never while it is off.

Signed in, the answer is the account's. Signed out, it is this phone's. At sign-in, an answer the account already
has stands, and the phone follows it. If the account has none, this phone's answer becomes the account's.
Sign-out clears this phone's answer (open question 5).

## The sheet

A `.sheet` in the shell palette with a fitted detent: `.presentationDetents([.height(fitted)])`, about 600 pt,
with `.presentationDragIndicator(.visible)`. At accessibility text sizes (36d) the detent is `.large`. The content
scrolls under Allow and Not now, which stay pinned in `.safeAreaInset(edge: .bottom)`, and each row stacks.

| Part | SwiftUI | Words |
|---|---|---|
| Title | `Text`, `.title.bold()` | *Send to Anthropic and OpenAI?* |
| Line | `Text`, `.body`, ink-dim | *Everything else in Windmill works without them.* |
| Coach row | `LabeledContent { Label("Coach", systemImage: "bubble.left.and.bubble.right") + subtitle }`, value the provider | *Coach* · *Questions, photos, what they’re about* · *Anthropic* |
| Talk row | the same, `mic` | *Talk* · *Your voice, as you speak* · *OpenAI* |
| Echoes row | the same, `quote.opening` | *Echoes* · *Journal pages, after you save* · *Anthropic* |
| Link | `Link` to `https://windmill.works/privacy.html#processors`, with `arrow.up.forward` | *What they keep* |
| Allow | `Button(.glassProminent)`, `.tint(ShellPalette.brand)`, `.controlSize(.large)`, full width | *Allow* |
| Not now | `Button(.glass)`, the same size, last in the reach band | *Not now* |

The three rows sit in one `List(.insetGrouped)` section. They are facts, not controls.

The rules the sheet keeps:

- Nothing is pre-chosen.
- Not now is as large as Allow and as near the thumb.
- Swiping the sheet down is Not now, and there is no xmark.
- What the providers keep stays on the privacy page, one link away. The sheet names only what goes and to whom.
- The sheet always lists all three features, even when one of them cannot run for this person (signed out, or
  without Windmill One). The answer covers all three.

**Motion.** The sheet rises and falls on the system's spring. It has no haptics of its own beyond the system's.

## When each feature asks

The ask comes at the moment of use. It never comes on launch, on a timer or as a banner, and nothing counts
declines.

**Coach (36a).** The ask comes at Send, or at a photo send, while the answer is unanswered or off, and before
anything leaves the phone. Signed out, it comes before the device key is fetched. Roadmap Coach raises the same
sheet, stacked over its own sheet.

**Talk (36b), option (i).** The sheet comes before any take begins:

- A press without a yes starts no take, and the sheet opens when the finger lifts, as sign-in's door does.
- A hold that the sheet takes ends like a lift.
- The ask comes after Talk's checks 1–6 in [Talk — iOS](journal-talk.md) (signed out, offline, a retired build,
  no Windmill One, no funded period, allowance used), and before the system's microphone prompt.
- After Allow, the next press is the first real one.

Option (i) is drawn because consent is a decision, not a step inside a gesture. Opening the microphone on Allow
would surprise the person, and Talk's press logic stays as it is. Talk's own boards are not redrawn.

**Echoes (36c).** Echoes asks once, unprompted: at the first Done on a page with words, while signed in and
unanswered. The sheet rises one beat (0.35 s) after the keyboard has gone, so the save is seen before the ask.
After Not now it never asks again on its own.

## After the answer

| Feature | Allow | Not now, or swipe down |
|---|---|---|
| Coach | The waiting question sends at once, with no second press (37a). | The question stays in the field, unsent (37b). The next Send raises the same sheet. |
| Talk | The next press is the first take: a slow open, then the system's microphone prompt. | The room is as it was. The next press raises the same sheet. |
| Echoes | Echoes derives from each saved page, as today. | Echoes derives nothing for the account, and no count appears in a date row (37c). |

A no leaves gym, journal and roadmap whole. Only these three features wait for a yes.

## Changing it later

**The row (38a, 38d).** You › Settings has a row *Outside AI*, after Connected log: `NavigationLink` with
`LabeledContent` value *On* or *Off*. Signed out, it shows this phone's answer, which is *Off* until asked.

**The page (38b, 38c).** The row pushes a `Form` titled *Outside AI* with three parts:

- `Section { Toggle("Allow", isOn:) }`, tinted by the sheet's `.tint(brand)`;
- `Section("Sent to")`, holding the same three rows;
- the footer link *What they keep*.

When off, the toggle's footer reads *Off: Coach and Talk ask first. Echoes finds nothing new.*

**Turning it off.** The change is immediate, with no confirm. An answer already on its way finishes; nothing new
is sent. Coach and Talk raise the ask at their next press.

**Turning it on.** Coach and Talk work at once, and Echoes catches up with the pages that are due.

## Events

These are proposed for the build, with allowlisted labels only:

- `ai_consent_shown`, with `feature` (`coach`, `talk` or `echoes`);
- `ai_consent_answered`, with `feature` and `answer` (`allow`, `not_now` or `dismissed`);
- `ai_consent_changed`, with `answer` (`on` or `off`) and `where` (`settings`).

## Open questions

1. Separate switches per feature on the Outside AI page? (yes / no)
2. While off, keep showing echoes found before? (keep / hide)
3. Should the server gate Echoes for every account, web included, so the web asks the same? (yes / no)
4. Should Echoes make its one unprompted ask at the first Done signed in? (yes / no)
5. Does sign-out clear this phone's answer? (yes / no)
