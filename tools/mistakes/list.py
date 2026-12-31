from mistakes import Gradle, Mistake

COACH = Gradle(":gym:testDebugUnitTest", minutes=8)
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=4)
DESIGN = Gradle(":design:testDebugUnitTest", minutes=3)

HERE = "apps/android/"
FOOT = HERE + "coach/src/main/kotlin/works/windmill/coach/field/FootColumn.kt"
NOTICE = HERE + "coach/src/main/kotlin/works/windmill/coach/field/FieldNotice.kt"
FRAME = HERE + "design/src/main/kotlin/works/windmill/design/pages/PageFrame.kt"
COLUMN = HERE + "design/src/main/kotlin/works/windmill/design/pages/PageColumn.kt"
GYM = HERE + "gym/src/main/kotlin/works/windmill/gym/GymRoom.kt"

FIELD = COACH.only("CoachFieldTest")

MISTAKES = [
    Mistake("a foot stands over the bar", ((FRAME, "    Column(modifier) {\n", "    androidx.compose.foundation.layout.Box(modifier) {\n"),), DESIGN, (DESIGN, COACH)),
    Mistake("a page leaves what Android's bar takes twice", ((FRAME, "contentWindowInsets = ScaffoldDefaults.contentWindowInsets.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)", "contentWindowInsets = ScaffoldDefaults.contentWindowInsets"),), DESIGN, (DESIGN, COACH)),
    Mistake("a page runs under Android's keys", ((FRAME, "WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom", "WindowInsetsSides.Horizontal"),), DESIGN, (DESIGN, COACH)),
    Mistake("a room has no button", ((FRAME, "            floatingActionButton = button,\n", ""),), COACH, (COACH, ROADMAP)),
    Mistake("a room tells nothing", ((FRAME, "            snackbarHost = snackbar,\n", ""),), COACH, (COACH, ROADMAP)),
    Mistake("the notice takes its height before the field does", ((FOOT, "for (part in fields + notices)", "for (part in notices + fields)"),), FIELD, (COACH,)),
    Mistake("the notice stands under the field", ((FOOT, "            column.addFirst(placed)\n            room", "            column.addLast(placed)\n            room"),), FIELD, (COACH,)),
    Mistake("what is offered is squeezed into the height that is left", ((FOOT, "offer.measure(room.copy(maxHeight = Constraints.Infinity))", "offer.measure(room)"),), FIELD, (COACH,)),
    Mistake("what is offered stands there without room", ((FOOT, "if (placed.height <= room.maxHeight) column", "column"),), FIELD, (COACH,)),
    Mistake("what is offered is never there", ((FOOT, "if (placed.height <= room.maxHeight) column", "if (placed.height > room.maxHeight) column"),), FIELD, (COACH,)),
    Mistake("a long notice cannot be read to its end", ((NOTICE, "Modifier.verticalScroll(rememberScrollState()).padding(Space.side)", "Modifier.padding(Space.side)"),), FIELD, (COACH,)),
    Mistake("the keyboard lies over the foot of a page", ((COLUMN, ".widthIn(max = ColumnWidth).imePadding()", ".widthIn(max = ColumnWidth)"),), COACH, (COACH, ROADMAP)),
]
