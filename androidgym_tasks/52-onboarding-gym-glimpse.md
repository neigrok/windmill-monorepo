# The onboarding's gym glimpse draws today's rack

**Status:** Superseded by the round stained-glass pictures. The introduction draws one picture per page (`ui/onboarding/OnboardingPager.kt`, Shell · Android A-R1…A-R4), so the gym glimpse this task redraws is gone.

**Approved flow:** [Workout rack](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1252-28036) — human-approved 2026-10-25. The Shell frames below carry this approved headerless rack in the unchanged onboarding composition.

**Figma:**
- Shell · Android A4 Gym: [Dark](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-10131) / [Daylight](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=2-10203)
- The rack it copies: [Gym · Android 03.13 Barbell](https://www.figma.com/design/vdmdiKWrmZoS1FtcvJRf6O?node-id=1252-28829), under the approved current Workout flow above.

**Change**
- Draw 09’s approved rack inside the existing glimpse: *Squat*, up to three compact headerless rows with set number, inline *kg total* and × reps, ✓ for logged rows and an accent current row; the load *100*, *kg total*, *5 reps* and **Log set**. Preserve the target/clock context shown by the current rack. There is no *Set / kg / Reps* header, text movement counter, previous/next arrows, duplicate sets/kg summary or standalone Add button. Use the current visual position marker only when the example contains several movements; no marker for a single-movement example.
- Remove *set 3 of 5*, the *Last time* line and the *Set 3 logged* line. The animation (press, the ✓ landing on set 3) stays.
- Colours stay on the gym skin (the pager already paints verdigris by day).

**Out of scope:** the other three pages (A1–A3 ship as drawn); the iOS glimpse (ledger 9f).

**Done when**
- Screenshots of A4 retain the Shell composition while their rack content matches the approved current 09 layout in Dark and Daylight (fresh install → page 4; rig 01 adds `A4-onboarding-gym-dark/light`). Check no obsolete header/counter/arrows/Add or ghost spacer remains, including the reduced-motion end state. Any change beyond substituting the approved rack requires its own designer follow-up; do not invent a new onboarding layout.
- `onboarding_page_viewed` still fires for page 4; reduced motion still draws the end state.
- `ui/onboarding/OnboardingGlimpseTests.kt` and `app/…/OnboardingFlowTests.kt` pass with the new strings.

**Depends on:** 09 (the rack it copies).

**Ledger:** 9f; dogfood `android-gym-target-page`.
