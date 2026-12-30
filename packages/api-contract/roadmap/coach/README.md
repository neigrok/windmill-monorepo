# roadmap/coach

The words the model reads in a Roadmap Coach turn ([Roadmap Coach](../../../../docs/foundation/roadmap-coach.md) §8,
R-8). They hold no secret, and a person can read them here. The iPhone's App carries this folder as it is, as a resource its
Coach profile reads, and the web's profile imports its files. Every turn pays for these words, so one that tells the model
nothing it acts on is left out, and a rule is said once: here where it holds for every ability, in `../catalog.json` where it
is one ability's own.

| File | What it holds |
|---|---|
| `prompt.md` | The system prompt of a turn, byte for byte. |
| `new-step.md` | What a turn asked from the New step form reads after the prompt (§8). No surface asks one. |
| `first-content.json` | The words of the turn's first content: `earlierConversation.marker`, the line that leads the earlier conversation; `setting`, `roadmap` the lead of a conversation about one roadmap and `allRoadmaps` the whole line of one about all of them; `draftLead`, which leads the draft of the New step form a turn asked from is told by; `pictureOnlyQuestion`, the question that stands for a picture sent with none. |
| `refusals.json` | The sentence the model reads beside each refusal code: the gate's, `product-refused`, and every code of §6.1. |

## How the first content is put together

One user message, in this order, and nothing else: what a roadmap holds, the model reads with its tools.

1. When the conversation has history, one text block: `earlierConversation.marker`, `"\n"`, and its messages in canonical
   form, an array oldest first of `{"speaker": "person" | "coach", "text": <the message's text>}`, so no text a message
   holds reads as a line of its own. An answer that stopped before Coach was done (cut short, failed, stopped or
   interrupted) carries `"unfinished": true` as well. A turn that was declined, or is still running, is left out; at most the last 24 turns, fewer from the oldest while the whole block passes 24,000
   bytes.
2. The setting (§5), one text block of one line: `setting.roadmap`, `" "`, and the setting in canonical form, `{"roadmap":
   {"id", "title", "yours"}, "step"?: {"id", "label"}}`; or `setting.allRoadmaps` alone. A turn asked from the New step form
   adds a second block: `draftLead`, `"\n"`, and the draft in canonical form, in `draft_step`'s shape (§8).
3. The pictures.
4. The question as one text block, or `pictureOnlyQuestion` when the question is blank.

A refused call reads `{"code", "message"}`, the message the sentence beside its code here.

`changes.json` holds what a person reads of a proposal ([Roadmap Coach](../../../../docs/foundation/roadmap-coach.md) §7):
each case a row of its review (`../domain/proposal-review.json`) with the counts after, and the card's line, the review's
section subtitle, the facts under it and its footer; a decided card's outcome; and the counts the card, the review and the
band say. The web claims it in `web/test/products/roadmap/coach/changeLine.test.js`, the iPhone in its App's unit tests.
Where a sentence says *this phone*, the web says *this browser*: its claim reads the case with that one word changed.

`receipts.json` holds what a person reads, not the model: each case a direct write's receipt as its Coach message records
it (roadmap-coach.md §9), and the line the conversation shows of it, in English, at most eight words. The web claims it in
`web/test/products/roadmap/coach/receiptLine.test.js`, the iPhone in its App's unit tests.
