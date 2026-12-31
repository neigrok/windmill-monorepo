# The screens of Windmill for Android

The designers' work list. Every screen and state of the iPhone's version 1.0, what becomes of it on Android, and
the few screens only Android has. Read from the iPhone's code and from the four product files in Figma; every
board's link was opened by its id and exists.

**Approved by the owner on 25 December 2026, as a whole**: the four rooms and the shared parts, as they are drawn on the
Android pages of the five Figma files. A new roadmap's first step types are English in every language, by the same answer.
Folders of roadmaps (RM-115 on) have no board of Android's own: they follow the iPhone's, approved on 28 December 2026.

**What the words mean**

- **Same**: the iPhone's structure, content, words and states. Stock controls become Android's stock controls and
  the system's bars become Android's; nothing else is decided anew. It still gets its Android board.
- **Android's way**: the same screen in the flow, and something in it is the system's to say or works another way
  here. The last column says what.
- **Android only**: the iPhone has no such screen.
- **Later**: not in the first public version. Not drawn now.
- **Not at all**: the iPhone has it and Android will not, or neither will.

*Signed* says who meets the screen: *out*, *in*, or *both* with one form for both. Where the two forms differ they
are two rows. *none drawn* means that the iPhone's code has the state and no board shows it: take its words from the
source file. A path in the source column starts at `apps/ios/App/Sources/`.

| File | Same | Android's way | Android only | Later | Not at all | Rows |
|---|---:|---:|---:|---:|---:|---:|
| Shell | 52 | 37 | 3 | 2 | 3 | 97 |
| Roadmap | 84 | 29 | 1 | 2 | 7 | 123 |
| Gym | 51 | 28 | 4 | 2 | 4 | 89 |
| Journal | 23 | 8 | 2 | 2 | 2 | 37 |

**What holds for every row**

1. The words are the iPhone's, taken from its code where a board and the code differ. Three kinds of word change:
   *iPhone* becomes *phone*, *App Store* and *Apple* become *Google Play* and *Google* where Google does the act, and
   a gesture's name where the gesture differs. English takes sentence case, as Android's own apps do and as
   [communication.md](../communication.md) asks: *Hide workout*, *Sign in*. Names keep their capitals.
2. The lighter boards are the current ones: F and S in Roadmap, W and R in Gym, J in Journal, S in Shell. They lie
   on the files' Proposals pages; the links lead there. An older board named beside one gives a state the lighter
   set did not draw again. Where the two differ, the lighter one is right.
3. **Back** is the system's, on every page, sheet, dialog and menu: it undoes the last thing that opened, and the
   screen beneath shows as the gesture runs. Where Back would ask first, because words would be lost or work is under
   way, the gesture shows nothing beneath. No screen draws a second way back at its foot. A swipe in a row starts away
   from the side edges, which belong to the system.
4. Each row in light and dark where the room has both, drawn at 412 × 915 dp and then checked at 360 dp wide, where
   nothing may be cut or run into another part. The largest text (200 %), 320 dp, and 840 dp are drawn only where a
   row asks for them.
5. Never drawn: iOS 18's fallback boards (Roadmap 12.6 to 12.10), the boards rejected in Gym's lighter round
   (R.1 to R.10, R.13 to R.27, W.0 to W.10, W.14 to W.16), and the Android pages the files hold from before.
6. An Android board that keeps the iPhone's number (*F.1 · Board at rest*) finds its pair without a table.
7. The sign-in sheet has three doors, Google, Apple and email (SH-13), and Windmill One is sold in the first public
   version, so its screens (SH-72 to SH-91) are drawn like any other.
8. **A swipe to the right does the row's good deed, a swipe to the left deletes**, in every room. What is already
   written asks before it goes, and the button names what goes (*Delete Kind*). There is no Undo band. What destroys
   wears the error colour, in a row, a menu and a dialog; *Sign out* wears it too, as on the iPhone.
9. **A failure is said over the button that mends it.** A refusal is a Snackbar over the foot. "Couldn't be read" and
   "nothing to show here" are one and the same State page in all rooms: a symbol, a title without a full stop, a line
   that says what is true, and the button. The symbol is a warning for what couldn't be read, no Wi-Fi for what needs
   a connection, a clock turned back for what is gone, and the room's own where there is nothing yet. Where nothing on
   the phone opens a way out of the app (a browser, Google Play, a page of the settings), a Snackbar says so and the
   screen stays as it was.
10. **Width**: 560 dp of words with 16 dp on each side, so a column and a sheet are 592 dp at most, in the middle of a
    wider window. A rail stands only where a phone has the bar at the foot. The Graph alone takes the whole window.
    From a smallest width of 600 dp the words say *device* for *phone*.
11. **Large text**: from a text scale of 1.3 a row puts everything but its symbol and name on lines of their own,
    buttons stand under one another, and a bar's name and its second line may take two lines each. Answers that stand
    under one another in a dialog end at its right edge, and so does each line of one that breaks. A count that does not
    fit stands alone as its number. The labels of the bar at the foot stay whole and break only at a space: where the
    longest word has no room for that, all of them grow a little less. The rail widens with them. Two choices side by
    side do the same, each in one line, and so does the name of a row. A page's title stands beside the acts where it is
    whole there in at most two lines, though it may grow a little less for that, and on an upright phone otherwise on a
    line of its own under them, at its full size, in two lines at most and in one on the workout. On a phone on its side
    height is what lacks, so there it stays beside the acts and is cut at its end.
    What sets a value in a form goes under its name where the longest word of the name has no room beside it. With the
    keyboard up a sheet ends under the status bar and scrolls inside, its button in sight.
12. The sample phone speaks English (United States): "Nov 3", "6:20 PM".
13. **Contrast**: 4.5 to 1 for words, and 3 to 1 for words from 24 sp, or from 19 sp in bold, and for a sign that says
    something. So a few of our colours do not stand on every ground, whatever a screen would like. The number behind each
    is the lowest that any room comes to, by day or by night:
    - Words in the accent stand on the page, on a card, on a menu and in a dialog, at 4.79 or more. They do not stand on
      the neutral fill (4.16), on what lies deeper (4.29), nor on the accent's own tint (4.07). The one exception is a
      link in a held answer in Roadmap, where the light tint is 10 % for its sake (4.53).
    - Words in the error colour stand on the neutral fill too (4.52), but not on the tint (3.62).
    - Words in the alarm colour stand on a card, on a menu and in a dialog alone. On Gym's page they come to 4.49, and
      on its neutral fill to 3.97.
    - The done tick stands on a card, on a menu, in a dialog and on a page (3.38), but by day not on Gym's page (2.99).
      There, on the neutral fill (2.65) and on the tint (2.60) it wears on-surface-variant: its shape says that it is
      done.
    - A line in outline does not stand on the tint (2.26), nor by night on Journal's neutral fill (2.89). It wears
      on-surface-variant.
    - The sign of the kind Learn may fall under 3 on the lit row, since its name always stands beside it.

    What cannot be used now rests at 38 %, whatever it is, and no limit holds for it.


## Shell

### 1 · Launch

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-01 | Launch screen | both | [01](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-1369), [01 Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=68-3977) | `WindmillApp.swift` | **Android's way** | The system's splash screen: our mark in its circle on the shell ground, light and dark. No launch screen of our own. Draw the mark inside the splash icon's safe circle. |
| SH-02 | The phone's own copy cannot be opened | both | none drawn | `WindmillApp.swift` (`failure`) | **Android's way** | One sentence and *Try again* on the shell ground, under the menu of the rooms where it stands for one room. The iPhone shows a sentence alone. |
| SH-03 | App icon: adaptive, round to square masks, and the one-colour themed icon | both | — | — | **Android only** | Every launcher cuts its own mask and may tint the icon. Draw foreground, background and the one-colour layer. |

### 2 · The introduction

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-04 | R1 · Windmill | out | [R1](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=586-9043), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=586-9128) | `Onboarding.swift` | **Same** | The same round pictures and words. Back on the first page leaves the app; on the others it goes one page back. On a phone that lies on its side the words stand beside the picture. |
| SH-05 | R2 · Roadmap | out | [R2](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=586-9063), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=586-9142) | `Onboarding.swift` | **Same** |  |
| SH-06 | R3 · Journal | out | [R3](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=586-9085), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=586-9159) | `Onboarding.swift` | **Same** |  |
| SH-07 | R4 · Gym | out | [R4](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=586-9107), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=586-9176) | `Onboarding.swift` | **Same** |  |
| SH-08 | The introduction again, from About Windmill | both | [R1](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=586-9043) | `You/YouSheet.swift` (`introduction`) | **Same** | The same four pages under a bar with one way out. |

### 3 · Where to start?

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-09 | Three windows and *Sign in* | out | [W1](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=618-8220), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=618-8290) | `WhereToStart.swift` | **Same** | A name with no room in its window makes all three smaller, by a fifth at most. Where that is not enough, or the person asked for larger text, the rooms become rows. |
| SH-10 | The same, with work kept on this phone | out | [W2](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=618-8360), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=618-8431) | `WhereToStart.swift` | **Same** | After a sign-out that kept the changes. The rows have the note at their end. |
| SH-11 | A small phone | out | [W4](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=619-8354) | `WhereToStart.swift` | **Same** | Draw at 360 × 640 dp. |
| SH-12 | Largest text: the rooms as rows | out | [W5](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=619-8436), [whole column](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=619-8502) | `WhereToStart.swift` | **Same** | Android's largest text is 200 %. |

### 4 · Sign in

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-13 | Keep your pages, Keep your log, Keep your routines | out | [14](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-1871), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=71-8388) | `You/SignInSheet.swift` (`keep`) | **Android's way** | Three doors: *Continue with Google* (Google's own button) stands where *Continue with Apple* stands, *Continue with Apple* (Apple's own button, of the same size) under it, *Continue with email* last. Everything else is the same. |
| SH-14 | Pick up where you left off, from Where to start? | out | [02b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-1406), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=68-7479) | `You/SignInSheet.swift` (`keep`, returning) | **Android's way** | The same doors as SH-13. |
| SH-15 | Sign in to fork, to open, to share a roadmap; Talk is part of Windmill One | out | [Roadmap 09.2a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-43077), [Roadmap 09.9a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-43764), [Roadmap 09.10b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-44162), [Journal 03T.02](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-4783) | `You/SignInSheet.swift` (`signIn(for:)`) | **Android's way** | One sheet, its title says the verb. The same doors as SH-13. |
| SH-16 | Google's own sheet: choose an account | out to in | — | system | **Android's way** | The system draws it. One board with it over SH-13, so the flow reads whole. |
| SH-17 | Google could not finish; no Google account on this phone | out | none drawn | — | **Android's way** | One sentence under the doors. Apple and email stay open. |
| SH-97 | Apple's page in a browser tab over the app; back without signing in; back, while the phone finishes | out to in | — | system | **Android's way** | Apple draws its page and the browser its bar. One board with the tab over SH-13, so the flow reads whole; one for the sheet while it finishes, its buttons at rest; one sentence under the doors when Apple could not finish. Closing the tab leaves the sheet as it was. The same address opened where the app did not take it is a small web page with one button, *Open Windmill*: draw it once, at 360 dp. |
| SH-18 | Email address | out | none drawn | `You/SignInSheet.swift` (`address`) | **Same** | *New here? This also creates your account.* The iPhone's second way in, a pasted sign-in link, is left out: the app's mail always carries a code. |
| SH-19 | Email code | out | [15](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-1903), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=71-8481) | `You/SignInSheet.swift` (`code`) | **Same** | Number keyboard; the field takes a pasted code. |
| SH-20 | Wrong or spent code, a new code sent, too many requests, no connection | out | [23e](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2963), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=72-8982) | `You/SignInSheet.swift`, `AppModel.swift` | **Same** | One board with the states, as 23e is. |
| SH-21 | Bringing it back, a row a room with its count climbing | in | [02c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-1434), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=68-7550) | `WindmillApp.swift` (`arrival`), `SignInRestore.swift` | **Same** | Journal and Gym are counted; no service counts roadmaps. Whoever has roadmaps alone comes straight into Roadmap, which says *Still syncing* until the first are there, and whoever has nothing stays at *Where to start?*. |
| SH-22 | Add to your account? Workouts, journal pages, roadmaps, or several of them | out to in | [23d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2940), [23g](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=94-5426), [23i](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=94-5482), [Roadmap 10.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1467-38149) | `AdoptionQuestion.swift` | **Same** | One question, one stock dialog, whatever the phone holds. |
| SH-23 | Discard …? the second question | out to in | [23f](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=49-4140), [23h](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=94-5455), [23j](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=94-5511) | `AdoptionQuestion.swift` | **Same** |  |
| SH-24 | Finish signing in: a sign-in that waits for a connection or an update | out, waiting | none drawn | `You/YouSheet.swift` (`finishSigningIn`) | **Same** | Draw it: it stands first on You. |
| SH-25 | Sign in again, over You | in, paused | [S.5](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16126) | `You/SignInSheet.swift`, `You/AccountSheet.swift` | **Android's way** | The account's address in the title's line, and the same doors. |
| SH-26 | Apple's questions: Already on Windmill?, Your Windmill email, Apple added, no account at this email, Continue with Apple again | out | [23a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2884), [23b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2907), [23c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2926) | `You/SignInSheet.swift` | **Same** | They follow SH-97 when no account answers to that Apple Account, since Apple may hide the address. |

### 5 · The room menu, You, Account

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-27 | The room menu: Roadmap, Journal, Gym, You | both | [S.11](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=896-15471), [Journal J.10](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=473-851), [Roadmap F.19](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-83004) | `WindmillApp.swift` (`RoomMenu`) | **Android's way** | The room's symbol sits in the top bar's leading place and opens a stock drop-down menu. No drawer. Gym and Roadmap stand as they were left, half-typed words included, and the journal opens at tonight, as on the iPhone. |
| SH-28 | The room menu while syncing is paused | in, paused | [S.12](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=896-15546) | `WindmillApp.swift` (`RoomMenu`) | **Android's way** | *Syncing paused* under *You*. |
| SH-29 | You, Windmill One on | in | [S.1](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=894-15369), [Dark](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=896-17516) | `You/YouSheet.swift` | **Android's way** | A full page of the app, not a sheet: its rows open pages, and Back returns. The same two cards and rows. |
| SH-30 | You, free | in | [S.2](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-15891) | `You/YouSheet.swift` | **Android's way** |  |
| SH-31 | You, signed out | out | [S.3](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-15962), [Dark](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=896-17561) | `You/YouSheet.swift`, `You/SignInDoors.swift` | **Android's way** | This phone, what it holds, the doors of SH-13, then the same four rows. |
| SH-32 | You, signed out and offline | out | 39d, [a proposal](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=834-12717) | `You/YouSheet.swift` (`signInNote`) | **Android's way** | The doors rest, *Sign-in needs a connection.* under them. |
| SH-33 | You, syncing paused | in, paused | [S.4](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16051) | `You/YouSheet.swift` | **Android's way** |  |
| SH-34 | You, update needed | both | [S.6](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16208) | `You/YouSheet.swift` (`getUpdate`) | **Android's way** | *Get the update* goes to the app’s own page in Google Play. |
| SH-35 | Windmill One's row in every state | in | [S.13](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=896-16709) | `WindmillOne/WindmillOneRow.swift` | **Android's way** | Without Windmill One the row says *Plan · Free*, and on the iPhone it offers Windmill One. It does so here once it can be bought here (step 33). A payment that did not go through and paying twice have a symbol beside their line, since colour alone may not carry it. |
| SH-36 | You at the largest text, and on a narrow phone | both | [S.14](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=896-16943), [S.15](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=896-17441) | `You/YouRows.swift` | **Same** | Draw at 320 dp and at 200 % text. |
| SH-37 | Account | in | [S.7](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16283) | `You/AccountScreen.swift` | **Android's way** | *Email*, *Google* and *Apple* under How you sign in, each with its address, or as its door while the account does not have it, then *Sign out* and *Delete account*. |
| SH-38 | Remove Google?, Remove Apple? | in | [24c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=72-8635) | `You/AccountScreen.swift` | **Same** | The iPhone's words, with the door's name. |
| SH-39 | That Google or Apple account already opens another Windmill account | in | [24d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=72-8722) | `AppModel.swift` | **Same** |  |
| SH-40 | Sign out? and with changes not yet confirmed: Keep, Discard, Cancel | in | [16c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2031), [16e](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=45-3936), [Roadmap 10.8](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1467-38454) | `You/YouSheet.swift` | **Same** | A stock dialog. It says *Your work stays in your account and leaves this phone.* where the iPhone says *Your pages and log*, since somebody may hold only roadmaps (consistency.md, 10.8). |
| SH-41 | Sign-out refused, one line under *Sign out* | in | 39h, [a proposal](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=846-13544) | `You/AccountScreen.swift` | **Same** |  |
| SH-42 | Signed out, changes kept | out | [16d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2085) | `WhereToStart.swift` | **Same** | Lands on SH-10. |
| SH-43 | Appearance: Light, Dark, System | both | [S.1](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=894-15369) | `You/YouRows.swift` (`AppearanceRow`) | **Same** | The rooms keep their own colours. The phone's wallpaper colours are not used. |
| SH-44 | Update required, over any screen but an open workout | both | none drawn | `WindmillApp.swift` (`UpdateRequiredAlert`) | **Android's way** | The same dialog: *Keep working on this phone*, *Get the update*. It never comes over an open workout: it waits until the workout and its receipt are closed ([consistency.md](../consistency.md) 11z, D1), and behind every other question, a broken store’s first of all. |
| SH-45 | The update could not be opened | both | none drawn | `WindmillApp.swift` (`UpdateFailure`) | **Same** |  |
| SH-46 | Not synced yet, behind You | in | [16f](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=278-5588), [16g](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=278-6172), [16h](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=278-6388), [16l](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=278-6592), [16m](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=278-6770), [16n](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=278-6930) | — | **Not at all** | The iPhone does not have it. S.4, S.6 and the rooms' own lines say what a person can act on. |

### 6 · Delete account

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-47 | Delete your account? | in | [27a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=47-3853), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=48-4031) | `AccountDeletion.swift` | **Same** |  |
| SH-48 | Email typed | in | [27b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=47-3922) | `AccountDeletion.swift` | **Android's way** | One question follows the red button: *Delete your account now?*, with *Delete account* and *Cancel*. |
| SH-49 | With changes not yet confirmed | in | [27f](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=91-5187), [27g](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=91-5256) | `AccountDeletion.swift` | **Android's way** | Where a damaged file was set aside (android.md §5.1) a line of its own says that it goes too, and may hold work that somebody else here hasn't sent. |
| SH-50 | With a subscription: reading the plan, it keeps charging, renewal off, plan not loaded, two of them | in | [35e](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=761-9927), [35a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=311-7598), [35c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=761-9770), [35d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=761-9847), [35b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=761-9691) | `AccountDeletion.swift`, `WindmillOne/DeletionPlanFact.swift` | **Android's way** | The sentence names the store that charges: Google Play, the App Store or the web. Draw the Google Play one. Apple’s says to cancel on the iPhone. One bought on the web says *windmill.works keeps charging until you cancel*, with no button and no link, as SH-86 and SH-91 have it: what the board’s note says of a button there does not hold. *Manage subscription* comes with the sale at Google Play (SH-88), where Google Play charges and where the plan could not be loaded. *Loading…* stands only where the answer takes longer than half a second. |
| SH-51 | Deleting…, then deleted | in, then out | [27c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=47-4071), [27d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=47-4149) | `AccountDeletion.swift` | **Same** |  |
| SH-52 | Couldn't delete; and nobody knows whether it was | in | [27e](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=47-4179) | `AccountDeletion.swift` | **Android's way** | Each reason in its own words over the one button: no answer (the iPhone's sentence), not now, and this phone's own failure stand over *Try again*; a newer app alone over *Get the update*; a session that has ended over *Sign in again*. Where nobody says whether the account went: *It’s not clear whether your account was deleted. Sign in again to check. If it was, that brings it back.* An account that is deleted and could not leave the phone yet has 27d, with *Its data is still on this phone.* over the date and *Try again* for *Done*. The two further states in the boards' note, a wrong date and a request that came too late, cannot happen here (android.md §7.3). |

### 7 · Turning on an AI feature

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-53 | Turn on Coach? | both | [36a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=689-8474), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9444) | `AiServices/AiServicesAsk.swift` | **Same** | A bottom sheet. Back is *Not now*. |
| SH-54 | Turn on Talk? | in | [36b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=689-8594), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9468) | `AiServices/AiServicesAsk.swift` | **Same** |  |
| SH-55 | Turn on echoes?, over the journal, which waits | both | [36c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=689-8674), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=693-9482) | `AiServices/AiServicesAsk.swift` | **Android's way** | Neither a drag nor Back closes it; Back leaves the app, as it does from the journal, and the question stands on the next open. |
| SH-56 | The ask at the largest text | both | [36d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=690-8692), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=714-9744) | `AiServices/AiServicesAsk.swift` | **Same** |  |
| SH-57 | After *Turn on* and after *Not now*, in Coach | both | [37a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=692-8733), [37b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=692-8801) | `AiServices/AiServicesModel.swift` | **Same** |  |
| SH-58 | After *Turn on* and after *Leave off*, in the journal | both | [37c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=692-8869), [37d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=715-9574) | `AiServices/AiServicesModel.swift` | **Same** |  |
| SH-59 | AI services, the page behind You | both | [S.8](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=896-15226), [mixed](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9672), [all off](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=716-9743) | `AiServices/AiServicesView.swift` | **Same** |  |

### 8 · Connected tools

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-60 | Nothing connected: Connect Claude, Copy address | in | [C.1](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=894-15472), [Dark](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=897-16539), [largest text](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=897-16960) | `Gym/Coach/ConnectedLogScreen.swift` (today's page) | **Same** | Draw the approved lighter design, C.1 to C.18, never today's page. It is built only after the iPhone and the server have it. |
| SH-61 | Another tool's menu | in | [C.3](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16351) | not built | **Same** |  |
| SH-62 | Allow, for Claude and for a tool Windmill does not know | in | [C.6](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-15612), [unknown tool](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=913-16676), [largest text](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=897-17006) | not built | **Same** |  |
| SH-63 | Allowed, for half a second | in | [C.8](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-15671) | not built | **Same** | Then Claude comes forward, by the system's own Back to the app before. |
| SH-64 | Refused: Claude, another tool, an expired address, an old connection | in | [C.7](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-15792), [only Close](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=917-16700), [expired](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=913-16624), [old connection](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=913-16530), [back from Claude](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=913-16577) | not built | **Same** |  |
| SH-65 | Deleting, asked on its own | in | [C.9](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-15733) | not built | **Same** |  |
| SH-66 | The list, one tool, Disconnect asks once | in | [C.10](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16455), [C.11](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16516), [asks](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16584) | not built | **Same** |  |
| SH-67 | Signed out, after Connect Claude | out | [C.12](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16791) | not built | **Same** | The doors of SH-13. |
| SH-68 | Syncing paused | in, paused | [C.13](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16835) | not built | **Same** |  |
| SH-69 | From Coach, half a screen | in | [C.15](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=897-16446) | not built | **Android's way** | From Coach it opens the page itself. One page, one shape. |
| SH-70 | The page inside Claude, and with no Windmill on the phone | both | [C.5](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16711), [no Windmill](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16752) | the web | **Not at all** | These are the web's. |
| SH-71 | ChatGPT | in | [C.17](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=895-16412) | not built | **Later** | Still a proposal on the iPhone. |

### 9 · Windmill One

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-72 | The offer with its picture and price | in | [31a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=307-6905), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=308-7458), [German](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=755-25650) | `WindmillOne/WindmillOneScreen.swift` | **Android's way** | The same screen. *Renews monthly until you cancel in Google Play.* No *Restore purchases* row: the app reads what Google Play holds each time the page opens. It is sold from the first public version, through Google Play's own purchase sheet (SH-75). |
| SH-73 | The offer on a small phone | in | [31a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=755-26710) | `WindmillOne/WindmillOneScreen.swift` | **Same** | Draw at 360 × 640 dp. |
| SH-74 | The store cannot be reached, so no price | in | [31b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=307-6982) | `WindmillOne/WindmillOneScreen.swift` | **Same** | *Couldn't reach Google Play.* |
| SH-75 | Google Play's own purchase sheet | in | [31c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=307-7066) | system | **Android's way** | The system draws it. One board with it over SH-72. |
| SH-76 | Waiting for the payment | in | [31d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=307-7143) | `WindmillOne/WindmillOneState.swift` | **Android's way** | Google Play allows payments that finish later, as cash in a shop. The words say that it waits for the payment, not for an approval. |
| SH-77 | Adding it to your account; Windmill One is on | in | [31e](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=307-7224), [31f](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=307-7306) | `WindmillOne/WindmillOneScreen.swift` | **Same** |  |
| SH-78 | Confirming; not confirmed; couldn't add it | in | [31g](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=307-7379), [31j](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=313-8653), [31k](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=757-9656) | `WindmillOne/WindmillOneScreen.swift` | **Same** |  |
| SH-79 | Cancelled; failed | in | [31h](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=307-7455), [31i](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=307-7498) | `WindmillOne/WindmillOneScreen.swift` | **Same** |  |
| SH-80 | Restore: checking, nothing found, couldn't reach the store | in | [32a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=308-8141), [32b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=308-8223), [32d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=757-9722), [32e](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=757-9803) | `WindmillOne/WindmillOneScreen.swift` | **Not at all** | Reading what Google Play holds is quiet and happens by itself. |
| SH-81 | What Google Play holds belongs to another Windmill account; or does not turn it on | in | [32c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=308-8295), [32f](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=757-9880) | `WindmillOne/WindmillOneScreen.swift` | **Android's way** | The same two answers, met on opening the page instead of after *Restore*. |
| SH-82 | The plan: active, renewal slack, cancelled and still on | in | [33a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=309-6993), [33a′](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=316-7973), [33b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=309-7062) | `WindmillOne/WindmillOneState.swift` | **Same** | Draw one paid by Google Play and one paid elsewhere. The numbers stand in rows of their own, each with its name before it. |
| SH-83 | The plan: payment problem still on, on hold, paused | in | [33c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=309-7122), [33d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=309-7174), [33e](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=309-7226) | `WindmillOne/WindmillOneState.swift` | **Same** | *Paused* is Google Play's own state; it is met here first. |
| SH-84 | The plan: ended, ended by a failed payment, refunded | in | [33f](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=309-7276), [33k](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=755-26312), [33g](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=309-7312) | `WindmillOne/WindmillOneState.swift` | **Android's way** | The page is called *Plan* and leaves out what Windmill One gives, for as long as nothing can be bought here (step 33). |
| SH-85 | The plan: loading, couldn't load, held without a subscription, test purchase | in | [33o](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=755-26530), [33h](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=309-7348), [33i](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=671-8358), [33l](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=755-26355) | `WindmillOne/WindmillOneState.swift` | **Android's way** | An answer that only a newer app can read is told apart from none at all: *Update Windmill to see your plan*, with no button, since trying again would not help. *Loading* and *couldn't load* are called *Plan*. |
| SH-86 | The plan: paying twice | in | [33j](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=671-8486) | `WindmillOne/WindmillOneScreen.swift` | **Same** |  |
| SH-87 | The plan: purchase received, still adding; couldn't add it | in | [33m](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=755-26438), [33n](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=755-26483) | `WindmillOne/WindmillOneState.swift` | **Same** |  |
| SH-88 | Manage subscription, then back on the page | in | [34a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=310-7361), [34b](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=310-7435) | `WindmillOne/StoreKitActions.swift` | **Android's way** | *Manage subscription* opens Google Play at this subscription. |
| SH-89 | Request a refund | in | [34c](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=310-7508) | `WindmillOne/StoreKitActions.swift` | **Android's way** | Google Play has no refund sheet for an app to raise. The row opens Google Play's page for it. |
| SH-90 | The store's own message on a failed payment | in | [34d](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=310-7582) | `WindmillOne/StoreKitActions.swift` | **Android's way** | Google Play draws a short message at the foot. One board with it. |
| SH-91 | A plan bought on the iPhone or the web, seen on Android | in | [33a](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=309-6993) | `WindmillOne/WindmillOneState.swift` | **Same** | Says which shop bills it and that it is managed there, without a link to that shop. One bought on the web is said to be managed where it was bought, with no address, and is looked at once more with the sale (step 33). |

### 10 · Outside the app, and Android's own

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| SH-92 | Long press on the launcher icon: Write tonight; Start the last routine, or Open workout | both | [22](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2251), [Light](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=73-5253) | `QuickActions.swift` | **Android's way** | The system's app shortcuts. Draw their three small icons. |
| SH-93 | Night three: the nudge offer, and the system's question | both | [18](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2106), [19](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-2145) | not built | **Later** | The iPhone does not have it either. |
| SH-94 | The app's language | both | — | — | **Android's way** | The system's own page for the app's language, where the phone has one; the phone's language where it has none. No row of ours. |
| SH-95 | Wide windows: You and its pages, the introduction and Where to start? | both | — | — | **Android only** | Draw at 840 dp: a foldable open and a tablet. One column of at most 592 dp in the middle, as in every room; nothing is stretched, and nothing stands beside it. You has no tabs, so it has no rail. |
| SH-96 | A new phone set up from the old one: signed in without a question | in | — | — | **Android only** | Google Play asks this of every app with an account from April 2027. Nothing of its own to draw: the first open lands on SH-21, and the introduction is skipped. Until the key is there, and wherever it did not come over, it opens paused (SH-25, SH-33) with all that was on the old one. |

## Roadmap

### 1 · Board

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-001 | Board at rest: title, Up next, Locked, Done, the foot | both | [F.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-35048), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-35224) | `Roadmap/RoadmapRoom.swift`, `Roadmap/Board/RoadmapBoard.swift` | **Same** | The foot's two controls, *Ask Coach* and the plus, stand above the gesture bar. |
| RM-002 | Something just completed; a moment later; Done, its row swiped | both | [F.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-78496), [F.6](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-78674), [F.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-78844) | `Roadmap/Board/BoardRow.swift` | **Android's way** | A swipe acts when it passes the threshold; no button is left standing behind the row. Swipe right completes, or resets under Done. Swipe left asks before it deletes. Each swipe has its twin in the long-press menu. |
| RM-003 | Row's long-press menu | both | [F.8](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-79706) | `Roadmap/Board/BoardRow.swift` | **Android's way** | A stock drop-down menu at the row, with a haptic. The row is not lifted out of the list. |
| RM-004 | Row that opens a roadmap: its menu, swiped to *Open* | both | [07.9](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-45010), [07.1b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-29150) | `Roadmap/Board/BoardRow.swift` | **Android's way** | As RM-002 and RM-003. |
| RM-005 | Deleting a step asks once | both | [F.9](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-79860) | `Roadmap/Deleting/DeleteQuestions.swift` | **Same** | A stock dialog. |
| RM-006 | Deleting a step that owns a roadmap, a branch, the last starting step | both | [F.27](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2007-38948), [02.9](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-27672), [02.12](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-55468) | `Roadmap/Deleting/DeleteQuestions.swift` | **Same** |  |
| RM-007 | Selecting several, and recoloring them | both | [F.31](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2017-39474), [02.11](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-54801) | `Roadmap/Board/BoardSelection.swift` | **Android's way** | The bar turns into the selection bar with its count and its Close; the verbs stand in the foot's place. Back ends the selection. |
| RM-008 | Refused: a roadmap keeps one starting step; no steps yet | both | [F.29](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2020-40556), [02.15](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-56519) | `Roadmap/Board/RoadmapBoard.swift` | **Same** |  |
| RM-009 | Every step done | both | [01.12](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-61896) | `Roadmap/Board/RoadmapBoard.swift` | **Same** |  |
| RM-010 | 5,000 steps | both | [F.23](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-83660) | `Roadmap/Board/BoardReading.swift` | **Same** |  |
| RM-011 | A narrow phone | both | [F.24](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-84229) | `Roadmap/Board/RoadmapBoard.swift` | **Same** | 320 dp. |
| RM-012 | The largest text | both | [F.25](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-84572), [12.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-62819) | `Roadmap/Board/RoadmapBoard.swift` | **Same** | 200 %. |
| RM-013 | Find: opened with its kinds, in use, no match | both | [F.21](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-84181), [F.22](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-83450) | `Roadmap/Board/RoadmapBoard.swift`, `Roadmap/Components/RoomFoot.swift` | **Android's way** | The field rides the keyboard from the foot, as on the iPhone. The first Back lowers the keyboard, the second closes Find. |
| RM-014 | The foot's *+* held: New Step, Paste Steps | both | [02.16](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-56606), [nothing to paste](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1598-33080) | `Roadmap/Components/RoomFoot.swift` | **Android's way** | A stock drop-down menu. |
| RM-015 | Paste not allowed by the system | both | [02.16c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1598-33252) | — | **Not at all** | Android has no such question. |
| RM-016 | Pasted steps read back; added; can't be added; the roadmap changed elsewhere | both | [02.17](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-56903), [02.18](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-57395) | `Roadmap/Board/PasteSteps.swift` | **Same** |  |
| RM-017 | Told once after a sync; a step is back; a step made with no connection | in | [F.10](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-79917), [10.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-63859), [10.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-59093) | `Roadmap/Landing/Landed.swift` | **Same** |  |
| RM-018 | A step that landed: its row and its page | in | [10.2](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-59348), [10.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-63443) | `Roadmap/Landing/Landed.swift` | **Same** |  |
| RM-019 | Coach works while the Board is open; it has answered | both | [F.16](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-82519), [F.17](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-82565) | `Roadmap/Components/RoomFoot.swift` | **Same** |  |

### 2 · Graph

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-020 | Graph at rest | both | [F.2](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-35249), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-35392) | `Roadmap/Graph/RoadmapGraph.swift`, `RoadmapGraphCanvas.swift` | **Same** | Pan, pinch, double tap and one-finger zoom. The system keeps the two side edges for Back, so a pan starts inside them. |
| RM-021 | A step selected | both | [F.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-35401) | `Roadmap/Graph/RoadmapGraph.swift` | **Same** | Back clears the selection first. |
| RM-022 | Next is off the screen | both | [F.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-78321) | `Roadmap/Graph/RoadmapGraph.swift` | **Same** |  |
| RM-023 | Pinched in; *Fit* | both | [04.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-47925), [04.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-48066) | `Roadmap/Graph/RoadmapGraphCanvas.swift` | **Same** |  |
| RM-024 | A step that opens a roadmap; a roadmap with no steps | both | [04.6](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-48141), [04.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-48288) | `Roadmap/Graph/RoadmapGraph.swift` | **Same** |  |

**Lines of the map.** A line that leaves a step that is Done is lit: `map/connector-lit`, 2 dp. Any other line rests:
`map/connector`, 1.5 dp. Both scale with the zoom; a resting line is never under 1 dp, a lit one never under 1.5 dp.
Where they meet, the lit one is on top.

**A locked step.** A pale disc in a ring of its kind, 1.5 dp, drawn inside the disc's edge. The ring scales with the
zoom and is never under 1.25 dp. When the step is drawn under 18 dp, its inner dot is left out; Done and Up next keep
theirs. Each of the six kinds has its own locked colours: `kind-locked/<kind>-fill`, `-ring` and `-glyph`. Disc and dot
are the iPhone's; the ring is Android's own, a tone of the kind that stands at 3:1 or more against `surface`.

**An Up next step.** Its ring is `primary`, 2 dp; it scales with the zoom and is never under 1.25 dp.

**Coach's review** draws its graph with the same lines and steps. A link that Coach removes is dotted in `outline`, with
a minus in its middle, at every width; one it adds is dashed in `primary`. No other line is broken.

**Contrast.** Lines and locked rings stand at 3:1 or more against `surface`. The pale disc does not, and is not meant
to: the ring carries the meaning.

### 3 · Titles, lists and Activity

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-025 | Title menu | both | [F.18](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-82771) | `Roadmap/RoadmapRoom.swift` | **Android's way** | The title is a button with a small arrow; it opens a stock drop-down menu. |
| RM-026 | Title menu holding *Set Aside* | both | [10.5a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-63930) | `Roadmap/RoadmapRoom.swift` | **Android's way** |  |
| RM-027 | All Roadmaps | both | [01.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-45024) | `Roadmap/Roadmaps/RoadmapsList.swift` | **Same** | A page; Back returns to the Board. |
| RM-028 | Delete Roadmap? | both | [01.10](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-50392) | `Roadmap/Deleting/DeleteQuestions.swift` | **Same** |  |
| RM-029 | No roadmap yet | both | [01.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-36354), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-37767) | `Roadmap/RoadmapRoom.swift` | **Same** |  |
| RM-030 | Before the first read, signed in | in | [01.5b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1597-32989) | `Roadmap/RoadmapRoom.swift` | **Same** | Under the ring stands *Still syncing*. Without a connection it is *Needs a connection*. |
| RM-031 | Couldn't read this phone's copy; couldn't load from the account | both | [01.5c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1597-33044), [10.9](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1468-37895) | `Roadmap/RoadmapRoom.swift` | **Same** |  |
| RM-032 | New roadmap, and *Start from* a copied plan or a file | both | [01.6](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-36413), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-37814) | `Roadmap/Roadmaps/NewRoadmap.swift` | **Android's way** | A full-screen form: Close at the leading side, *Create* at the trailing one. *A File* opens the system's document picker. |
| RM-033 | A pasted plan read back; planted | both | [01.8](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-37202), [01.8b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-49996) | `Roadmap/Roadmaps/NewRoadmap.swift` | **Same** |  |
| RM-034 | The file can't be read, or is too large | both | [01.8c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1597-33090) | `Roadmap/Roadmaps/NewRoadmap.swift` | **Same** |  |
| RM-035 | Ready-made quests | both | 01.7 | — | **Not at all** | Set aside on the iPhone. |
| RM-036 | Activity | in | [01.13](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-62283) | `Roadmap/Activity/RoadmapActivity.swift` | **Same** |  |
| RM-037 | Activity, nothing yet | both | [01.15](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-62535) | `Roadmap/Activity/RoadmapActivity.swift` | **Same** |  |
| RM-038 | Activity, signed out | out | [01.13b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1597-32873) | `Roadmap/Activity/RoadmapActivity.swift` | **Same** |  |
| RM-039 | Roadmap Details: share, history, export, delete | both | [F.20](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-83214) | `Roadmap/Details/RoadmapDetails.swift` | **Same** |  |
| RM-115 | All Roadmaps, with folders | both | [FI.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-83932), [Light](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-86223) | `Roadmap/Roadmaps/RoadmapsList.swift` | **Android's way** | *New roadmap* stays at the foot, in one tap. *New folder* is a symbol in the top bar, in place of FI.2's menu, and is there before the first folder too. |
| RM-116 | Inside a folder; an empty one | both | [FI.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-84432), [Light](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-86240), [FI.6](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-84949) | `Roadmap/Folders/FolderPage.swift` | **Android's way** | A page. Its menu stands in the top bar, and *New roadmap* at the foot makes one in the folder. |
| RM-117 | A folder's menu | both | [FI.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-84616) | `Roadmap/Folders/FolderPage.swift` | **Android's way** | Also on the held row of the folder, and its acts are TalkBack's too. |
| RM-118 | New folder, Rename, and a name already taken | both | [FI.8](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-85569) | `Roadmap/Folders/RoomFolders.swift` | **Android's way** | What is wrong with a name is said under the field, as every Android form says it. |
| RM-119 | Find looks through every folder | both | [FI.11](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-86086) | `Roadmap/Roadmaps/RoadmapsList.swift` | **Same** | |
| RM-120 | Move to Folder | both | [FI.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-84797), [FI.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-85379) | `Roadmap/Folders/MoveRoadmap.swift` | **Android's way** | A swipe to the right, across from Delete's to the left, and a line in the held row's menu. The sheet has no cross. |
| RM-121 | Roadmap Details, the folder | both | [FI.10](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-85620) | `Roadmap/Details/RoadmapDetails.swift` | **Same** | |
| RM-122 | A folder deleted, with its roadmaps or alone | both | [FI.9](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2294-85596) | `Roadmap/Deleting/DeleteQuestions.swift` | **Android's way** | A dialog with both answers and *Cancel*. There is no Undo, so it says that this is final. It says that the guide goes too for a folder with roadmaps as well, which the iPhone says only for one without. |
| RM-123 | A folder's guide | both | none of its own: [08.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-52217) and [08.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-52792) of a roadmap's | `Roadmap/Guide/RoadmapGuide.swift` | **Android's way** | The page of a roadmap's guide, with who reads it beneath the words. Once the folder is deleted elsewhere, *Copy* stands in the tick's place. |

### 4 · The step

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-040 | A full step: card, note, subtasks, links, the verb at the foot | both | [S.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-77754), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-81119) | `Roadmap/Step/RoadmapStepPage.swift`, `StepCard.swift` | **Same** |  |
| RM-041 | A bare step | both | [S.2](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-77863) | `Roadmap/Step/RoadmapStepPage.swift` | **Same** |  |
| RM-042 | Locked, Done, just completed | both | [S.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-77948), [S.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-78064), [S.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-78155) | `Roadmap/Step/RoadmapStepPage.swift` | **Same** |  |
| RM-043 | A step that opens a roadmap; its line open | both | [S.6](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-78939), [S.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-79034), [07.2](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-29408), [07.2b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-29678) | `Roadmap/Step/RoadmapStepPage.swift`, `Roadmap/Nested/OpenedRoadmap.swift` | **Same** |  |
| RM-044 | A step of a shared roadmap | both | [S.8](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-79172) | `Roadmap/Step/RoadmapStepPage.swift` | **Same** |  |
| RM-045 | Adding a subtask; deleting a note or a subtask | both | [S.9](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-79285), [S.16](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-80759) | `Roadmap/Step/StepCard.swift` | **Android's way** | Rows swipe as in RM-002. Cross and tick stand at the foot, under a thumb. |
| RM-046 | Editing the text; words not saved; Discard Changes? | both | [S.10](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-79457) | `Roadmap/Step/StepEditor.swift`, `StepWords.swift` | **Android's way** | Back asks *Discard Changes?* when there is something to lose. Cross and tick stand at the foot, under a thumb. |
| RM-047 | The step's *…* menu | both | [S.11](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-80147) | `Roadmap/Step/RoadmapStepPage.swift` | **Android's way** | A stock drop-down menu from the bar. |
| RM-048 | Details: kind, requires, opens, links | both | [S.12](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-80233) | `Roadmap/Step/StepDetails.swift` | **Same** | The name is written as its field is left. |
| RM-049 | New link | both | [03.11](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-35343) | `Roadmap/Step/StepCard.swift` | **Android's way** | Cross and tick stand at the foot, under a thumb. |
| RM-050 | Requires, and a loop in the picker | both | [S.15](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-80608), [05.6b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-39539) | `Roadmap/Step/StepDetails.swift` | **Same** |  |
| RM-051 | History of a step; a reader's History | both | [03.12](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-35682), [03.12b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1599-33429) | `Roadmap/Step/RoadmapStepPage.swift` | **Same** |  |
| RM-052 | The step at the largest text | both | [12.2](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-62922) | `Roadmap/Step/RoadmapStepPage.swift` | **Same** |  |

### 5 · New step

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-053 | New Step, and where it lands | both | [S.13](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-80337), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-81141) | `Roadmap/Step/NewStep.swift` | **Android's way** | A bottom sheet over the keyboard, as on the iPhone. Closing it with words in it asks *Discard Step?* |
| RM-054 | New Step with its details open | both | [S.14](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-80490) | `Roadmap/Step/NewStep.swift` | **Same** | The rows are those of RM-048. A tap on the name folds them, and the keyboard is back. |
| RM-055 | No name yet; created and shown in its place | both | [05.6a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-39156), [05.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-40045) | `Roadmap/Step/NewStep.swift` | **Same** |  |
| RM-056 | New Step at the largest text | both | [12.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-63003) | `Roadmap/Step/NewStep.swift` | **Same** |  |
| RM-057 | Coach inside New Step | both | [05.9](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-40530) | — | **Not at all** | The iPhone took it out of the form; a step is asked for in Coach. |

### 6 · Kinds and the guide

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-058 | Kinds, a kind, Add Kind | both | [06.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-30152), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-44257), [06.2](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-30534), [06.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-30977) | `Roadmap/Kinds/RoadmapKinds.swift` | **Same** |  |
| RM-059 | Six kinds; removing one; recolored | both | [06.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-31494), [06.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-31893), [06.6](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-32695) | `Roadmap/Kinds/RoadmapKinds.swift` | **Same** | A swipe on a kind that steps wear says why it stays. |
| RM-060 | Guide, no guide yet | both | [08.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-52217), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-53812), [08.2](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-52495) | `Roadmap/Guide/RoadmapGuide.swift` | **Same** |  |
| RM-061 | Editing the guide, near and over its limit | both | [08.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-52792), [08.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-53154) | `Roadmap/Guide/GuideSheet.swift` | **Android's way** | Cross and tick stand at the foot, under a thumb. |
| RM-062 | Guides from above | both | [08.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-53516) | `Roadmap/Guide/GuideSheet.swift` | **Same** |  |

### 7 · A roadmap opened by a step

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-063 | The Board with a step that opens a roadmap | both | [07.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-28937), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-49284) | `Roadmap/Board/BoardRow.swift` | **Same** |  |
| RM-064 | Gone into, and the way back | both | [F.35](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2021-40239), [07.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-29887) | `Roadmap/RoadmapRoom.swift` | **Android's way** | Back goes up one roadmap, with the system's preview of where it leads, and through the step's page where the way led over it. The title's menu shows the roadmaps that lead here, and leads to each. |
| RM-065 | Back held lists the way | both | [F.36](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2021-40325) | system | **Not at all** | Android has no such list. Tapping the title shows where the roadmap sits. |
| RM-066 | Done by its roadmap; no steps; loops back; can't be found | both | [07.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-39489), [07.5a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-39708), [07.5b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-39920), [07.5c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-40129), [07.5d](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-40295) | `Roadmap/Nested/OpenedRoadmap.swift` | **Same** |  |
| RM-067 | Attach a roadmap: the list, none yet, already opens one | both | [07.6](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-40816), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-49573), [07.6b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-40919), [07.6c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-41077) | `Roadmap/Nested/AttachRoadmap.swift` | **Same** |  |
| RM-068 | Someone else's address; nothing at that address | both | [07.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-41245), [07.7b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-41385) | `Roadmap/Nested/AttachRoadmap.swift` | **Same** |  |
| RM-069 | Fork it first: offline, signed out | both | [07.12a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-49055), [07.12b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-49223) | `Roadmap/Nested/AttachRoadmap.swift` | **Same** |  |
| RM-070 | A Done mark set aside; detached | both | [07.8b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-44759), [07.10](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-45328) | `Roadmap/Nested/OpenedRoadmap.swift` | **Same** |  |
| RM-071 | A subtree and its *…* menu | both | [07.11](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-45533), [07.11b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1660-34642) | `Roadmap/Nested/OpenedRoadmap.swift` | **Same** |  |
| RM-072 | Attach a roadmap as an outline: the list, one open, Find, from inside a subtree | both | [14.1](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1894-39602), [14.2](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1894-39724), [14.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1894-39877), [14.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1894-40010) | `Roadmap/Nested/AttachRoadmap.swift` | **Same** | These replace the list of RM-067 where the two differ. |
| RM-073 | A step that opens a subtree of another roadmap: Board, its page, gone in, two steps opening the same one | both | [14.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1897-39900), [14.6](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1897-40384), [14.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1897-40535), [14.8](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1897-40133) | `Roadmap/Nested/OpenedRoadmap.swift` | **Same** |  |
| RM-074 | Completed elsewhere: its followers move up | both | [14.10](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1898-40592), [14.10b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1898-40918) | `Roadmap/Nested/OpenedRoadmap.swift` | **Same** |  |
| RM-075 | The band that names steps completed elsewhere | both | [14.9](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1898-40365) | not built | **Not at all** | The owner left it out. |
| RM-076 | Delete questions that count what else goes; the roadmap it opened is gone | both | [14.11](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1898-41437), [14.12](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1898-41708), [14.13](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1898-41208) | `Roadmap/Deleting/DeleteQuestions.swift` | **Same** |  |

### 8 · Sharing, links and export

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-077 | Share: private, public, with subtrees | in | [09.1a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-42479), [09.1b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-42771), [09.1c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-28026) | `Roadmap/Sharing/RoadmapShare.swift` | **Android's way** | *Share Link* opens the system's share sheet. |
| RM-078 | Public or private, not yet sent; no connection | in | [09.1d](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1789-38811), [09.1f](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1789-39372), [09.1e](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1789-39185) | `Roadmap/Sharing/RoadmapShare.swift` | **Same** |  |
| RM-079 | Share at the largest text | in | [09.1g](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1789-39554) | `Roadmap/Sharing/RoadmapShare.swift` | **Same** |  |
| RM-080 | Share, signed out; signed out with no connection | out | [09.2a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-43077), [09.2b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-43380) | `Roadmap/Sharing/RoadmapShare.swift` | **Same** | Its *Sign In* opens SH-15. |
| RM-081 | Export | both | [09.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1465-43672) | `Roadmap/Sharing/RoadmapExport.swift` | **Android's way** | The system's *save a document* picker stands where the iPhone's file exporter stands. |
| RM-082 | A reader's cover: Board and Graph | both | [F.37](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2021-40510), [F.38](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2021-40607), [09.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-28155), [09.5a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-28299) | `Roadmap/Sharing/RoadmapCoverScreen.swift` | **Same** |  |
| RM-083 | A reader's step page | both | [09.5b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-28557) | `Roadmap/Sharing/RoadmapCoverScreen.swift` | **Same** |  |
| RM-084 | Forking; forked; fork with no connection | in | [09.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-28763), [09.8](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-43693), [09.9b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-43945) | `Roadmap/Sharing/RoadmapFork.swift` | **Same** |  |
| RM-085 | Fork, signed out | out | [09.9a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-43764) | `Roadmap/Sharing/RoadmapFork.swift` | **Same** | Opens SH-15. |
| RM-086 | The link can't open: signed in, signed out, no connection | both | [09.10a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-44091), [09.10b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-44162), [09.11](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-58584) | `Roadmap/Sharing/RoadmapCoverScreen.swift` | **Same** |  |
| RM-087 | A Windmill link tapped in another app | both | — | `Roadmap/Sharing/RoadmapLinks.swift` | **Android's way** | A verified link opens the app. Back returns to the app it came from. |
| RM-088 | The public gallery | both | 09.12a | — | **Not at all** | Ruled out on the iPhone. |

### 9 · Set aside

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-089 | Set Aside, the list | both | [10.5b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-64431) | `Roadmap/Landing/SetAside.swift` | **Same** | A page with a cross. |
| RM-090 | A change's menu; Discard? | both | [10.5c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-64753) | `Roadmap/Landing/SetAside.swift` | **Android's way** | A stock drop-down menu, then a stock dialog, for one change as for all of them. |
| RM-091 | Refused before it is written: a roadmap at its limit, a hue in use, a link that would loop | both | [10.6a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1467-37161), [10.6b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1467-37236), [10.6c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1467-37670) | `Roadmap/Step/NewStep.swift`, `Roadmap/Kinds/RoadmapKinds.swift`, `Roadmap/Step/StepDetails.swift` | **Same** |  |

### 10 · Coach

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-092 | Coach opened, a new chat | both | [F.11](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-81495) | `Roadmap/Coach/RoadmapCoachPage.swift`, `CoachChat.swift` | **Same** | Coach is a page, so Back returns to the Board. |
| RM-093 | What Coach writes and asks; an answer in prose | both | [F.15](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-82409), [F.12](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-81723), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-81852), [11T.3](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1980-42486) | `Roadmap/Coach/CoachChat.swift`, `Coach/Transcript/*` | **Same** |  |
| RM-094 | Working: the line that says what it does | both | [11T.2](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1980-42392), [11T.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1980-42597) | `Roadmap/Coach/CoachChat.swift` | **Same** |  |
| RM-095 | Jump to latest | both | [11T.6](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1980-42941) | `Coach/Transcript/*` | **Same** |  |
| RM-096 | A proposal under an answer | both | [F.13](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-81872), [11T.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1980-42772) | `Roadmap/Coach/CoachChat.swift` | **Same** |  |
| RM-097 | Coach opened from a step | both | [F.14](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-81998) | `Roadmap/Coach/RoadmapCoachPage.swift` | **Same** |  |
| RM-098 | New Chat; History; a conversation deleted, and the question before it | both | [11.6b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-33575), [11.7](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-34195), [11.7b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1686-34127), [F.30](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2017-39681) | `Roadmap/Coach/RoadmapCoachPage.swift` | **Same** |  |
| RM-099 | What Coach Read | both | [11.8](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-34585) | `Roadmap/Coach/RoadmapCoachPage.swift` | **Android's way** | A bottom sheet. |
| RM-100 | Review: Graph and Changes | both | [11.10](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-42241), [Dark](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-61628), [11.11](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-42665) | `Roadmap/Coach/CoachReview.swift` | **Same** |  |
| RM-101 | What a removal costs; a step it changes was deleted; refused at the limit; two kinds recolored | both | [11.11b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-43090), [11.11c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1687-34314), [F.28](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2017-39143), [F.32](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2020-40497) | `Roadmap/Coach/CoachReview.swift` | **Same** |  |
| RM-102 | Applied, and what the card keeps; applied offline | both | [F.33](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2018-39603), [F.34](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2018-39770), [11.15](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-46917) | `Roadmap/Coach/CoachChat.swift` | **Same** |  |
| RM-103 | Rejected; out of date; replaced by a newer one; still arriving; a delete still held; the roadmap gone | both | [11.13](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-46031), [11.14](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-46413), [11.9b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-41813), [11.14b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1688-34513), [11.14c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1688-34781), [11.14d](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1688-35049) | `Roadmap/Coach/CoachWords.swift` | **Same** |  |
| RM-104 | A photo: Take Photo, Photo Library, Choose File; its draft; a proposal from it | both | [11.16a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-47183), [11.16b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-50968), [11.16c](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-51125) | `Roadmap/Coach/CoachComposer.swift` | **Android's way** | The system's camera, its photo picker and its document picker. None of them needs a permission. |
| RM-105 | Coach changes the roadmap, signed out | out | [11.18](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-51866) | `Roadmap/Coach/CoachChat.swift` | **Same** |  |
| RM-106 | The allowance is used: signed out, signed in, the service's shared one | both | [11.19a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-51941), [11.19b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-59420), [11.20](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-59778) | `Roadmap/Coach/CoachComposer.swift` | **Same** | Signed in it leads to Windmill One where that is sold, and to nothing where it is not. |
| RM-107 | No connection | both | [11.21](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-60051) | `Roadmap/Coach/CoachComposer.swift` | **Same** | It goes by the network of the phone, as every page of Roadmap does. |
| RM-108 | Before Coach opens: loading, a build that is too old | both | [11.22a](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-60397), [11.22b](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-60642) | `Roadmap/Coach/RoadmapCoachPage.swift` | **Same** |  |
| RM-109 | Review at the largest text; at 320 dp | both | [12.4](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-63123), [12.5](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-63281) | `Roadmap/Coach/CoachReview.swift` | **Same** |  |
| RM-110 | Coach answers on another device | in | none drawn | `Roadmap/Coach/RoadmapCoachPage.swift` | **Same** | *Answering on another device…* |

### 11 · Android's own

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| RM-111 | Wide windows: Board and step side by side; Graph and step side by side | both | — | — | **Later** | 1.0 keeps one column of readable width with the foot centred under it. Draw that for 1.0, at 840 dp; two panes are drawn when that step comes. |
| RM-112 | Text shared from another app: a new roadmap, or steps for one | both | — | — | **Later** | It lands on RM-016 or RM-033, already drawn. |
| RM-113 | iOS 18's forms of these screens | both | 12.6 to 12.10 | — | **Not at all** |  |
| RM-114 | Report this answer: a row in the long-press menu of Coach's answer, a stock dialog that says what is sent and takes a few words, and the line after it | both | — | — | **Android only** | Google Play asks an app whose AI answers for a way to report an answer without leaving it. The iPhone has none. One dialog for both rooms: draw it here, GY-89 shows it over Gym. |

## Gym

### 1 · First open and Coach's setup

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| GY-01 | Coach's greeting: bring a program, a photo, or start plain | out and in | [01.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-3783), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-4925), [01.2](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-3860) | `Gym/Coach/CoachOnboarding.swift`, `CoachTab.swift` | **Same** |  |
| GY-02 | Choosing a photo; the photo in the composer | both | [01.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1283-40423), [01.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-3934), [01.5](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1589-39166) | `Gym/Coach/CoachTab.swift`, `Coach/CoachPhoto` | **Android's way** | The system's photo picker, which needs no permission. |
| GY-03 | Thinking; Coach asks a choice | both | [01.6](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-4264), [01.17](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1283-41514) | `Gym/Coach/CoachOnboarding.swift` | **Same** |  |
| GY-04 | A draft to review: several routines, one routine | both | [01.7](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-4370), [01.14](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1217-26167) | `Gym/Coach/CoachOnboarding.swift` | **Not at all** | The drafts of a setup come only from answers an iPhone kept of the route before the AI service. There Coach saves a routine at once, by `create_routine`, so there is no draft to review. |
| GY-05 | Routines saved | both | [01.8](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-4471) | `Gym/Coach/CoachOnboarding.swift` | **Same** | Without drafts rejected or kept on the phone, for the reason in GY-04. |
| GY-06 | A routine one tap from Start | both | [01.9](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1182-4650) | `Gym/Routines/RoutinesTab.swift` | **Same** |  |
| GY-07 | The allowance used: signed out, signed in | both | [01.10](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-4600), [01.11](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-4678), [01.12](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-4754) | `Coach/CoachCap`, `Gym/Coach/CoachTab.swift` | **Same** | As RM-106. |
| GY-08 | After signing in and adding the phone's work | in | [01.13](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1173-4833) | `Gym/Coach/CoachOnboarding.swift` | **Same** |  |

### 2 · Routines

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| GY-09 | Routines: the list, a proposal's row, the tab bar | both | [02L.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1992-18823), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1993-19022), [02L.1P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2012-19484) | `Gym/GymRoom.swift`, `Gym/Routines/RoutinesTab.swift` | **Android's way** | The three tabs stand in the stock navigation bar; *The log* wears a stock badge. *New routine* is the plus at the end of the top bar. |
| GY-10 | No routines yet | both | [02.7](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1149-2477), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1149-2538) | `Gym/Routines/RoutinesTab.swift` | **Same** |  |
| GY-11 | A row's menu and its swipe | both | none drawn | `Gym/Routines/RoutinesTab.swift` | **Android's way** | Long press opens a stock menu. Swiping left asks before it deletes. |
| GY-12 | A workout under way, seen from the tabs | both | [02L.7](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1992-19539), [03.5](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1135-1996) | `Gym/GymRoom.swift` (`tabViewBottomAccessory`) | **Android's way** | A bar above the navigation bar, as Android's players have. Tapping it opens the workout. |
| GY-13 | A routine: summary with *Start* pinned | both | [02L.7](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1992-19539), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1993-19470) | `Gym/Routines/RoutinesTab.swift` | **Same** |  |
| GY-14 | A routine not on this phone yet; no longer in your program | in | none drawn | `Gym/Routines/RoutinesTab.swift` | **Same** | The page fills by itself, so there is no *Refresh*. Until the whole gym is here it says besides that the rest needs a connection. A tablet is called a device. |
| GY-15 | The editor; its rows moved and deleted; a new, empty routine | both | [02L.2](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1992-18934), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1993-19052), [02L.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1992-19044), [R.19](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2381-18221) | `Gym/Routines/RoutineEditor.swift` | **Android's way** | A full-screen form: Close, *Save*. Rows are dragged by a handle that is always there; Android has no edit mode for a list. *Save* without a name says *Name it to save it.* under the name. A new routine that was saved opens. |
| GY-16 | Leaving with changes | both | [02.17](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1367-10295) | `Gym/Routines/RoutineEditor.swift` | **Same** | Back asks it too. |
| GY-17 | Movement picker; no movement by that name; the catalogue didn't load | both | [02L.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1992-19179) | `Gym/Routines/MovementPicker.swift` | **Same** | Each movement says its last set and when that was, as on the iPhone. *The catalogue didn't load* has no state here: the movements every account has are built into the app, and a person's own are read from the phone's copy, so the list never waits for a connection. A workout's first picker, where the gym has no routine and no set yet, ends with *Build my routine*: Coach opens with the sentence in the field, not sent. |
| GY-18 | Create movement; equipment and where it applies | both | [02.14](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1367-9840), [02.18](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1371-39283) | `Gym/Routines/MovementPicker.swift`, `MovementForm.swift` | **Android's way** | What was begun for a workout stays until its picker closes, so leaving the form asks nothing there. |
| GY-19 | A movement's form: sets, reps, load, rest | both | [02L.5](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1992-19295), [02L.6](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1992-19404) | `Gym/Routines/MovementForm.swift` | **Android's way** | Values that the iPhone turns on a wheel are typed on the number keyboard, or picked in a stock list where there are few (rest). |
| GY-20 | Targets that can't be | both | [02.16](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1367-10145) | `Gym/Routines/MovementForm.swift` | **Same** |  |
| GY-21 | A routine's history | both | [02.13](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1283-42123) | `Gym/Routines/RoutineEditor.swift` | **Same** |  |
| GY-22 | Coach's change to a routine: the sheet, out of date, a removal asks | both | [02L.9P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2014-19570), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2020-20355), [02L.10P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2015-19665), [02L.11P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2034-59779) | `Gym/Coach/ProposalSheet.swift` | **Same** |  |
| GY-23 | A movement's form at large text | both | [02L.8](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1992-19789) | `Gym/Routines/MovementForm.swift` | **Same** | 200 %. |

### 3 · Workout

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| GY-24 | The rack at rest | both | [03.23A](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1940-16624), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1940-16669) | `Gym/Workout/WorkoutScreen.swift` | **Same** | The screen stays on while the open workout is in front, as on the iPhone: a flag of the window, not a wake lock. A set's note stands under its numbers, two lines of it at most. TalkBack turns the dots by a swipe up or down. |
| GY-25 | Before the first load: first time, last time unread, no movement yet | both | [03.34b](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1940-17254), [03.34c](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1940-17344), [03.34a](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1940-17164) | `Gym/Workout/WorkoutScreen.swift` | **Same** |  |
| GY-26 | Typing the load | both | [03.23D.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2089-22046), [03.30 keyboard](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1940-17074), [D.5](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2089-22565) | `Gym/Workout/WorkoutScreen.swift` | **Android's way** | Android's number keyboard has its own Done key, so the iPhone's row with a tick is not needed. The `±` key stays in the ladder. A comma and a dot are the same mark, here and wherever a load or a weight is typed (android.md D-23). |
| GY-27 | A signed load, for assisted movements | both | [03.30](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1940-16984), [D.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2089-22300) | `Gym/Workout/WorkoutScreen.swift` | **Same** |  |
| GY-28 | A set has landed | both | [D.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2089-22433) | `Gym/Workout/WorkoutScreen.swift` | **Same** | With Android's confirm haptic. |
| GY-29 | Resting; the target reached; no target set | both | [03.20](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1707-14149), [03.21](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1708-14178), [03.22](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1708-14264) | `Gym/Workout/WorkoutScreen.swift` | **Same** | One light haptic while the app is in front. No sound and no countdown. |
| GY-30 | Choosing the reps | both | [03.24](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1708-14490) | `Gym/Workout/WorkoutScreen.swift` | **Android's way** | There is no stock wheel. *−* and *+* stay; tapping the number types it. |
| GY-31 | Fix a set | both | [03.25](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1709-14337) | `Gym/Workout/WorkoutScreen.swift`, `Gym/Components/SetEditor.swift` | **Android's way** | A bottom sheet with the same fields as GY-26 and GY-30. *Clear note* is a button under the note. |
| GY-32 | The movement's menu: nothing logged, logged, past the plan | both | [03.26](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1712-14716), [03.27](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1712-14904), [03.28](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1712-15058) | `Gym/Workout/WorkoutScreen.swift` | **Android's way** | A stock drop-down menu. |
| GY-33 | Edit sets, and with signed loads | both | [03.29](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1711-14824), [03.30](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1711-14959) | `Gym/Workout/EditSets.swift` | **Android's way** | *Remove from workout* asks first, since nothing here takes it back. A set of the movement that is logged outside the app meanwhile is told at once, and what was changed stays. |
| GY-34 | Swap movement; Add movement; movement added | both | [03.31](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1713-14657), [03.16](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1365-9267), [03.17](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1365-9340) | `Gym/Routines/MovementPicker.swift`, `Gym/Workout/WorkoutScreen.swift` | **Same** |  |
| GY-35 | This workout: the whole list | both | [03.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1135-1875) | `Gym/Workout/WorkoutSheets.swift` | **Android's way** | A bottom sheet. |
| GY-36 | The workout's own menu, under its name: Hide, Discard | both | [W.11](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2392-17965), [open](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2382-17503), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2392-18111) | `Gym/Workout/WorkoutScreen.swift` | **Android's way** | A stock drop-down menu. Back hides the workout; it never ends one. |
| GY-37 | Discard this workout? | both | [03.19](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1370-38879) | `Gym/Workout/WorkoutScreen.swift` | **Same** |  |
| GY-38 | Coach over the workout | both | [W.12](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2369-17115), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2392-18177) | `Gym/Coach/CoachTab.swift` | **Same** | A full screen over the workout; Back returns to the rack. |
| GY-39 | The receipt | both | [W.13](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2369-17201), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2370-18231) | `Gym/Workout/WorkoutReceipt.swift` | **Same** | *Coach* saves the plan first where that was chosen, as *Done* does. Where a question of the person's own waits, *Check my last workout.* stands over it and nothing is sent. |
| GY-40 | The receipt: first workout, ended early, a record, the routine changed since | both | [03.15](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1283-39725), [03.8](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1182-4789) | `Gym/Workout/WorkoutReceipt.swift` | **Same** |  |
| GY-41 | Long names, eight sets, a small phone | both | [L.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2074-52826), [L.2](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2076-14256), [L.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2077-14286) | `Gym/Workout/WorkoutScreen.swift` | **Same** | Draw at 360 × 640 dp. |
| GY-42 | A machine's kilograms | both | [U.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1814-13082), [U.2](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1814-13244) | `Gym/Workout/WorkoutScreen.swift` | **Same** |  |
| GY-43 | A workout no longer open; the store could not write a set | both | none drawn | `Gym/Workout/WorkoutScreen.swift` | **Same** |  |
| GY-44 | The workout with the phone on its side | both | — | — | **Android only** | A phone may be turned, and Android does not let an app refuse it on a large screen. Draw the rack in two columns: the ledger, and the load with Log set. |

### 4 · The workout outside the app

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| GY-45 | The notification of a workout under way, folded and open | both | [04.7](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1723-15733), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1723-15759), [04.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=175-29) | `WorkoutActivityWidget/WorkoutActivityWidget.swift`, `Gym/Workout/WorkoutActivity.swift` | **Android's way** | An ongoing notification: the movement, the set and its target, the time since the last set, or since the start before there is one, *Log set* and *Open*. It makes no sound. Android draws it; we choose the words, the small icon and the actions. Swiped away, it is only turned off: the workout says *Notification off*, with *Show*. |
| GY-46 | The same on the lock screen and in the status bar | both | [04.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=171-29), [04.6](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1713-14930) | `WorkoutActivityWidget/WorkoutActivityWidget.swift` | **Android's way** | Android 16 and later may show it as a live update with a chip in the status bar; earlier ones, and a phone where the person switched live updates off, as an ordinary notification. Draw both, and the card of a phone set to hide sensitive content: the routine and the clock alone (android.md D-18). |
| GY-47 | The first Start asks to show it | both | — | — | **Android only** | Android asks before an app may notify. One line of ours on the workout, then the system's question. *No* loses nothing but the notification. |
| GY-48 | Log set from the notification: logged, and could not be logged | both | [04.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=175-29) | `WorkoutActivityShared/*` | **Android's way** | The set is written first, then the notification moves on to the next numbers, and to the next movement where this one's plan is done, as on the iPhone. What could not be logged is said in its title. |
| GY-49 | The Quick Settings tile | both | [04.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1138-2636), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1138-2724) | `WorkoutActivityWidget/WorkoutActivityWidget.swift` | **Android's way** | Stands where Control Center's control stands: *Log set*, *Open workout*, *Start workout*, which opens Routines and starts nothing ([consistency.md](../consistency.md) 12b). A page that holds words nobody has saved yet stays in front of Routines. On a locked phone that hides sensitive content it shows the routine alone and asks for unlocking before it logs (android.md D-18). Draw its icon in the three states. |

### 5 · The log

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| GY-50 | The log | both | [05.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1153-2765), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1153-2892) | `Gym/Log/LogTab.swift` | **Same** | *Weigh in* is the stock floating button. |
| GY-51 | The log: nothing yet; still syncing | both | none drawn | `Gym/Log/LogTab.swift` | **Same** | *Still syncing* is a line over the tabs that a person closes. |
| GY-52 | A row's swipe: discard a workout, delete a weigh-in | both | [05.2](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1185-4905) | `Gym/Log/LogTab.swift` | **Android's way** | As GY-11. |
| GY-53 | A workout | both | [05.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1185-4993), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1185-5065) | `Gym/Log/SessionDetailScreen.swift` | **Same** |  |
| GY-54 | Deleting a set; fixing one | both | [05.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1188-5811) | `Gym/Log/SessionDetailScreen.swift` | **Same** |  |
| GY-55 | A workout that is no longer here, or can't be read | both | none drawn | `Gym/Log/SessionDetailScreen.swift` | **Same** | The words are the iPhone's. What can't be read has *Try again*; what is gone has none, since asking again finds nothing. |
| GY-56 | Share this workout: get a link, live, copied, dead | in | [05.5](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1136-1904), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1136-2000), [live link](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1811-66013), [05.23](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1876-16484), [05.25](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1876-16638) | `Gym/Log/SessionShareSheet.swift` | **Same** |  |
| GY-57 | Share, the system's sheet | in | [05.24](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1876-16550) | system | **Android's way** | The system's share sheet. |
| GY-58 | Share, signed out; with no connection | both | none drawn | `Gym/Log/SessionShareSheet.swift` | **Same** |  |
| GY-59 | A movement's record; read by dragging; an earlier window | both | [R.11](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2368-17405), [05.7](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1185-5238), [05.8](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1185-5371) | `Gym/Log/MovementRecordScreen.swift`, `LogDatedChart.swift` | **Same** | The load and its reps never part at a line's end: no-break spaces join them, as Bengali at 360 dp shows. |
| GY-60 | A record with nothing yet, or still syncing | both | none drawn | `Gym/Log/MovementRecordScreen.swift` | **Same** |  |
| GY-61 | Edit movement | both | [05.9](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1153-2559), [05.10](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1153-2603) | `Gym/Components/RenameMovementSheet.swift` | **Same** |  |
| GY-62 | Bodyweight | both | [R.12](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2368-17492) | `Gym/Log/BodyweightScreen.swift` | **Same** |  |
| GY-63 | Weigh in; a weight that can't be; correct one | both | [W.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1806-11108), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1806-11273), [W.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1806-11855), [W.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1806-12159) | `Gym/Log/BodyweightScreen.swift` | **Same** |  |
| GY-64 | Choosing the day | both | [W.2](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1806-11423), [06.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1370-10395) | `Gym/Log/BodyweightScreen.swift` | **Android's way** | The stock date picker. |

### 6 · Workouts kept on this phone

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| GY-65 | On this phone: why each one waits, Retry | in | [07.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1138-2042) | `Gym/Recovery/OnThisPhoneSection.swift` | **Same** | One workout is its own row over the log. More of them are one row, which opens the list. The Log tab counts them. |
| GY-66 | Look at one; fix it | in | [07.2](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1138-2201), [07.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1138-2362) | `Gym/Recovery/WorkoutInspectScreen.swift`, `WorkoutFixSheet.swift` | **Android's way** | A page of its own, with the stock date and time pickers. *Started* moves the whole workout, *Finished* its end alone, and each set has its time in its editor. A set that lies outside of the workout says so. Where no words of ours say why, the account's own code stands beside the day. |
| GY-67 | Its menu; Discard this workout? | in | [07.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1283-38765), [07.5](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1283-38837) | `Gym/Recovery/OnThisPhoneSection.swift` | **Android's way** | A stock menu, then a stock dialog. Sets whose workout stays are asked about as sets: *Discard these sets?* |
| GY-68 | Sets that missed their workout | in | none drawn | `Gym/Recovery/OnThisPhoneSection.swift` | **Same** | Sets of a workout that was discarded elsewhere are here too, and *Retry* makes them a workout of their own. |

### 7 · Coach

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| GY-69 | Coach opened, a new chat | both | [T.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2351-22814), [08.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1170-2943) | `Gym/Coach/CoachTab.swift` | **Android's way** | Whoever comes back to the tab finds the chat that was in sight. Words that were not sent stay in the field and go along to *New chat*; the iPhone files them in *History* as a draft. |
| GY-70 | Working, half written, answered, a heading with a list and a table | both | [T.2](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2351-22905), [T.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2351-22994), [T.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2351-23098), [T.5](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2351-23205), [Daylight](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2352-23463) | `Coach/Transcript/*`, `Gym/Coach/GymCoachThread.swift` | **Same** |  |
| GY-71 | The keyboard up; Jump to latest | both | [T.7](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2351-23439), [T.8](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2351-23585) | `Gym/Coach/CoachTab.swift` | **Same** |  |
| GY-72 | A proposal's card: open, applied, rejected, out of date, long, two kinds | both | [T.6](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2351-23333), [08.2P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2016-19758), [08.12P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2017-19846), [08.13P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2017-19987), [08.14P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2017-20064), [08.27P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2019-20168), [08.56P](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=2018-20070) | `Gym/Coach/ProposalCard.swift` | **Same** |  |
| GY-73 | Every kind of change a card can hold | both | [08.15](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1215-7291), [08.16](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1215-7381), [08.17](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1215-7476), [08.18](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1215-7567), [08.19](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1216-7413), [08.20](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1216-7494), [08.21](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1216-7669), [08.22](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1216-7774), [08.23](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1216-7877), [08.24](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1216-7978), [08.26](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1216-8077) | `Gym/Components/ChangeBlock.swift` | **Same** | One board with them all is enough. |
| GY-74 | Two proposals, one decided; apply failed with no connection; applying again; a change to this workout out of date; a movement's load basis | both | [08.28](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1217-7959), [08.29](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1217-8077), [08.30](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1217-8190), [08.57](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1715-15322), [08.9](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1170-3192) | `Gym/Coach/ProposalCard.swift` | **Android's way** | *Apply* works without a connection. The card then says *On this phone, not yet on your account.*, until the account has answered. |
| GY-75 | Coach made a movement | both | [08.37](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1589-12859) | `Gym/Coach/GymCoachThread.swift` | **Same** |  |
| GY-76 | Refused before it answers, seven ways | both | [08.38](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-11903), [08.40](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-11985), [08.41](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12026), [08.42](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12075), [08.43](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12116), [08.44](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12157), [08.45](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12198) | `Gym/Coach/CoachWire.swift` | **Same** | One board with them all is enough. What the phone can know before anything is asked it says as the chat opens: no network, and what is left of the allowance. |
| GY-77 | An answer that ended early, and Resume | both | [08.46](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12239), [08.47](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12300), [08.48](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12361), [08.49](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12422), [08.50](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12489), [08.52](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12654) | `Gym/Coach/GymCoachThread.swift` | **Same** |  |
| GY-78 | The month's allowance; Coach not on this Windmill; the account is changing; answered on another device | both | [08.8](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1170-3105), [08.7](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1186-5489), [08.6](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1589-13033), [08.51](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1588-12556) | `Gym/Coach/CoachTab.swift` | **Same** |  |
| GY-79 | History; its local work; nothing yet; a conversation still running | both | [08.4](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1172-3561), [08.34](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1371-39539), [08.53](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1589-12977), [08.33](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1371-39474) | `Gym/Coach/CoachHistory.swift` | **Same** |  |
| GY-80 | What Coach read | both | [08.5](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1172-3621), [08.36](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1589-12790) | `Gym/Coach/CoachTab.swift` | **Android's way** | A bottom sheet. |
| GY-81 | Copying an answer | both | [08.32](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1283-42465) | `Coach/Transcript/*` | **Android's way** | A long press on the answer opens a stock menu: *Copy answer*, *Select text*, *Report answer* (GY-89). *Select text* turns on the system's own selection. The same menu in Roadmap (RM-114). |
| GY-82 | Links to answers | both | [08.66](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1875-16341), [08.67](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1875-16423) | not built | **Not at all** | *Copy link* is not in the iPhone app. A link in an answer can be tapped, as there (GY-70). |
| GY-83 | Notes; ten of ten; a note's editor, and past its limit | both | [09.1](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1186-5557), [09.2](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1186-5614) | `Gym/Coach/CoachScreens.swift` | **Android's way** | Notes are dragged by a handle, as in GY-15. |
| GY-84 | Connected log | in | [09.3](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1138-2522) | `Gym/Coach/ConnectedLogScreen.swift` | **Not at all** | Its place is Connected tools, SH-60. |

### 8 · Android's own

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| GY-85 | Wide windows: tabs at the side, one readable column | both | — | — | **Android only** | The navigation bar becomes a rail where the window is 600 dp wide and 480 dp high. A phone on its side is lower and keeps the bar, as Material has it. Lists and details side by side come later. |
| GY-86 | A widget on the home screen: start the last routine, weigh in | both | — | — | **Later** | The iPhone has none. |
| GY-87 | Health Connect: write workouts, write and read bodyweight | both | — | — | **Later** | The iPhone uses no health data in 1.0. It asks for its own Play declaration. |
| GY-88 | The sync dot in the bar; other proposals still open on the iPhone | both | [00.11](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1875-15844), [03.45](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1828-52930), [07.13](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1826-57243) | not built | **Not at all** | Not in the iPhone app. |
| GY-89 | Report this answer | both | — | — | **Android only** | The dialog of RM-114 over a Gym answer. |

## Journal

### 1 · The page

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| JO-01 | Tonight at rest | both | [J.1](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=471-10959) | `Journal/JournalScreen.swift`, `JournalEditor.swift` | **Same** | *Write* and *Talk* stand at the foot; *Talk* comes with its own step, and *Write* stands alone until then. |
| JO-02 | Tonight by day | both | [J.12](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=471-11028) | `Journal/JournalScreen.swift` | **Same** |  |
| JO-03 | First open | both | [J.7](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=473-776) | `Journal/InkNotes.swift` | **Same** | On a window too low for the note it is left out, and tonight stands where it always does. A page opened before the account is here gets the note once it is, unless the person has come to write by then. |
| JO-04 | Writing | both | [J.2](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=471-11168), [05.3P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=277-3619) | `Journal/JournalEditor.swift` | **Android's way** | No *Done* over the keyboard: its own arrow and Back lower it, and the page saves itself. On a phone on its side the keyboard leaves the page in view. The caret keeps the system's handles in our ink. |
| JO-05 | Where a tap writes | both | [J.11](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=483-1052) | `Journal/JournalEditor.swift` | **Same** |  |
| JO-06 | Reading back; an earlier page | both | [05.1A](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=277-3245), [05.2P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=277-3527) | `Journal/JournalScreen.swift`, `EarlierPage.swift` | **Same** | The bar leaves as one reads on and is back as soon as one turns round. |
| JO-07 | An earlier page's menu | both | [J.8](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=488-1407) | `Journal/JournalPageMenu.swift` | **Android's way** | A tap or a long press on the date line opens a stock drop-down menu; TalkBack has *Copy* and *Delete page* as the line's own actions. |
| JO-08 | Deleting a page asks once; couldn't delete | both | [J.9](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=472-968) | `Journal/JournalPageMenu.swift`, `JournalScreen.swift` | **Same** | A stock dialog. What could not be deleted is said over the foot until the cross or a swipe takes it away. |
| JO-09 | A page could not be saved | both | [01.5P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=246-563), [Day](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=246-647) | `Journal/JournalScreen.swift` | **Same** | *Try again* saves the same words; the next letter does too. A page that another device's words made too long says that it is full instead, and has no button, since only shortening it helps. A change that would make the page too long never gets this far: it is refused whole, and the page says so over the keyboard. Words that the account refused stay on their page, the next save carries them, and until then the iPhone's sentence says that they are on this phone alone. |
| JO-10 | The foot in its states; *Only on this phone* | both | [05.4P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=278-3733) | `Journal/JournalScreen.swift` | **Same** | *Keep it* stands beside *Only on this phone*, under the page and not in the foot: from the first page kept, while nobody is signed in and nothing is being written. Whoever closes its offer is not made it again. The gym says the same line under its first receipt. |
| JO-11 | The largest text | both | [05.5P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=278-3852) | `Journal/JournalScreen.swift` | **Same** | 200 %. |
| JO-12 | The room menu in the journal | both | [J.10](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=473-851) | `WindmillApp.swift` (`RoomMenu`) | **Android's way** | SH-27 on the journal's ground. |
| JO-13 | Search | both | [05.7P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=278-4015) | not built | **Later** | Still a proposal on the iPhone. |
| JO-14 | The first nights: 05 to 07d of the old first run | both | [Shell 05](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-1497) | replaced | **Not at all** | JO-03 stands in their place. |

### 2 · Echoes

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| JO-15 | Echoes in the page; the first ever | both | [J.5](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=472-782), [J.6](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=482-1018) | `Journal/Echoes/JournalEchoView.swift` | **Same** |  |
| JO-16 | The sheet of echoes, half and full | both | [02.3P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=249-716), [Day](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=249-799), [02.4P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=249-849), [Day](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=249-942) | `Journal/Echoes/JournalEchoView.swift` | **Android's way** | A bottom sheet with a handle; Back lowers a full sheet to half, then closes it. |
| JO-17 | An echo opened on its day, and back to tonight | both | [02.5P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=250-844), [Day](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=250-887) | `Journal/Echoes/JournalEchoView.swift` | **Same** | Back is *Back to tonight*. |
| JO-18 | Useful, Not useful | both | [02.4P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=249-849) | `Journal/Echoes/JournalEchoView.swift` | **Same** |  |
| JO-19 | The teaser for echoes | both | [04](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=266-2808) | not built | **Not at all** | Not in the iPhone app. |

### 3 · Talk

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| JO-20 | Talk at rest, on an account that has it | in | [03T.01](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-4652), [Day](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-4721) | `Journal/Talk/TalkViews.swift` | **Same** |  |
| JO-21 | Talk signed out: what it is part of | out | [03T.02](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-4783), [Day](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-4868), [03.12P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=337-3587) | `You/SignInSheet.swift` (`talk`) | **Same** | Opens SH-15, whose head has no symbol. After the sign-in the press goes on by itself. |
| JO-22 | Talk signed in, without Windmill One | in | none drawn | `Journal/Talk/TalkAccess.swift` | **Same** | A line at the foot says what Talk is part of. It opens SH-72 once Windmill One is sold. |
| JO-23 | The system asks for the microphone; refused | in | [03T.52](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-5127), [03.1Pb](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=338-4225), [03.2Pb](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=338-4285) | `Journal/Talk/TalkAccess.swift` | **Android's way** | The system's dialog, with its *Only this time*. After a second *no* the way leads to the app's page in Settings. |
| JO-24 | Press, connecting, listening, words landing, a short gap bridged | in | [03T.11](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-4952), [03T.53](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-5288), [03T.12](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-5432), [03T.13](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-5638), [03T.14](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-5842) | `Journal/Talk/TalkViews.swift`, `TalkDriver.swift` | **Same** |  |
| JO-25 | A take on the page; after Stop | in | [J.3](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=472-584), [J.4](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=472-710) | `Journal/Talk/TalkViews.swift` | **Same** |  |
| JO-26 | The last minute; ending | in | [03T.15](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-6050), [03T.16](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=417-6258) | `Journal/Talk/TalkViews.swift` | **Same** |  |
| JO-27 | Hold to talk: hold, slide, lock, locked, release | in | [03T.21](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-5827), [03T.22](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-6004), [03T.23](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-6244), [03T.24](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-6483), [03T.25](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-6719), [03T.26](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-6923) | `Journal/Talk/TalkPress.swift` | **Same** |  |
| JO-28 | A slow open: opening, holding, let go | in | [03T.51](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=432-8678), [03T.54](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=432-8840), [03T.55](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=432-9042), [03T.56](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-7223) | `Journal/Talk/TalkViews.swift` | **Same** |  |
| JO-29 | It ended by itself; it cannot start; refused after the microphone opened | in | [03T.31](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-7360), [03T.32](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-7492), [03T.33](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=432-8541) | `Journal/Talk/TalkViews.swift` | **Android's way** | The band is a stock snackbar at the foot, over the buttons, with a cross, and stays until it is read. A call or another app taking the microphone ends a take, as on the iPhone. |
| JO-30 | What stopped it: causes on the phone, causes from the service | in | [03.21P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=337-4349), [03.22P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=337-4441), [03.7Pb](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=338-4344) | `Journal/Talk/TalkViews.swift` | **Android's way** | As JO-29. One board each is enough. |
| JO-31 | The page is full, before a take and during one; who may talk; a press in the last seconds | in | [03.24P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=337-4287), [03.32P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=339-4268), [03.25P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=338-3986), [03.33P](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=339-4326) | `Journal/Talk/TalkViews.swift` | **Same** |  |
| JO-32 | Talk at the largest text; a small phone after a take | in | [03T.42](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-7833), [03T.43](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-7963), [03T.44](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-8253), [J.13](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=473-1056) | `Journal/Talk/TalkViews.swift` | **Same** | 200 %, 320 dp. The line stands over the buttons, and a press is a tap. |
| JO-33 | Talk with animations off | in | [03T.41](https://www.figma.com/design/pC6ciOUnfLmI42oMihd7l3?node-id=418-7629) | `Journal/Talk/TalkViews.swift` | **Same** | Follows Android's *Remove animations*. |
| JO-34 | The microphone's mark in the status bar | in | — | system | **Android's way** | The system shows it. Nothing to draw. |

### 4 · Android's own

| | Screen or state | Signed | iPhone board | iPhone source | On Android | How, where it differs |
|---|---|---|---|---|---|---|
| JO-35 | Wide windows: one page of readable width | both | — | — | **Android only** | The page never grows wider than its line of handwriting reads well. Draw at 840 dp. |
| JO-36 | A widget: tonight's page, one tap from writing | both | — | — | **Later** | The iPhone has none. |
| JO-37 | A keyboard on the desk: Tab, arrows, Escape as Back | both | — | — | **Android only** | Nothing to draw but the focus ring, once, in the Design System file. |
