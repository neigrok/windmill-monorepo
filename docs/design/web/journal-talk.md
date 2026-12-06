# Talk — Web Journal

Status: ✅ Ready for dev, approved by the owner on 2026-12-05 with the Talk line as its icon alone and no
sentence about the audio (Journal Talk R-18, R-19, R-20). Built in the web journal on 2026-12-06, in place of
the finished recording. Behaviour is [Journal Talk](../../foundation/journal-talk.md)'s; this
file holds what a person sees in the web journal and every word Talk says there. Where the web says
what the iPhone says, the words are [the iPhone's](../ios/journal-talk.md).

The boards are in [03W · Talk is live — the web journal](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=384-2550)
on the Journal file's Web page: desktop 1280 in Night, 03W.01–03W.22; the largest text, 03W.23–03W.25;
03W.05 and 03W.10 again in Day; narrow 390, 03W.31–03W.41. Their
[NOTE](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=395-3808) names the HTML element of
every part. The parts are three components on the file's Components page: the Talk tool (`384:111`),
the Talk line (`384:175`) and the band (`384:206`).

## The fixture

The iPhone's. Every board draws Saturday 26 September. Today's page reads *Short walk, then an early
night. The rain had stopped by six and I finally finished the book.* The take says *Walked the long
way round the park. The light was low and gold, and for once I didn't reach for my phone.*, and near
ten minutes goes on *Then soup, and the radio on low. Tomorrow I want to walk it again.* The allowance
returns on 1 October. The words are made up.

## Three parts

Talk draws three things and no dialog of its own.

- **The button.** Talk is the journal rail's last button, nearest the hand and, on a phone browser,
  the right thumb, signed in or out (03W.01, 03W.31). While a take runs the rail holds one button,
  Stop with the take's time: Zoom, Nudges and Search leave it, since a dialog over the room ends the
  take.
- **The Talk line.** One mark under today's words, only while a take runs: its icon alone, in a column
  of one width. The icon is the state: the microphone while the browser asks, a turning spinner while
  connecting and finishing, bars moving with the microphone's level while listening, ink-dim and still
  during a bridge. The state word is the line's accessible name and is never written (R-19). In a tab
  while another runs the take, the line keeps its words (Only the web).
- **The band.** The room's band at the foot of the canvas: centred on the column at bottom 24 on the
  desktop; from 16 at the left to 12 short of the rail at bottom 16 on narrow pages, so the rail never
  moves for it. Talk says here what it says when no take runs: why it cannot start, why a take ended,
  and Undo. One sentence in ink and at most one control; when both do not fit one line, the control
  drops under the sentence. It leaves by its control, the next keystroke in the page, the next press
  of Talk, or when the room is left, and runs no timer. When the day changes the band goes, but for a
  take the day's end itself ended, whose sentence stays on the new day's page.

Doors are the Shell's. Signed out, or with a session the server refused, a press opens the Shell's
sign-in door, which says first that Talk is part of Windmill One (03W.02, 03W.41), and Talk goes on
to the checks after sign-in. Without Windmill One the band says so until the store door the
[subscriptions](../../foundation/subscriptions.md) work designs exists.

## The take

- **The browser asks** (03W.03). The first time in a browser, once every check on the account has
  passed, the browser asks for the microphone in its own words. The Talk line stands first as the
  microphone icon alone, and the rail holds Stop alone, which cancels.
- **Connecting** (03W.04, 03W.32). The microphone is closed. The Talk line is the spinner alone. The
  page takes no typing.
- **Listening** (03W.05, 03W.33, and 03W.05 in Day). The spinner becomes the level and Stop grows the
  take's time leftward. Words appear on today's page after a blank line. Settled words are
  `--journal-ink`. Unsettled words are `--journal-ink-dim`, the last run before the Talk line, and turn
  to ink in a 200 ms fade when their turn settles. The day's word count counts settled words.
- **Without colour or motion** (03W.06). Forced colours or more contrast add a dotted underline to
  unsettled words. Reduced motion drops the fade and holds the level still.
- **A bridge** (03W.07). Nothing is said. The level goes from the lamp to ink-dim while audio is
  held, and returns when the words catch up.
- **The last minute** (03W.08, 03W.34). At nine minutes the time in Stop turns from elapsed to left,
  in the same ink, size and place. It is the take's own clock: it changes no colour, does not pulse,
  carries no offer, and Talk can be pressed again as soon as the take ends.
- **Ending** (03W.09, 03W.35). Stop, or Escape anywhere in the room, closes the microphone at once.
  The Talk line is the spinner again while the last words settle, and the rail's tools are back, Talk
  disabled, until they have. Leaving the journal, or a dialog opening over it, ends a take as Stop
  does, since Talk listens only while its Stop is on screen (R-15).
- **Ended** (03W.10, 03W.36, and 03W.10 in Day). The take's words are lit with the lamp at 18 % for as
  long as the band offers Undo, so a person sees what Undo removes. Undo returns the page to exactly
  what it was before the take. It is offered once, until the person writes or talks again or leaves
  the room.
- **An Undo that changed nothing** (03W.11). The page changed elsewhere after the take: Undo removes
  nothing, the words stay unlit, and the band says so with the dismiss.
- **Ended by itself** (03W.12–03W.15, 03W.37). The words stay, lit, and the band says why with Undo.
  A take that wrote nothing has the dismiss and no Undo.
- **The screen stays awake.** While a take runs the page holds a screen wake lock, given back the
  moment the take ends. Where the browser has none, nothing is shown, and a phone that locks hides
  the tab, which ends the take.
- **Largest text** (03W.23–03W.25). The web's largest text is the browser's zoom: at 200 % a 1280×900
  window lays the page out at 640×450 CSS pixels, in the narrow layout. The page, the Talk line, Stop
  and the band scale together, and the band wraps its control under a sentence that does not fit.

## Only the web

- **Another tab** (03W.19, 03W.39). A take runs in the one tab that holds the browser lock for the
  day's page. Every other tab shows the Talk line's *Talk is running in another tab*, takes no typing
  on today's page and holds Talk. Words the other tab saves appear as they are saved; its unsettled
  words do not. Typing returns when the lock is released.
- **The tab hidden.** Switching away from the tab ends the take as leaving the app does on the
  iPhone (R-5); the band speaks when the tab is shown again.
- **The browser's microphone** (03W.20–03W.22, 03W.40). After every check on the account, the
  browser can refuse the microphone, find none, find it in use, or need one more press before it
  starts capture. Each is one sentence in the band, and no take begins.

## Words

Talk says nothing about the audio or its keeping, and names no provider, wherever it is offered; the
privacy policy says both (R-18, owner 2026-12-05; [Journal rule 2](../brand-foundations.md#journal)).

### The sign-in door, opened from Talk

The Shell's door with Talk's reason as its title and line (03W.02, 03W.41):

*Talk is part of Windmill One.* · *Sign in to use it on an account that has it.*

It holds for a person whose account has Windmill One and for one whose account does not, and it
offers nothing to buy.

### The browser's question

The browser asks in its own words, which a page cannot set. The Talk line stands under today's words
as the microphone icon alone while it asks (03W.03).

### While a take runs

In the tab that runs the take the Talk line writes no words: its icon is the state, and screen readers
read the state (R-19).

| Where | Words |
|---|---|
| The Talk line, in another tab | *Talk is running in another tab* · *This page takes typing again when it ends.* |
| Stop | the time, *0:42*; in the last minute *0:42 left* |

### When a take ends

The band, with *Undo* when the take wrote words (03W.13, 03W.14).

| Cause | Sentence |
|---|---|
| The person pressed Stop or Escape, or a dialog covered the room, said once it closes | *Added to today* |
| Ten minutes | *Talk stops at ten minutes. Press Talk to go on.* |
| 15 seconds before the take's day's end | *Talk stops just before midnight.* |
| The tab was hidden, said when it is shown again | *Talk stopped when you left this tab.* |
| Another app took the microphone | *Something else took the microphone, so Talk stopped.* |
| The microphone's device went | *The microphone disconnected, so Talk stopped.* |
| Capture failed | *Talk lost the microphone and stopped.* |
| The service stopped listening, `idle` | *Talk heard no words for a while, so it stopped.* |
| The allowance ran out, `subject_exhausted` | *Your AI allowance is used. Talk returns on 1 October.* |
| The period is not funded, `funding_required` | *Talk returns when your Windmill One period is paid.* |
| `paused`, `restarting`, `provider_unavailable`, a defect | *Talk is not available now.* |
| `busy`, `rate_limited`, `accounting_unavailable` | *Talk is busy. Try again in a moment.* |
| The connection was lost and could not be bridged | *Talk lost the connection. The last words may be missing.* |
| A cut with a code Talk has no sentence for | *Talk stopped. Your words are on the page.* |
| The page is full | *Today’s page is full. The last words did not fit.* |

A take the person ends before it wrote a word shows no band, and neither does a take ended by
leaving the journal, whose band and Undo go with the room.

An Undo that changed nothing (03W.11): *Couldn’t undo. The page changed.* with the dismiss.

### When Talk cannot start

The band answers the press before the microphone opens (03W.16–03W.18, 03W.38). No dialog, no toast,
no red. The checks are made in this order and Talk stops at the first that holds; the microphone
comes after every check on the account.

| | Check | Sentence | Control |
|---|---|---|---|
| 1 | Signed out, or a session refused | none: the sign-in door opens | |
| 2 | Offline | *Talk needs a connection. Typing works offline.* | dismiss |
| 3 | This build is retired | *Reload Windmill to use Talk.* | *Reload* |
| 4 | No Windmill One | *Talk is part of Windmill One.*, until the store door exists | dismiss |
| 5 | Windmill One with no funded period | *Talk returns when your Windmill One period is paid.* | dismiss |
| 6 | Allowance used | *Your AI allowance is used. Talk returns on 1 October.* The day is the allowance's `budgetResetsAt`; with no day, the first sentence alone. | dismiss |
| 7 | The microphone | asked by the browser the first time; otherwise the browser's answers below | |

With every check passed Talk opens the take, and the service can still refuse it:

| | Answer | Sentence | Control |
|---|---|---|---|
| 8 | Another request running | *Another AI request is still running. Nothing was recorded.* | dismiss |
| 9 | Busy | *Talk is busy. Try again in a moment.* | dismiss |
| 10 | Talk is off | *Talk is not available now.* | dismiss |
| 11 | A defect, which is also reported | *Talk is not available now.* | dismiss |

Two more are answered at the press, before the microphone:

| State | Sentence | Control |
|---|---|---|
| The page is already full | *Today’s page is full.* | dismiss |
| Within 15 seconds of the take's day's end | *Talk starts again after midnight.* | dismiss |

### The browser's microphone

The web's own rows after the account's checks (03W.20–03W.22, 03W.40).

| The browser | Sentence | Control |
|---|---|---|
| Blocks the microphone, earlier or just now | *The microphone is blocked; allow it in the address bar, then press Talk.* | dismiss |
| Finds no microphone | *No microphone found. Connect one, then press Talk.* | dismiss |
| Finds it in use by another app | *Another app is using the microphone.* | dismiss |
| Needs a fresh press before capture starts | *Your browser needs one more press to open the microphone.* | *Start* |
| Cannot capture audio at all | *This browser can’t run Talk. Typing works here.* | dismiss |

### Screen readers

| Element | Name | Description |
|---|---|---|
| Talk | *Talk* | *Writes what you say on today’s page.* |
| Stop | *Stop* | the time, *42 seconds*, then *42 seconds left*; read on focus, never each second |
| The Talk line | the state, *Waiting for the microphone*, *Connecting*, *Listening* or *Finishing* (`role="img"` with `aria-label`); in another tab, its words | read in place, not a live region |
| The band | its sentence, then its control | announced once the microphone has closed |

- Escape anywhere in the room ends a take, as Stop does.
- Unsettled words are hidden from screen readers; settled words are the page's text.
- Nothing is announced while the microphone is open, since a screen reader speaking beside it could
  be written on the page. Once the microphone has closed, the band's sentence is announced.

The web has no haptics and no sound for Talk.

## The owner's answers

Approved with the boards on 2026-12-05 (R-20):

- R-13's *Talk is part of Windmill One.* stands on the web: as the sign-in door's title and in the band.
- The web's own words stand: *Press Talk to go on.*, *Talk stopped when you left this tab.*, *Reload
  Windmill to use Talk.* and the five sentences of the browser's microphone.
- Escape anywhere in the room stops a take, as Stop does.
- A screen wake lock holds while a take runs.
