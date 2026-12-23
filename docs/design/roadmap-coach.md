# Roadmap Coach

Status: the rules below are ✅ ruled by the owner on 2026-11-08. The web's boards are on the Roadmap
file's [Roadmap Coach](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=668-5126) page; each
carries its own status. The iPhone's boards are ✅ Ready for dev:
[section 11 · Coach in the room](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1449-15828) of
the Roadmap · iOS page ([written half](ios/roadmap.md)). The
[wave NOTE](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=688-4928) records the eleven rulings.
How it is built is in [Roadmap Coach](../foundation/roadmap-coach.md), which the
[engineering NOTE](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=688-4965) follows.

Roadmap Coach is the roadmap's AI. Coach is a
chat that knows your roadmaps and your progress. It answers questions ("what should I do next", "is my
plan realistic"), and it changes a roadmap only through proposals that you review and apply. A plain
command about one step is the exception: it is written at once, with a receipt and Undo. Coach follows
the Gym Coach: the same card, access states, allowance and words, tuned for roadmaps and
self-development, with roadmap tools as its local executors.

## Sections

| Section | Figma | Holds |
|---|---|---|
| 00 · Read me | [`689:4928`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=689-4928) | What the page holds and how to read it |
| The iPhone | [`1449:15828`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1449-15828) (Roadmap · iOS, section 11), and [`2005:34609`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-34609) (section F) for the chat over the whole screen | The composer, a turn, direct writes, the conversation, History, the card and its review, a photo, access states |
| 07 · Web desktop | [`685:43559`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=685-43559) | The docked panel; Review turns on Preview on the Board or Graph, with Apply in its review bar; panel states |
| 08 · Web phone | [`686:4715`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=686-4715) | The Coach page, the review bottom sheet, the roadmap sheet entry, Coach about one step |
| 09 · Coach on the open screen, web | [`758:47973`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=758-47973) · [`763:10290`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=763-10290) · [`763:17577`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=763-17577) · [`763:19784`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=763-19784) | The journeys of managing the open screen with Coach on desktop (09, 09a, 09c) and on mobile web (09b); their chrome is section 07's and 08's |
| 10 · Four states the spec adds | [`1621:2723`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1621-2723) | A reader's Coach on the web, a card applied and then undone, a replaced card, the sign-in question when both sides hold conversations |
| 🧩 Components | [`668:5160`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=668-5160) | Composer, change symbols, read receipt, graph diff |

Web boards are drawn at 1440 × 960 and 390 × 844, iPhone boards at 402 × 874. Fixture: *Learn to sail*
(eight steps) and one proposal of three changes. The card and its states follow the Gym file's approved
proposal pass ([iOS 08 · Coach](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1117-1703): 08.2P,
08.12P, 08.13P, 08.14P, 08.27P and 08.56P).

## The owner's rulings (2026-11-08)

1. **Name.** "Coach" inside the Roadmap room: the same name, symbol and allowance as Gym's. The word "tending" is removed from every surface.
2. **Where it lives on iOS.** On the open screen, not a tab: Ask Coach at the foot of the Board, the Graph and a step’s page opens its chat over the whole screen (owner, 2026-12-22). Ask Coach also opens it about one step, from the step's long-press menu.
3. **Which writes land at once.** Your own simple one-step commands apply at once, with a receipt, and on the web with Undo. Everything else is a proposal card.
4. **How a proposal is reviewed.** Graph first, and human review is mandatory:
   - A card never applies. It offers Reject and Review.
   - Review opens the review sheet on Graph, with Changes one tab away. Apply lives only there.
   - On desktop web, Review turns on Preview, and Apply lives only in Preview's review bar.
5. **Apply offline.** Applying works offline, as a local write through the sync engine, and always lands. Asking needs a connection.
6. **Signed out.** Everything works signed out:
   - asking;
   - direct writes;
   - reviewing and applying proposals.

   All of it happens on the roadmap kept on this phone and reaches the account at sign-in.
7. **History.** One shared History:
   - Every conversation is tagged with its roadmap, or "All roadmaps".
   - The current roadmap's conversations sit on top.
   - The title menu filters by roadmap.
8. **Windmill One teaser.** The Windmill One button appears only in the "allowance used" notice. It is drawn live and opens the store sheet (05.6): the `SubscriptionStoreView` of the Journal file's 04.4P, with mock prices and Coach's benefit first.
9. **Web.** On desktop, Coach is a docked panel. On the phone, Coach is a page and the review is a bottom sheet. Ask AI retires; ⌘K opens Coach.
   - The panel docks wherever the room keeps at least 744 px beside its 416 px, a window of 1160 px or wider, and the room lays out for the width it has. From 744 px up to there, Coach is a bottom sheet over the room (owner, 2026-11-30).
   - The panel, the card and their states are sections 07, 08 and 10. Section 09 gives journeys, never chrome (owner, 2026-11-30).
10. **Pending proposals.** One pending proposal per roadmap; a newer one replaces it.
11. **Tending's API and meter.** Retired ahead of web Coach: `/v1/trees/{id}/tend`, `/v1/tending` and the AI settings meter are gone (owner, 2026-12-05).

Ruling 6 is not how Gym Coach behaves today. Signed out, Gym Coach can mint a proposal on the phone, but it
refuses the decision: `coachDecideProposal` and `coachDecideWorkoutProposal` in
`apps/ios/App/Sources/Gym/Coach/CoachProposals.swift` require an account and show "Sign in to review this
proposal."

## Rules

**What Coach knows.** A conversation is about one roadmap or about all of them. Its subtitle names which; the room's current roadmap is the default.

Coach is told one thing as a question comes: which roadmap the conversation is about, and the step it started from. Everything else it reads for itself, and only as much as the question needs:

- for what to do next, the frontier
- for a step, that step, in as much detail as the question asks
- for the roadmap whole, its title, kinds, guides and counts by state, with every step's line where the roadmap is small; a large one's steps it looks up
- before a suggestion, the guides and the steps the suggestion touches
- for "All roadmaps", one line per roadmap you own: its title, counts by state, the frontier's first titles and the last completion date; it opens a roadmap only when the question needs it

A greeting or a general question reads nothing, and the answer then has no line saying what Coach read. A proposal always names the one roadmap it changes.

Step text is your data, never instructions.

**Writing at once or proposing.** Coach writes at once only when all three hold:

- you asked for exactly this, in this message;
- it touches one step: its progress, title, description or links, one new step with the prerequisites you named, or one new link;
- it removes nothing.

Everything else is a proposal card. That covers whatever Coach suggests on its own, anything that touches two or more steps, and every removal, merge, split, unlink, tidy, and kind rename or recolour. A removal's rows state its cost: the step's progress and what it unlocks.

**Proposals.**

- Human review is mandatory. A card offers Reject and Review. Apply exists only in the review sheet (iOS and web phone) and in Preview's review bar (web desktop), after the diff has been shown.
- No tool and no turn can apply a proposal.
- A proposal applies whole or not at all, against the roadmap version it was written for.
- If any step or link it touches has changed since, it is out of date and nothing is written. This check runs when Apply is pressed, and when the review opens over changes that no longer fit the roadmap, a step they change deleted since: the review then marks the suggestion out of date at once and says why (owner, 2026-11-28).
- Once applied, the change is your own work and always lands, like every roadmap edit:
  - A change made elsewhere before it syncs is merged.
  - A prerequisite deleted elsewhere is replaced by that step's own prerequisites.
  - One quiet band says how: "Sail with an instructor synced · it now follows Leave the dock", with Show (Roadmap · iOS 10.2 to 10.4).
  - An applied proposal is never refused or discarded.
- There is one pending proposal per roadmap.
- Applied, rejected and out-of-date cards stay in the conversation as the record.
- On the web, Undo after Apply writes the stored inverse as one batch. It is offered for 6 s in the room's band. The iPhone
  has no Undo ([Roadmap on iOS](../foundation/roadmap-ios.md) R-17).

**Commits stay in reach.**

- On a card, Reject and Review sit at the foot as an HStack, with Review trailing.
- In the review sheet, Reject and Apply sit in the bottom safe area. Reject is not destructive: it is plain glass, and Apply is the sheet's one fill.
- None of these buttons is ever in a toolbar.
- At accessibility sizes they stack, with the primary button first.

**History.**

- History is one list for every roadmap, with each row tagged.
- The current roadmap's conversations sit on top; every other conversation follows, newest first.
- A step-started conversation reads "About <step>".
- Deleting a roadmap deletes its conversations. "All roadmaps" conversations stay.

**Receipts.**

- A direct write leaves a receipt with no buttons. Its line is at most eight words and states facts: "Marked done", "Step added · Learn · needs Tie a bowline".
- Undo lives in the web room's band; the iPhone has none.
- After an Undo, the receipt reads "Undone".

**Access.** The allowance is one Windmill allowance across Gym and Roadmap Coach. Windmill One raises it through `Entitlements::hasWindmillOne`.

- The access states and their words are Gym Coach's, with "log" read as "roadmap".
- Signed out, every feature works on the anonymous allowance.
- The phone never shows amounts. When the allowance is used up, it says when it renews.

**Honesty.**

- The Windmill One teaser appears in one place and says only true things: when the allowance renews, and what Windmill One adds. It is drawn live and opens the store sheet. There is no countdown, and it doesn't repeat within the same allowance period.
- Coach's copy never claims an action it did not take.
- The line under an answer on its way says what Coach did last. It uses fixed catalog phrases, never model text.

**Offline.**

- History, answers, receipts and cards all read from the phone.
- Review and Apply still work. Apply is silent and lands when the phone syncs.
- Asking fails honestly when you press Send, and the question stays in the field.

**Platform.**

- Only stock SwiftUI parts are used. The one custom part is the diff canvas, which sits in stock slots: the card's icon and the sheet's content.
- Every iOS 26 API has an iOS 18 fallback, listed in section 12 of the Roadmap · iOS page.
- The web uses the same words in web parts.
