from mistakes import Cargo, Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=6)
COACH = Gradle(":coach:testDebugUnitTest", minutes=3)
GYM = Gradle(":gym:testDebugUnitTest", minutes=6)
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=3)
AI = Cargo("-p device_ai --lib", "packages/device")
TURNS = Cargo("-p device_coach", "packages/device")
DEVICE_ROADMAP = Cargo("-p device_roadmap", "packages/device", minutes=4)
BINDING = Cargo("-p device_android --lib", "packages/device")
SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=4)

HERE = "apps/android/"
SHELL = HERE + "app/src/main/kotlin/works/windmill/app/"
C = HERE + "coach/src/main/kotlin/works/windmill/coach/"
G = HERE + "gym/src/main/kotlin/works/windmill/gym/coach/"
CRATES = "packages/device/crates/"

KEEPER = APP.only("CoachTurnsTest")
TYPED = COACH.only("TypedQuestionTest")
FIELD = GYM.only("CoachFieldTest")
CARD = GYM.only("ProposalTest")

MISTAKES = [
    Mistake("an allowance that earlier questions hold counts as spent", ((CRATES + "ai/src/wire/allowance.rs", "(true, false) => Shortfall::Held", "(true, false) => Shortfall::Spent"),), AI, (TURNS, BINDING)),
    Mistake("a refusal that is waited out counts as a lost answer", ((CRATES + "ai/src/asking.rs", "self.is_asking_again && self.waited.is_none()", "self.is_asking_again"),), AI, (TURNS,)),
    Mistake("a used-up month is said to be a day", ((CRATES + "coach/src/end.rs", "CallRefusal::FreeMonthExhausted => Access::MonthUsed", "CallRefusal::FreeMonthExhausted => Access::DayUsed"),), TURNS, (BINDING,)),
    Mistake("the words about a deleted step go with it", ((CRATES + "roadmap/src/coach/records/bring_forward.rs", "drafts.handed_on(&left).brought_forward", "drafts.brought_forward"),), DEVICE_ROADMAP, (SYNCING,)),
    Mistake("a field that is not empty takes no words over", ((CRATES + "roadmap/src/coach/room/typed.rs", "let is_due = !left.is_empty() || kept.is_due();", "let is_due = kept.is_due();"),), SYNCING, (DEVICE_ROADMAP,)),
    Mistake("the words about a step that stands are taken over too", ((CRATES + "roadmap/src/coach/records/coach_reading.rs", "if self.reading.step(tree, &step)?.is_deleted() {", "if self.reading.step(tree, &step).is_ok() {"),), SYNCING, (DEVICE_ROADMAP,)),
    Mistake("of two photos the second is lost", ((CRATES + "coach/src/asked.rs", ".chain(held_back)", ""),), TURNS, (DEVICE_ROADMAP,)),
    Mistake("what comes to a field goes over letters of now", ((C + "field/TypedQuestion.kt", "if (words.text.contentEquals(before)) return@withLock show(opened)", "return@withLock show(opened)"),), TYPED, (COACH,)),
    Mistake("a field reads over words that are not kept yet", ((C + "field/TypedQuestion.kt", "if (stands != Stands.Here || !isKept || photo is TypedPhoto.Preparing)", "if (stands != Stands.Here || photo is TypedPhoto.Preparing)"),), TYPED, (COACH,)),
    Mistake("a phone without a network says nothing before a question", ((C + "field/FieldNotice.kt", "if (calls.isOffline && calls.awaited == null)", "if (false)"),), FIELD, (ROADMAP,)),
    Mistake("no network is said over an answer that is coming", ((C + "field/FieldNotice.kt", "if (calls.isOffline && calls.awaited == null)", "if (calls.isOffline)"),), FIELD, (GYM,)),
    Mistake("nobody hears that an answer is fetched again", ((C + "field/FieldNotice.kt", "if (calls.awaited?.isReconnecting == true)", "if (false)"),), FIELD, (GYM,)),
    Mistake("the AI service is asked before Coach is turned on", ((SHELL + "CoachCallsKeeper.kt", " || aiAnswers.ask(AiUse.SEND_TO_COACH) != null) return", ") return"),), KEEPER, (APP,)),
    Mistake("what is left takes back that a sign-in is needed", ((SHELL + "CoachCallsKeeper.kt", "if (stands?.mayBeOver == false || turns.running", "if (turns.running"),), KEEPER, (APP,)),
    Mistake("a service that says nothing takes the refusal back", ((SHELL + "CoachCallsKeeper.kt", "val left = allowances.read(account) ?: return\n        if (refused !== before || turns.running != null) return\n\n        refused = left.refusal?.let", "val left = allowances.read(account)\n        if (refused !== before || turns.running != null) return\n\n        refused = left?.refusal?.let"),), KEEPER, (APP,)),
    Mistake("a phone without a network asks what is left", ((SHELL + "CoachCallsKeeper.kt", "if (!isPaused && !seat.isOffline) lookAhead", "if (!isPaused) lookAhead"),), KEEPER, (APP,)),
    Mistake("a turn that broke off is not known in the app", ((SHELL + "ai/CoachTurns.kt", "            shown.isReconnecting = done.isReconnecting\n", ""),), KEEPER, (APP,)),
    Mistake("a card says nothing of an account that has yet to answer", ((G + "proposal/ProposalCard.kt", "notOnAccountYet.takeIf { proposal.isUnanswered }", "null"),), CARD, (GYM,)),
]
