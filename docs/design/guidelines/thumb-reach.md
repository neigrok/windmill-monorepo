# Reach — where a phone screen puts its controls

**Controls go to the bottom, guidance goes to the middle, identity goes to the top.** Anything
the user must *touch* belongs in the band their thumb already covers; anything they must *read*
belongs where their eyes already are.

This applies to every phone surface in every product, and to any narrow web surface that will
be used on a phone.

## 1. The three bands

Use logical units (CSS px, iOS pt, Android dp), actual safe insets and the smallest supported frame:

| Band | Where | Holds | Never holds |
|---|---|---|---|
| **Top** — identity | safe top → safe top + 60 | the room menu, the screen title, one context/meta line, a back affordance | a primary button, a destructive button, a required input |
| **Middle** — the reading band | between identity and reach bands | the content, and any explanatory copy, **vertically centred when the content is short** | the primary action, if the body does not fill it |
| **Bottom** — the reach band | 230 units above the bottom safe inset; controls clear the tab rail | primary action, secondary action, the input being filled, keypads, steppers, ladders | long explanatory prose |

A thumb line sits at **46% of frame height**: everything a user has to hit while standing,
tired, one-handed, sits below it.

## 2. What this forbids

- **A short screen that hugs the top.** If the content does not fill the middle band, the copy
  centres itself in that band and the buttons drop to the bottom. A screen is never a
  top-anchored stack with dead space beneath it.
- **A primary button inside a card in the middle of a scroll.** A card may hold the *content*
  of a decision; the buttons that commit it live in the bottom band, pinned, so they do not
  move when the body scrolls.
- **A mid-task action in a top corner.** With a phone in one hand there is no top-right while a
  set is being logged, a value typed or a step taken. A **destination** is not an action: the room menu,
  which on iOS also holds You, and Android's account button live there. So does a **form's commit**: on iOS a routine, a movement, a
  weigh-in or a settings screen is filled sitting down and commits through the toolbar's Cancel and
  Save, the system's own shape (`ios/ios-redesign.md` §1.6), with no full-width button beneath.
- **A destructive action above the reach band** — it belongs at the bottom too, but as the
  *secondary* slot, never as the widest target.

## 3. What it prescribes

1. **One primary action per screen**, full width, 54–58px tall, 14–16px from each edge,
   directly above the tab rail (or above the safe-bottom inset where there is no rail) — for a
   screen used mid-task. A form commits through the platform's toolbar instead (§2).
2. **The secondary action sits under or beside it**, visibly lighter: an outline at 48–50px, or
   a plain text row. Two full-strength buttons of the same weight is a failure to decide.
3. **Explanatory copy is centred** in the middle band when the screen is short, left-aligned
   when the body is a list or a document. Centre the *block*, not every line of a paragraph.
4. **Inputs travel with the keyboard**: a field the user is filling belongs in the reach band,
   so the keyboard does not cover the thing it is typing into.
5. **The value being set and the controls that set it share the reach band.** The gym rack is the
   canonical case: the load numeral is the text field, with the ladder, the reps stepper and Log set
   beneath it in one block that rides the keyboard; the ledger reads above it.
6. **Scroll bodies keep their bottom band pinned** (`flex: none` after a `flex: 1; overflow:
   auto` body), so the action is reachable at every scroll position — including the top.

## 4. Checking a screen

- Cover the top 54% of the frame with your hand. Can you still finish the task?
- Is there empty space below the last button? If yes, the button is in the wrong band.
- Does the primary action move when you scroll? If yes, it is not pinned.
- Is any paragraph longer than two lines inside the reach band? Move it up.
