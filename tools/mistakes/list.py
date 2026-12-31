from mistakes import Gradle, Mistake

GYM = Gradle(":gym:testDebugUnitTest", minutes=3)
COACH = Gradle(":coach:testDebugUnitTest")
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=3)

C = "apps/android/coach/src/main/kotlin/works/windmill/coach/"
G = "apps/android/gym/src/main/kotlin/works/windmill/gym/coach/"
R = "apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/"

FOOT, LIST, PAGE, PHOTO, FIELD = C + "CoachFoot.kt", C + "TranscriptList.kt", C + "TalkPage.kt", C + "PhotoPage.kt", C + "field/CoachField.kt"
ROOM, REVIEW = G + "CoachRoom.kt", G + "proposal/ProposalPage.kt"

OPENS = GYM.only("CoachTest.an old conversation opens where Coach's last answer begins, and a new one with the keyboard, which a drag lowers")
ENLARGED = GYM.only("CoachTest.a photo fills the screen where this phone has it, and says so where it has not")
SELECTED = GYM.only("CoachTest.what is selected in an answer stays so while one reads further")
GREETED = GYM.only("CoachFieldTest.Coach says who it is only while nothing was asked, which nobody knows until every conversation is here")
TYPED = GYM.only("CoachFieldTest.while an answer is written here Stop stands where the arrow was, and the next question is typed and waits")
UNSENT = GYM.only("CoachFieldTest.a photo that is not sent yet opens large, and Back leads to what is typed beside it")
NEXT = GYM.only("ProposalTest.a card tells the first changes and offers no way to apply them unseen", "ProposalTest.a card tells a rest in its shorter words and sets that differ one by one, and during a workout that it is for the next")
BEGINS = COACH.only("TranscriptTest.a conversation is read from its newest answer on, and from its end while that is awaited, written or without words")
FINGERS = COACH.only("NearnessTest.what lies under the fingers stays under them, and a photo comes no nearer than four times its size")
EDGES = COACH.only("NearnessTest.one looks around as far as the photo goes, and not at all where there is no more of it")
TURNED = COACH.only("NearnessTest.a window that turns keeps the photo at its edges")
BROUGHT = COACH.only("BroughtWordsTest.words that are brought are sent once into an empty field, and stand above what a person has typed there")
CHATS = ROADMAP.only("ChatPagesTest")

MISTAKES = [
    Mistake("the field closes while an answer comes", ((FIELD, "    val isOpen = question.stands == TypedQuestion.Stands.Here\n", "    val isOpen = question.stands == TypedQuestion.Stands.Here && !acts.isAnsweringHere\n"),), TYPED, (GYM,)),
    Mistake("a new chat has no keyboard", ((C + "OpenTalk.kt", "if (conversation == null) Purpose.Write else Purpose.Read", "Purpose.Read"),), OPENS, (GYM, ROADMAP)),
    Mistake("an old conversation opens at its end", ((PAGE, "items.readFrom(newest) else null", "items.lastIndex else null"),), OPENS, (GYM,)),
    Mistake("an old conversation opens at its end the second time", ((LIST, "        isFollowing = beginsAt == items.lastIndex\n        if (!isFollowing)", "        if (beginsAt != items.lastIndex)"),), OPENS, (GYM,)),
    Mistake("the question shows over the answer", ((LIST, "scroll.requestScrollToItem(beginsAt, with(density) { Space.close.roundToPx() })", "scroll.requestScrollToItem(beginsAt)"),), OPENS, (GYM,)),
    Mistake("an answer that is still written is read from its beginning", ((C + "Transcript.kt", " && !it.answer.standing.isUnderWay }", " }"),), BEGINS, (COACH, GYM)),
    Mistake("a drag leaves the keyboard", ((LIST, "if (it is DragInteraction.Start) focus.clearFocus()", ""),), OPENS, (GYM,)),
    Mistake("a drag takes what is selected", ((LIST, "        if (selecting != null) return@LaunchedEffect\n\n", ""),), SELECTED, (GYM,)),
    Mistake("words that are brought and not sent have no keyboard", ((FOOT, "purpose = Purpose.Write.takeUnless { isAsked }", "purpose = null"),), BROUGHT, (COACH, GYM)),
    Mistake("Coach greets whoever has asked before", ((ROOM, "asked?.isWhole == true && asked.count == 0", "asked?.isWhole == true"),), GREETED, (GYM,)),
    Mistake("Coach greets before every conversation is here", ((ROOM, "asked?.isWhole == true && asked.count == 0", "asked?.count == 0"),), GREETED, (GYM,)),
    Mistake("a review does not say next time", ((REVIEW, "if (standing == ProposalStanding.Waiting) begins(isWorkoutOpen) else null", "null"),), NEXT, (GYM,)),
    Mistake("a double tap does nothing", ((PHOTO, "if (near.zoom > 1f) 1f else TWICE", "1f"),), ENLARGED, (GYM,)),
    Mistake("a second double tap goes no way back", ((PHOTO, "if (near.zoom > 1f) 1f else TWICE", "TWICE"),), ENLARGED, (GYM,)),
    Mistake("the photo slides from under the fingers", ((PHOTO, "from - (from - shift) * (nearness / zoom) + way", "shift * (nearness / zoom) + way"),), FINGERS, (COACH, GYM)),
    Mistake("a photo is pushed out of the window", ((PHOTO, "Offset(moved.x.coerceIn(-across, across), moved.y.coerceIn(-down, down))", "moved"),), EDGES, (COACH, GYM)),
    Mistake("a window that turns leaves the photo where it was", ((PHOTO, "        move(window.center, zoom)\n", ""),), TURNED, (COACH, GYM)),
    Mistake("an unsent photo does not open", ((FOOT, "onEnlarge = { photo -> place.pages.turn { copy(photo = photo) } }", "onEnlarge = {}"),), UNSENT, (GYM,)),
    Mistake("an older chat of a roadmap opens with the keyboard", ((R + "RoadmapPages.kt", "OpenTalk(conversation, purpose = Purpose.Read)", "OpenTalk(conversation, purpose = Purpose.Write)"),), CHATS, (ROADMAP,)),
]
