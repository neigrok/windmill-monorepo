# Talk — iOS Journal

Status: 🚀 In production, in the TestFlight beta from 0.2.0 (56); approved by the owner on 2026-12-12; the top bar
away during a take from (69), and a take's end with no Undo (R-25) from (70). The iPhone runs
it: the take's state beside the thumb with no state word, a tap, a hold and a lock, and the microphone opening at the
press (Journal Talk R-19, R-21, R-22).
Behaviour is [Journal Talk](../../foundation/journal-talk.md)'s; this
file holds what a person sees on the iPhone and every word Talk says there.

The boards are in [Talk you can see](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-4647)
on the Journal file's iOS page, each Dark and Light: at rest 03T.01–03T.02, a tap 03T.11–03T.17, a hold and its
lock 03T.21–03T.27, endings and refusals 03T.31–03T.33, accessibility 03T.41–03T.44 and a slow open
03T.51–03T.56. Their [NOTE](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=434-9234)
names the SwiftUI element of every part, and their
[motion board](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=433-9482) gives every transition.
[Journal · lighter](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=471-10863), approved on
2026-12-22, draws the screen around a take: the page with the Talk line and Stop alone J.3, and the words lit
after it J.4 and J.13, in place of 03T.17 and 03T.27. 03 draws the band's sentences over the bar as built: a take
that ended by itself 03.20P–03.22P, the page full 03.24P and 03.32P, who may talk 03.25P–03.27P and 03.33P, and a
refused microphone and offline 03.2Pb and 03.7Pb. The parts are three components
on the file's Components page: the bottom bar through a take (`415:401`), the lock (`415:421`) and the band
(`336:168`). The boards of a take's end were drawn before 2026-12-24, when the owner took Undo off the iPhone (R-25):
where one shows *Undo*, the bar holds Talk and Write alone and the band has its dismiss, and 03.34P, an Undo that
changed nothing, has no state in the app.

## The fixture

Every board draws Saturday 26 September. Today's page reads *Short walk, then an early night. The
rain had stopped by six and I finally finished the book.* The take says *Walked the long way round
the park. The light was low and gold, and for once I didn't reach for my phone.*, and near ten
minutes goes on *Then soup, and the radio on low. Tomorrow I want to walk it again.* The allowance
returns on 1 October. The words are made up.

## Four parts

Talk draws four things and no sheet of its own. While a take runs the room menu is away from the top bar, so the page, the
Talk line and Stop stand alone (J.3); it comes back once the last words have settled, and the foot of the page does not
move for either.

- **The button.** Talk stands beside Write in the bottom bar's one glass capsule, signed in or out
  (03T.01, 03T.02), as the `mic` symbol. It takes a tap and a hold, and both begin when the finger
  touches it. A finger beside the symbol touches it too: its place is 38 pt a side on iOS 26 and
  later, as the bar gives Stop, since a larger one stretches the glass, and 44 pt below, growing away
  from Write. Once the finger has lifted from a take that goes on, the bar's trailing end holds one
  button, Stop, the bar's stock circle with `stop.fill`, and Write is absent because the page takes
  no typing. While somebody writes, Write is away, for it has nothing to offer then, and comes back
  as the writing ends. Its place in the bar is kept and its glass is not, so Talk stands alone in a
  glass of its own, from one picture to the next and with no motion (iOS 26 and later). A separate
  keyboard shows it for as long as somebody writes; the one on the screen covers the bar.
- **The Talk line.** The take's state, in the bar's row beside the thumb: a glass capsule that opens
  from the bar's leading edge at the press and stays until the last words have settled. While the
  microphone is open it holds the `mic.fill` symbol in the lamp, the level and the take's time. While
  the microphone is closed it holds the system spinner alone, centred. The level is a trace of what
  the microphone has just heard, newest at the trailing edge and drawn only from real samples, so a
  moving level is the proof that Talk listens; it takes all the width between the symbol and the
  time. The line writes no state word: *Connecting*, *Listening* or *Finishing* is given to VoiceOver
  as its label and never drawn (R-19). Nothing of Talk's stands on the page, which holds only the
  person's words. iOS 18's bar draws no capsule: there the same line takes the bar's row up to the
  buttons, which keep its trailing end.
- **The lock.** A glass pill above Talk, on screen only while a hold is down past half a second
  (03T.21–03T.24): `lock.open` over a chevron, a ring in the lamp that fills as the finger rises, and
  `lock.fill` in the lamp when it locks. It takes no touch of its own.
- **The band.** The room's `RoomTransient`, above the bottom bar as 02.2P draws it. Talk says here
  what a take cannot show: why it cannot start, and why it ended by itself. One sentence in ink and at most
  one control. It leaves by its control, a swipe down, the next press of Talk or
  Write, or when the room is left, and runs no timer. When the day changes the band goes, but for a take
  the day's end itself ended, whose sentence stays on the new day's page. The band and the Talk line
  are never on screen together: the band enters when the line has left.

Nothing on the iPhone takes a take's words back but editing the page: no *Undo* stands in the bar or the band (R-25).

Doors are sheets and are not Talk's. Signed out, a press opens the Shell's sign-in door when the
finger lifts, which says first that Talk is part of Windmill One (03T.02), and Talk goes on to the
checks after sign-in. Without Windmill One a press opens the store door when the finger lifts, the
Windmill One screen that Coach's *Get Windmill One* opens, wherever the account may buy it on this
phone ([subscriptions](../../foundation/subscriptions.md) INV-12); no band (03.26P). Where it may not,
or no longer may by the time the finger lifts, the band says Talk is part of Windmill One. Talk has no Live Activity and nothing in the Dynamic
Island, since a take ends when the app leaves the foreground.

## A tap, a hold and the lock

A press begins when the finger touches Talk (R-21).

- **A tap** (03T.11, 03T.12). The finger lifts within half a second. The take runs hands-free until
  Stop, which takes Talk's place as the finger lifts.
- **A hold** (03T.21, 03T.22, 03T.26). The finger is still down at half a second. The lock rises above
  Talk and the take runs while the finger is down. Lifting the finger ends the take as Stop does.
- **The lock** (03T.23–03T.25). Sliding the finger up fills the lock's ring. At 64 pt the lock closes
  in the lamp with one haptic, the pill drops into the bar as Stop, and the finger can lift: the take
  is then a tapped take. Only upward travel counts. There is no slide to cancel: a lift
  keeps what was said.
- **A touch the system takes** ends the take as a lift would: a hold whose microphone is open stops,
  one still being checked ends silently, and a press found signed out opens sign-in. The system's
  question on the microphone is the one exception: the hold it interrupts goes on as a tapped take,
  hands-free until Stop.
- **Without the gesture.** VoiceOver's double tap, Switch Control, Voice Control and a keyboard start
  a take as a tap does and are offered no lock. At accessibility text sizes the bar's long press is
  the Large Content Viewer's, so Talk takes a tap only (03T.42, 03T.43).

## The take

- **A quick open** (03T.11). The microphone opens at the press when it is allowed already, this
  phone's last check found Windmill One with Talk funded and the allowance not used, Talk is turned
  on in You › AI services ([AI consent](ai-consent.md)), and the phone has a connection
  (R-22). While Talk is not on, a press checks as a slow one, and once the finger lifts it asks to turn
  Talk on, before the microphone's prompt. The Talk line opens lit at once: the mic in the lamp, the level moving with
  the voice and the time from *0:00*, with one haptic. Nothing is drawn for the wait while Talk
  connects.
- **Listening** (03T.12, 03T.13, 03T.22). Words appear on today's page after a blank line. On a quick
  open the first land a second or two after they were said, then keep pace. Settled words are
  `journal/ink`. Unsettled words are `journal/ink-dim`, the last run on the page, and turn to ink in
  a 200 ms fade when their turn settles.
- **The app not active** (journal-talk.md §5.3). Under the App Switcher, Control Centre or an alert,
  and on the way out of the foreground, today's page shows the page as saved, a take's settled words
  alone, at once and with no fade left running, and the words still arriving come back once the app
  is active. The snapshot the system keeps of the app as it leaves never holds an unsettled word.
- **A slow open** (03T.51–03T.55). Any other press: a first press, the microphone not yet allowed, a
  last check that refused, or no connection. The checks come first, then the system's ask (03T.52),
  then the microphone when the service answers. Until then the Talk line is the spinner alone, with
  no lamp, no level and no time, and the press has a lighter haptic. When the microphone opens the
  spinner gives way to the lit mic, the level and the time, with the haptic of an open microphone
  (03T.54). A hold raises the lock as on a quick open while the line stays quiet (03T.55), and a hold
  the system's ask interrupts goes on as a tapped take.
- **A hold let go too soon** (03T.56). On a slow open, a hold lifted before the microphone opened ends
  silently: the lift is the Stop, the bar is back at rest, and nothing is written or said. On a quick
  open the microphone was open, so the lift ends the take as Stop does and what was said is written.
- **Without colour or motion** (03T.41). Differentiate Without Colour adds a dotted underline to
  unsettled words; an open microphone and a closed one differ by symbol and by the level, and a
  bridge by the level's shape. Reduce Motion drops the fades and the lock's bloom and travel, and
  holds the level still.
- **A bridge** (03T.14). Nothing is said. The mic and the level go from the lamp to ink-dim and the
  level lies flat while audio is held, and return when the words catch up. The time runs on.
- **The last minute** (03T.15). At nine minutes the time in the Talk line turns from elapsed to left,
  in the same ink, size and place, with one light haptic. It is the take's own clock: it changes no
  colour, does not pulse, carries no offer, and Talk can be pressed again as soon as the take ends.
- **Ending** (03T.16, 03T.26). Stop, or the lift of a hold that is not locked, closes the microphone
  at once. The lamp goes out: the Talk line is the spinner alone while the last words settle, and
  Talk and Write are back, disabled, until they have. Leaving the journal room, or a sheet rising
  over it, ends a take as Stop does, since Talk listens only while its Stop is on screen or the
  finger holds Talk (R-15).
- **Ended** (J.4, J.13). The words the take added are lit with `journal/lamp-soft`, so a person sees what
  is new on the page, and the bar is back at rest. The light goes out when the person taps the page, writes or talks
  again or leaves the room, and the words stay; reading back, a scroll and VoiceOver's exploring keep it.
- **Ended by itself** (03T.31; each cause 03.20P–03.22P, 03.24P). The words stay, lit, and the band
  says why, with the dismiss xmark. The light stays as long as the band does, through a tap on the page too. A
  finger still holding Talk does nothing more when it lifts.
- **The screen stays awake.** While a take runs the phone does not lock itself
  (`UIApplication.shared.isIdleTimerDisabled`), so Auto-Lock cannot send the app to the background
  and end a take. The setting is given back the moment the take ends, unless a workout on screen
  still keeps the phone awake.
- **The microphone.** With Bluetooth earbuds worn, the earbuds' microphone records; with none, the
  phone's. The system's own microphone indicator lights whenever the microphone is open, and nothing
  of Talk's repeats it.
- **Largest text** (03T.42–03T.44). The bar's items keep their size, so at accessibility sizes the
  Talk line stands in the band's place above the bar, at the text's size, and the bar keeps Stop. The
  band stacks its sentence over its control, and the bar's buttons keep their size with the Large
  Content Viewer. The band's control always stands whole over the bar, and the page's last line over
  the band. A band stands whole up to two thirds of the height above the bar and the keyboard; past
  that its sentence scrolls over the control and fades over its last half line while more follows. A
  band that scrolls has no swipe down: a drag reads the sentence, and the control sends the band away.
  In every room the control stays in sight this way, and what stands beside the band keeps its height
  (`RoomTransient`). The workout is the one exception, while a load is typed: where the keyboard leaves too
  little room for band and rack, the rack stands in front, and the control is back as the keys go. In
  *Edit sets* and the movement form, a band that comes or grows sends the list up until the load being typed
  stands whole over it. The two thirds are the limit of a screen's foot (`ReachBand`). The workout, Gym's
  *Coach* and log, its proposal sheet and the failed update set none: there the band takes the height its
  neighbours leave.

## Words

Talk says nothing about the audio or its keeping, and names no provider, wherever it is offered; the
privacy policy says both (R-18, owner 2026-12-05; [Journal rule 2](../brand-foundations.md#journal)).

### The sign-in door, opened from Talk

The Shell's door with Talk's reason over its own doors (03T.02):

*Talk is part of Windmill One.* · *Sign in to use it on an account that has it.*

It holds for a person whose account has Windmill One and for one whose account does not, and it
offers nothing to buy.

### The microphone permission text

`NSMicrophoneUsageDescription`, shown by the system the first time a take would start (03T.52):

*Talk uses the microphone to write what you say on today’s page.*

The system asks only when every check before the microphone has passed, so nobody is asked for the
microphone and then shown a door. A press that meets the ask is a slow open.

### While a take runs

The Talk line writes no state word: its symbol and its level are the state, and VoiceOver reads the
state (R-19).

| Where | Words |
|---|---|
| The Talk line | the time, *0:42*; in the last minute *0:42 left* |

### When a take ends

A take the person ended, with Stop, a hold's lift or a sheet over the room, says nothing on screen: the words it
wrote are lit. The band says every other end, with the dismiss.

| Cause | Sentence |
|---|---|
| Ten minutes | *Talk stops at ten minutes. Tap Talk to go on.* |
| 15 seconds before the take's day's end | *Talk stops just before midnight.* |
| The app left the foreground, said on return | *Talk stopped when you left Windmill.* |
| A call, an alarm or the assistant took the microphone | *Something else took the microphone, so Talk stopped.* |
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

A take the person ends before it wrote a word shows no band, a hold let go before the microphone
opened among them, and neither does a take ended by leaving the room, whose band and light go with
the room. Words are lit only while the page is as the take left it: a change from another device puts the light out.

### When Talk cannot start

The band answers the press (03T.32, 03T.33; each sentence 03.25P–03.27P, 03.2Pb, 03.7Pb, 03.32P,
03.33P). No alert, no sheet, no red. The checks are made in this order and Talk stops at the first
that holds; the system's ask for the microphone comes after every check on the account.

On a slow open the band answers before the microphone opens. On a quick open the microphone is open
while the checks run: a check or the service that refuses closes it, drops the audio the phone kept
and returns the bar to rest, and the band says the same sentence (03T.33). Nothing is written on the
page, and a finger still holding Talk does nothing more when it lifts.

| | Check | Sentence | Control |
|---|---|---|---|
| 1 | Signed out | none: the sign-in door opens | |
| 2 | Offline | *Talk needs a connection. Typing works offline.* | dismiss |
| 3 | This build is retired | *Update Windmill to use Talk.* | *Update* |
| 4 | No Windmill One | none where the account may buy it on this phone: the store door, the Windmill One screen, opens when the finger lifts (03.26P); otherwise *Talk is part of Windmill One.* | dismiss |
| 5 | Windmill One with no funded period | *Talk returns when your Windmill One period is paid.* | dismiss |
| 6 | Allowance used | *Your AI allowance is used. Talk returns on 1 October.* The day is the allowance's `budgetResetsAt`; with no day, the first sentence alone. | dismiss |
| 7 | The microphone | asked by the system the first time; refused, *The microphone is off for Windmill.* | *Open Settings* |

With every check passed Talk opens the take, and the service can still refuse it:

| | Answer | Sentence | Control |
|---|---|---|---|
| 8 | Another request running | *Another AI request is still running. Nothing was recorded.* | dismiss |
| 9 | Busy | *Talk is busy. Try again in a moment.* | dismiss |
| 10 | Talk is off | *Talk is not available now.* | dismiss |
| 11 | A defect, which is also reported | *Talk is not available now.* | dismiss |

Two more are answered at the press, before the microphone, on a quick open too:

| State | Sentence | Control |
|---|---|---|
| The page is already full | *Today’s page is full.* | dismiss |
| Within 15 seconds of the take's day's end | *Talk starts again after midnight.* | dismiss |

### When the page a take left cannot be read

After a take the room gives the editor the page back once it has read the page the take left
([Journal Talk](../../foundation/journal-talk.md) §5.4). A read that fails keeps the page read-only,
Write and Talk disabled and the band and the light away, and shows the room's usual line under today's
page, in the place 01.5P gives a failed save's: *Couldn't read the journal. Your current writing is
kept here; try again.* The room reads again within a moment, and a read that succeeds takes the line
away and gives the page back.

When three reads in a row have failed, within a second, the store stays unreadable, and the line
becomes the room's own, with no control (R-23):

*Your words are saved. To write, close Windmill and open it again.*

It stands until a read succeeds or the app starts again. Opened again over a store it still cannot
read, the room shows its usual line over no page it has read, and the editor takes no typing until a
read succeeds. No board draws either line over Talk yet.

### VoiceOver

| Element | Label | Value or hint |
|---|---|---|
| Talk | *Talk* | hint *Writes what you say on today’s page.* |
| Stop | *Stop* | |
| The Talk line | the state, *Connecting*, *Listening* or *Finishing*, as one element | value the time, *42 seconds*, then *42 seconds left*; read on focus, never each second |
| The lock | hidden | |
| The band | its sentence, then its control | |

- A double tap on Talk starts a take as a tap does. Magic Tap starts and ends a take.
- Unsettled words are hidden from VoiceOver; settled words are the page's text.
- Nothing is announced while the microphone is open, since the take captures with echo cancellation
  off and a spoken announcement could be written on the page. Haptics carry the start, the lock, the
  last minute and the end. Once the microphone has closed, the band's sentence is announced, or
  *Added to today* where its words are lit and no band stands.

## Haptics

One rule: the medium impact means the microphone is open.

| When | Haptic |
|---|---|
| The press of a quick open, where the microphone opens | `.impact(weight: .medium, intensity: 1.0)` |
| The press of a slow open | `.impact(weight: .light, intensity: 0.6)` |
| The microphone opens on a slow open | `.impact(weight: .medium, intensity: 1.0)` |
| The lock closes | `.impact(flexibility: .rigid, intensity: 0.9)` |
| One minute left | `.impact(weight: .light)` |
| The person ends a take, with Stop or a lift, a hold let go too soon among them | `.impact(flexibility: .soft, intensity: 0.7)` |
| A take ends by itself | `.warning` |
| A refusal the band says; one a door answers in the band's place, the sign-in door, the ask or the store door, plays none | `.error` |

`.start` and `.stop` are not used: Apple documents them as playing only on the Apple Watch. No sound.

## Motion

The [motion board](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=433-9482) gives each
transition its duration, easing, haptic and Reduce Motion form, in the
[motion language](../guidelines/motion-language.md)'s own values. Nothing waits for motion: a change
of state is applied at once and the animation follows it. The room menu leaves and returns on the system's curve, and
with Reduce Motion as a fade; at accessibility sizes it does so at once. The light on a take's words leaves in 200 ms.
