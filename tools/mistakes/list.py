# What waited in the line of trials as thirteen lists, each mistake behind the name of its list.
from mistakes import Cargo, Gradle, Mistake

ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=1.5)
GYM = Gradle(":gym:testDebugUnitTest", minutes=1.5)
JOURNAL = Gradle(":journal:testDebugUnitTest", minutes=1)
COACH = Gradle(":coach:testDebugUnitTest", minutes=0.5)
CORE = Gradle(":core:testProbeUnitTest", minutes=0.5)

# All that the check of a pull request runs of it.
DEVICE = Cargo("--workspace --all-features", "packages/device", minutes=7)


def crate(name: str) -> Cargo:
    return Cargo(f"-p device_{name}", "packages/device")


MISTAKES = []

MISTAKES += [
    Mistake(f"leftover: {name}", changes, ROADMAP.only("MoveSheetTest", "RoadmapWorkTest", "RoadmapDetailsTest", "RoadmapRoomTest"), (ROADMAP,))
    for name, changes in [
        ('the sheet comes back with a roadmap that was gone', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapPages.kt', 'moving?.takeIf { roadmaps.listing(it) != null }', 'moving'),)),
        ('the words of steps in it are held on to', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/kept/RoadmapStore.kt', 'override fun touches(roadmap: String) = roadmap in roadmaps', 'override fun touches(roadmap: String) = false'),)),
        ('a roadmap’s guide says that of a folder', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/guides/ShownGuide.kt', '    override val above get() = about.above\n    override val readers get() = null', '    override val above get() = about.above\n    override val readers get() = R.string.folder_guide_readers'),)),
        ('one beneath that is gone is still gone back to', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapPages.kt', 'if (under.shown == roadmap) under.beneath else under.without(roadmap)', 'under.without(roadmap)'),)),
        ('the one beneath goes with the roadmap that is seen', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapPages.kt', 'return left().copy(list = list', 'return visiting(null, null).copy(list = list'),)),
    ]
]

MISTAKES += [
    Mistake(f"follow: {name}", changes, CORE.only("DeviceTest"), (CORE, crate("kit"),))
    for name, changes in [
        ('a phone over new stores asks for one more turn', (('packages/device/crates/kit/src/syncing/store_sync.rs', '        Ok(has_dropped)\n', '        Ok(true)\n'),)),
    ]
]

MISTAKES += [
    Mistake(f"follow: {name}", changes, ROADMAP.only("PastedLinkTest", "LinkedRoadmapTest", "LargestTextTest"), (ROADMAP,))
    for name, changes in [
        ('after a refusal the same name is asked for again', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/sharing/Forking.kt', 'copyId.takeUnless { fork?.end == ForkEnd.Refused }', 'copyId'),)),
        ('after no answer a new name is asked for', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/sharing/Forking.kt', 'copyId.takeUnless { fork?.end == ForkEnd.Refused }', 'copyId.takeIf { fork?.end == ForkEnd.Refused }'),)),
        ('without the network it is asked for all the same', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/sharing/Forking.kt', '        if (seat.isOffline) {\n            asksOffline++\n            return\n        }\n', '        if (seat.isOffline) asksOffline++\n'),)),
        ('a session that has ended says nothing', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/sharing/Forking.kt', '                work.leaveFork()\n                seat.onSignIn(SharingWish.Fork)\n', '                work.leaveFork()\n'),)),
    ]
]

MISTAKES += [
    Mistake(f"follow: {name}", changes, ROADMAP.only("PastedLinkTest", "LargestTextTest"), (ROADMAP,))
    for name, changes in [
        ('what is said of a link stays out of sight', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/sharing/PastedLink.kt', 'if (trouble != null || isSyncing) place.bringIntoView()', 'if (trouble != null && isSyncing) place.bringIntoView()'),)),
        ('a private roadmap is said to need a connection', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/sharing/PastedLink.kt', 'Opening.Gone -> stringResource(R.string.no_roadmap_at_address)', 'Opening.Gone -> stringResource(R.string.needs_a_connection)'),)),
        ('a copy that does not come is waited for without end', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/steps/AttachRoadmap.kt', '            delay(LONGEST_ARRIVAL)\n            link = null\n', '            delay(LONGEST_ARRIVAL)\n'),)),
        ('the row stays once the copy is here', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/steps/AttachRoadmap.kt', 'if (coming != null && offered?.roadmaps?.row(coming) != null) link = null', 'if (coming != null && offered?.roadmaps?.row(coming) != null) link = link'),)),
        ('a link that leads back is chosen', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/steps/AttachRoadmap.kt', 'if (pasted.leadsBack == null) return@launch choose(pasted.roadmap)', 'return@launch choose(pasted.roadmap)'),)),
        ('a link is lost with the process', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/steps/AttachRoadmap.kt', 'rememberSaveable(stateSaver = PastedLink.Saver) { mutableStateOf(null) }', 'androidx.compose.runtime.remember { mutableStateOf<PastedLink?>(null) }'),)),
        ('an end that comes late counts for the next copy', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/kept/RoadmapWork.kt', 'if (fork == asked) fork = asked.copy(end = end)', 'fork = asked.copy(end = end)'),)),
    ]
]

MISTAKES += [
    Mistake(f"cover: {name}", changes, ROADMAP.only("LinkedRoadmapTest", "PastedLinkTest", "LargestTextTest"), (ROADMAP,))
    for name, changes in [
        ("the own one is taken for somebody else's", (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', 'val own = kept ?: room.roadmaps.root(link.roadmap)', 'val own = kept'),)),
        ("the own one is somebody else's for a moment", (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', '    val own = kept ?: room.roadmaps.root(link.roadmap)\n    LaunchedEffect(own) { kept = own }\n', '    val own = kept\n    LaunchedEffect(room.roadmaps) { if (kept == null) kept = room.roadmaps.root(link.roadmap) }\n'),)),
        ("the own one is somebody else's once it is deleted", (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', '    LaunchedEffect(own) { kept = own }\n', ''),)),
        ('an app that is too old is told that it may be private', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', 'CannotOpen(onSignIn = null, words = R.string.update_to_continue)', 'CannotOpen(signIn)'),)),
        ('nobody waits for the own ones', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', 'if (waits && room.roadmaps.awaits == Awaits.Answers) {', 'if (!waits && room.roadmaps.awaits == Awaits.Answers) {'),)),
        ('they are waited for without end', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', '            waits = false\n', ''),)),
        ('a link to a step opens on it again and again', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', '        isStepFollowed = true\n', ''),)),
        ('a link to a step opens the roadmap alone', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', 'if (roadmap.page(step) != null) pages.visit(step)', 'if (roadmap.page(step) == null) pages.visit(step)'),)),
        ('one inside another is offered to copy', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', 'ReadersStepActs(door.takeUnless { roadmap.isSubtree }, pages)', 'ReadersStepActs(door, pages)'),)),
        ('a copy that has come is not opened', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', '            arrived?.let(onOwn)\n', ''),)),
        ('what stood against a copy is not said', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', '        LaunchedEffect(trouble) { tell(words) }\n', ''),)),
        ('whoever is signed in is asked to sign in', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', '.takeIf { !seat.isSignedIn }', '.takeIf { seat.isSignedIn }'),)),
        ('without the network a roadmap is said to be closed', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', 'Awaits.Answers, Awaits.Network -> OnItsWay(opening.awaits, isOneRoadmap = true)\n            Awaits.SignIn -> CannotOpen(signIn)', 'Awaits.Answers -> OnItsWay(opening.awaits, isOneRoadmap = true)\n            Awaits.Network, Awaits.SignIn -> CannotOpen(signIn)'),)),
    ]
]

MISTAKES += [
    Mistake(f"link: {name}", changes, GYM.only("WorkoutLinkSheetTest"), (GYM,))
    for name, changes in [
        ('what is copied is not said', (('apps/android/gym/src/main/kotlin/works/windmill/gym/sharing/WorkoutLinks.kt', 'shared = shared?.copy(link = live.copy(isCopied = true))', 'shared = shared?.copy(link = live)'),)),
        ('an answer finds whichever sheet is open', (('apps/android/gym/src/main/kotlin/works/windmill/gym/sharing/WorkoutLinks.kt', '            if (shared !== asked) return@launch\n', ''),)),
        ('one account sees what another was told', (('apps/android/gym/src/main/kotlin/works/windmill/gym/sharing/WorkoutLinks.kt', 'if (this.account == account) this else SharedWorkout(id, account)', 'copy(account = account)'),)),
        ('a trouble stays after it is over', (('apps/android/gym/src/main/kotlin/works/windmill/gym/sharing/WorkoutLinks.kt', 'copy(isUnderWay = true, trouble = null)', 'copy(isUnderWay = true)'),)),
        ('a link that was ended is live still', (('apps/android/gym/src/main/kotlin/works/windmill/gym/sharing/WorkoutLinks.kt', 'LinkEnd.Revoked -> told.copy(link = LinkStands.Revoked)', 'LinkEnd.Revoked -> told'),)),
        ('a session that ended leads nowhere', (('apps/android/gym/src/main/kotlin/works/windmill/gym/sharing/WorkoutLinkSheet.kt', '        work.forgetTrouble()\n        seat.onSignIn()\n', '        work.forgetTrouble()\n'),)),
        ('the sheet lies over the sign-in', (('apps/android/gym/src/main/kotlin/works/windmill/gym/sharing/WorkoutLinkSheet.kt', 'isOpen = open != null && !seat.isCovered', 'isOpen = open != null'),)),
        ('another app is told more than the link', (('apps/android/gym/src/main/kotlin/works/windmill/gym/sharing/WorkoutLinkSheet.kt', 'context.handOn(address)', 'context.handOn(address, copied)'),)),
        ('a live link that could not be ended is said not to be made', (('apps/android/gym/src/main/kotlin/works/windmill/gym/sharing/WorkoutLinkSheet.kt', 'if (isLive) R.string.link_live_offline else', 'if (!isLive) R.string.link_live_offline else'),)),
        ('a row shares the newest workout', (('apps/android/gym/src/main/kotlin/works/windmill/gym/log/LogRoom.kt', 'place.sharing.work.share(it.id)', 'place.sharing.work.share("legs")'),)),
        ('a clipboard that holds the link is told nothing of', (('apps/android/design/src/main/kotlin/works/windmill/design/over/WaysOut.kt', '                done()\n', ''),)),
    ]
]

MISTAKES += [
    Mistake(f"block: {name}", changes, ROADMAP.only("LinkedRoadmapTest", "ObjectionsTest"), (ROADMAP,))
    for name, changes in [
        ('somebody is blocked without a question', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/Objections.kt', 'seat.isSignedIn -> isAsked = true', 'seat.isSignedIn -> room.work.block(Block(roadmap, isBlocked = true))'),)),
        ('the page stays after a block', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/Objections.kt', '                    onLeave()\n', ''),)),
        ('nobody is told that somebody is blocked', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/Objections.kt', '                    Toast.makeText(context, isBlocked, Toast.LENGTH_LONG).show()\n', ''),)),
        ('an unblocking leaves the page too', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/Objections.kt', 'stands = asked.isBlocked\n                if (asked.isBlocked) {', 'stands = asked.isBlocked\n                if (true) {'),)),
        ('the question is closed before the service has answered', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/Objections.kt', 'onNo = { if (!blocking.isUnderWay) blocking.onNo() }', 'onNo = blocking.onNo'),)),
        ('whoever is signed out is told that they blocked somebody', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', 'Opening.Gone -> if (seat.isSignedIn) Closed(roadmap, room, onBlocked) else CannotOpen(signIn)', 'Opening.Gone -> Closed(roadmap, room, onBlocked)'), ('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/Objections.kt', 'stands = stands && seat.isSignedIn,', 'stands = stands,'),)),
        ('one that may be their own can be reported', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/LinkedRoadmap.kt', '.takeIf { room.roadmaps.awaits == null }', ''),)),
        ('an unblocking that failed is told of as a block', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/Objections.kt', 'tell(if (asked.isBlocked) notBlocked else notUnblocked)', 'tell(notBlocked)'),)),
        ('a report that did not come through closes its question', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/cover/Objections.kt', 'if (outcome.trouble == null) onClose()', 'onClose()'),)),
    ]
]

MISTAKES += [
    Mistake(f"coach-share: {name}", changes, GYM.only("CoachTest"), (GYM,))
    for name, changes in [
        ('its two steps have one name', (('apps/android/gym/src/main/kotlin/works/windmill/gym/coach/GymTalk.kt', 'EndWorkoutLink -> R.string.ended_a_workout_link', 'EndWorkoutLink -> R.string.shared_a_workout'),)),
    ]
]

MISTAKES += [
    Mistake(f"coach-share: {name}", changes, COACH.only("GrowingAnswerTest"), (COACH,))
    for name, changes in [
        ('the end of the sentence belongs to the address', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerText.kt', 'address.last() in ".,!?:*_~\'\\""', 'address.last() in "*_~"'),)),
        ('a bracket around the address belongs to it', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerText.kt', " || address.last() == ')' && address.count { it == ')' } > address.count { it == '(' }", ''),)),
        ('an address begins within a word', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerText.kt', '    if (getOrNull(at - 1)?.isLetterOrDigit() == true) return null\n', ''),)),
        ('an address leads somewhere before it has come', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerText.kt', 'if (mayGrow) {', 'if (false) {'),)),
        ('the words of a link hold another', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerText.kt', 'val address = if (isOfLink) null else line.bareAddress(at)', 'val address = line.bareAddress(at)'),)),
        ('an address of nothing is one', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerText.kt', 'address.takeIf(BareAddress::matches)', 'address'),)),
    ]
]

MISTAKES += [
    Mistake(f"sharing: {name}", changes, ROADMAP.only("RoadmapDetailsTest", "StepScreenTest", "ShareSheetTest", "LargestTextTest"), (ROADMAP,))
    for name, changes in [
        ('the finished Board offers it for one that a step owns', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/board/BoardPage.kt', '{ room.work.beginSharing(id) }.takeIf { opened.sharing != null }', '{ room.work.beginSharing(id) }'),)),
    ]
]

MISTAKES += [
    Mistake(f"proposals-first: {name}", changes, GYM.only("CoachTest"), (GYM,))
    for name, changes in [
        ('the proposals do not come first', (('apps/android/gym/src/main/kotlin/works/windmill/gym/coach/GymPart.kt', 'return proposals +\n                listOfNotNull(GoneProposals(gone).takeIf { gone > 0 }, Routines(routines).takeIf { routines.isNotEmpty() }) +\n                others', 'return others +\n                proposals +\n                listOfNotNull(GoneProposals(gone).takeIf { gone > 0 }, Routines(routines).takeIf { routines.isNotEmpty() })'),)),
    ]
]

MISTAKES += [
    Mistake(f"roadmap-coach: {name}", changes, COACH, (COACH, GYM.only("CoachTest", "CoachPicturesTest", "GymRoomTest"), ROADMAP.only("ChatPagesTest", "CoachTest", "CoachPicturesTest", "ReceiptTest", "ReviewTest", "ProposalWordsTest")))
    for name, changes in [
        ('a name inside another word is linked', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerLinks.kt', '                    text.words.isWholeBetween(at, end) &&\n', ''),)),
        ('a name inside a link leads elsewhere', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerLinks.kt', 'taken.none { it.start < end && at < it.end }', 'taken.none { it.start < end && it.end < 0 }'),)),
        ('the shorter of two names is linked', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerLinks.kt', '.sortedByDescending { it.name.length }', '.sortedBy { it.name.length }'),)),
        ('a vowel of Bengali ends a word', (('apps/android/coach/src/main/kotlin/works/windmill/coach/answer/AnswerLinks.kt', 'return isMark || Character.isLetterOrDigit(sign)', 'return !isMark && Character.isLetterOrDigit(sign)'),)),
        ('a suggestion stands over what is typed', (('apps/android/coach/src/main/kotlin/works/windmill/coach/CoachFoot.kt', 'calls.stands == CoachStands.Open && question.isEmpty) over', 'calls.stands == CoachStands.Open) over'),)),
        ('a suggestion is typed and not asked', (('apps/android/coach/src/main/kotlin/works/windmill/coach/CoachFoot.kt', '        if (isFree) send?.invoke()\n', ''),)),
        ('the keyboard opens again and again', (('apps/android/coach/src/main/kotlin/works/windmill/coach/CoachFoot.kt', '        place.pages.turn { copy(wantsKeyboard = false) }\n        focus', '        focus'),)),
        ('the other conversations have no head', (('apps/android/coach/src/main/kotlin/works/windmill/coach/HistoryPage.kt', 'if (conversations.current < conversations.count) {\n            item("others") { SectionHead(stringResource(R.string.other_conversations), Modifier.animateItem(), voice = HeadVoice.Quiet) }\n', 'if (conversations.current < conversations.count) {\n'),)),
        ('what goes with a conversation is not told', (('apps/android/coach/src/main/kotlin/works/windmill/coach/HistoryPage.kt', 'listOfNotNull(row.goesWithIt?.words(), stringResource', 'listOfNotNull(stringResource'),)),
        ('what a conversation is about is not told', (('apps/android/coach/src/main/kotlin/works/windmill/coach/HistoryPage.kt', 'listOfNotNull(row.about?.words(), row.comesTo.words())', 'listOfNotNull(row.comesTo.words())'),)),
        ('a conversation cannot be deleted', (('apps/android/coach/src/main/kotlin/works/windmill/coach/HistoryPage.kt', 'val delete = { pages.turn { copy(deleting = row.id) } }', 'val delete = { }'),)),
        ('nobody hears of a conversation that began', (('apps/android/coach/src/main/kotlin/works/windmill/coach/TalkWork.kt', 'if (conversation == null && standsIn != null) asked', 'if (conversation != null && standsIn != null) asked'),)),
    ]
]

MISTAKES += [
    Mistake(f"roadmap-coach: {name}", changes, ROADMAP.only("ChatPagesTest", "CoachTest", "CoachPicturesTest", "ReceiptTest", "ReviewTest", "ProposalWordsTest", "RoadmapRoomTest"), (ROADMAP,))
    for name, changes in [
        ('a chat that began elsewhere takes the place of another', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapPages.kt', '            about !in open.chats -> open', '            else -> open'),)),
        ('a chat that began is not found again', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapPages.kt', 'open = open.copy(chats = open.chats + (about to conversation))', 'Unit'),)),
        ('a new chat keeps the old one in its place', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapPages.kt', 'conversation == null -> open.chats - about', 'conversation == null -> open.chats'),)),
        ('an open conversation gives way to one that began', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapPages.kt', 'coach?.about == about && coach.talk.conversation == null -> show', 'coach?.about == about -> show'),)),
        ('what is known of a chat is overwritten', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapPages.kt', 'takeIf { it.about == null && it.talk.conversation == conversation }', 'takeIf { it.talk.conversation == conversation }'),)),
        ('a step under Coach leaves Coach open', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapPages.kt', 'coach = open.coach?.takeIf { it.over < trail.size }, isHistoryOpen', 'coach = open.coach, isHistoryOpen'),)),
        ('a receipt leads into another roadmap', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/ChatPage.kt', 'receipt.isThere && receipt.roadmap == roadmap', 'receipt.isThere'),)),
        ('a receipt leads to a step that is gone', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/ChatPage.kt', 'receipt.isThere && receipt.roadmap == roadmap', 'receipt.roadmap == roadmap'),)),
        ('the names of another roadmap are linked', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/ChatPage.kt', 'opened?.takeIf { it.id == open.about?.of }', 'opened'),)),
        ('of two names as long the first is cut', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/Receipt.kt', 'left.indices.maxWith(compareBy({ left[it] }, { it }))', 'left.indices.maxBy { left[it] }'),)),
        ('an undone change leads and looks as done', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/Receipt.kt', 'if (isUndone) return stringResource(R.string.undone)\n', ''),)),
        ('a record opens on the Graph', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ReviewPage.kt', '(chosen ?: (proposal?.isRecord == true))', '(chosen ?: false)'),)),
        ('a Graph is offered where there is none', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ReviewPage.kt', 'val hasGraph = proposal?.hasGraph == true', 'val hasGraph = proposal != null'),)),
        ('it is applied to a roadmap that is gone', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ReviewPage.kt', 'isFree && proposal.refusal != ProposalRefusal.RoadmapGone -> ButtonState.Enabled', 'isFree -> ButtonState.Enabled'),)),
        ('it is applied twice at once', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ReviewPage.kt', 'val isFree = acts.underWay == null', 'val isFree = true'),)),
        ('any end is what was asked for', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ProposalWork.kt', 'end is ProposalEnd.Stands && end.standing == when (act) {\n                is Act.Apply -> ProposalStanding.Applied\n                is Act.Reject -> ProposalStanding.Rejected\n            }', 'end is ProposalEnd.Stands'),)),
        ('a rejected card opens', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ProposalCard.kt', 'if (standing == ProposalStanding.Applied) Modifier.clickable', 'if (standing != ProposalStanding.Waiting) Modifier.clickable'),)),
        ('a card is answered while another answer is under way', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ProposalCard.kt', 'if (acts.isBusy) ButtonState.Disabled else', 'if (false) ButtonState.Disabled else'),)),
        ('the review stays once it is applied', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/ChatReview.kt', '            if (isReviewed) place.pages.leaveChat()\n', ''),)),
        ('the new step is not looked for', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/ChatReview.kt', 'applied.added?.let(::reveal)', 'Unit'),)),
        ('a refusal is said twice', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/ChatReview.kt', 'is ProposalEnd.Refused -> isReviewed', 'is ProposalEnd.Refused -> false'),)),
        ('an end that no screen shows is told to nobody', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/ChatReview.kt', 'is ProposalEnd.Refused -> isReviewed', 'is ProposalEnd.Refused -> true'),)),
        ('a split says how the roadmap would read', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ProposalWords.kt', 'if (isRemoved && cost != null && after != null) {', 'if (isRemoved && after != null) {'),)),
        ('what else goes with a removed step is not told', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ProposalWords.kt', 'return listOfNotNull(before?.own?.goes())', 'return emptyList()'),)),
        ('a record hides what stood before', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/coach/proposal/ProposalWords.kt', '    if (isRemoved) before?.let { addAll(it.passages(of = null)) }\n    else before', '    if (!isRemoved) before'),)),
        ('a link that goes is drawn as one that stays too', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/graph/MarkSketch.kt', 'marks.links[link] != Mark.Stays', 'marks.links[link] == Mark.Comes'),)),
        ('a step that goes has no veil', (('apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/graph/MarkSketch.kt', 'canvas.drawCircle(across, down, VEIL * wide / 2, fill)\n', 'Unit\n'),)),
    ]
]

MISTAKES += [
    Mistake(f"echo-seat: {name}", changes, JOURNAL.only("LookingBackTest", "EchoSheetTest"), (JOURNAL,))
    for name, changes in [
        ('opening them does not count as seeing them', (('apps/android/journal/src/main/kotlin/works/windmill/journal/LookingBack.kt', '            echoes.arrivalSeen()\n            echoes.tell(EchoStep.Opened)', '            echoes.tell(EchoStep.Opened)'),)),
        ('a sheet without echoes stays', (('apps/android/journal/src/main/kotlin/works/windmill/journal/EchoSheet.kt', 'if (echoes.isEmpty()) lookingBack.letDown()', 'if (echoes.isEmpty() && day.year < 0) lookingBack.letDown()'),)),
        ('the answers do not rest while one is on its way', (('apps/android/journal/src/main/kotlin/works/windmill/journal/EchoSheet.kt', 'isResting = lookingBack.isAnswering(day)', 'isResting = false'),)),
        ('the answers rest for good', (('apps/android/journal/src/main/kotlin/works/windmill/journal/EchoSheet.kt', 'isResting = lookingBack.isAnswering(day)', 'isResting = held.any(Echo::isUseful) || lookingBack.isAnswering(day)'),)),
        ('whoever writes is still on the walk', (('apps/android/journal/src/main/kotlin/works/windmill/journal/JournalPage.kt', '            lookingBack.close()\n            walk.end()\n', '            lookingBack.close()\n'),)),
        ('a count opened leaves the walk on', (('apps/android/journal/src/main/kotlin/works/windmill/journal/JournalPage.kt', '                    walk.end()\n                    lookingBack.pressCount(', '                    lookingBack.pressCount('),)),
    ]
]

MISTAKES += [
    Mistake(f"pause: {name}", changes, crate("journal"), (DEVICE,))
    for name, changes in [
        ('four bridges', (('packages/device/crates/journal/src/talk/take.rs', 'MOST_BRIDGES: usize = 3', 'MOST_BRIDGES: usize = 4'),)),
        ('a take at the last instant of its day', (('packages/device/crates/journal/src/talk/take.rs', 'if at >= self.last_end_at()', 'if at > self.last_end_at()'),)),
        ('a check comes to a take that ended', (('packages/device/crates/journal/src/talk/take.rs', 'self.opening == Opening::Quick && self.sessions.is_empty() && !self.has_ended()', 'self.opening == Opening::Quick && self.sessions.is_empty()'),)),
        ('a check comes to a slow take', (('packages/device/crates/journal/src/talk/take.rs', 'self.opening == Opening::Quick && self.sessions.is_empty() && !self.has_ended()', 'self.sessions.is_empty() && !self.has_ended()'),)),
        ('a quick take keeps the page of its touch', (('packages/device/crates/journal/src/talk/take.rs', '        self.read_page(desk.held());\n        match self.refusal(at)', '        match self.refusal(at)'),)),
        ('the first code wins', (('packages/device/crates/journal/src/talk/take.rs', 'self.code = code.or(self.code);', 'self.code = self.code.or(code);'),)),
        ('a full page takes the last turn', (('packages/device/crates/journal/src/talk/take.rs', 'true => session.words_on_full_page(),', 'true => session.words(),'),)),
        ('an earlier session is heard', (('packages/device/crates/journal/src/talk/take.rs', 'if self.has_ended() || !is_last {', 'if self.has_ended() {'),)),
        ('last words without room are placed', (('packages/device/crates/journal/src/talk/take.rs', 'self.session(call).filter(|_| !has_room)', 'self.session(call).filter(|_| !has_room && false)'),)),
        ('a refused bridge leaves its session waiting', (('packages/device/crates/journal/src/talk/take.rs', '            session.give_up();\n        }\n\n        self.blame(EndCause::Bridge, code);', '        }\n\n        self.blame(EndCause::Bridge, code);'),)),
        ('a loss after the end opens a bridge', (('packages/device/crates/journal/src/talk/take.rs', '        if self.end_sent_at.is_some() {\n            return self.finish(desk);\n        }\n', ''),)),
        ('a phone that is left waits for its door', (('packages/device/crates/journal/src/talk/take.rs', 'if cause == EndCause::LeftFront && !self.has_started()', 'if cause == EndCause::LeftFront && self.captured > 0 && !self.has_started()'),)),
        ('a lost session answered with nothing waits on', (('packages/device/crates/journal/src/talk/take.rs', '            session.give_up();\n            session.take_as_heard();\n', '            session.take_as_heard();\n'),)),
        ('a recovery comes before a take', (('packages/device/crates/journal/src/talk/takes.rs', 'if recovery < take =>', 'if recovery <= take =>'),)),
        ('a recovery reads by the mark that was lost', (('packages/device/crates/journal/src/talk/takes.rs', 'Some(mark) if reading.reads_by(&mark) => reading.read_by(mark),', 'Some(mark) if reading.reads_by(&mark) => {}'),)),
        ('a refused press hides a recovery', (('packages/device/crates/journal/src/talk/takes.rs', '        if has_ended && self.shown == Some(Part::Recovery) {\n            return;\n        }\n', ''),)),
        ('last words are shown settled at once', (('packages/device/crates/journal/src/talk/session.rs', 'SpokenWords::new(words.clone(), self.stored.has_last_words)', 'SpokenWords::new(words.clone(), true)'),)),
        ('a session is heard after its loss', (('packages/device/crates/journal/src/talk/session.rs', '!self.is_lost && self.last_words.is_none()', 'self.last_words.is_none()'),)),
        ('a session is heard after its last words', (('packages/device/crates/journal/src/talk/session.rs', '!self.is_lost && self.last_words.is_none()', '!self.is_lost'),)),
        ('a turn without a word is counted', (('packages/device/crates/journal/src/talk/session.rs', '.filter(|turn| Document::is_writing(turn.words.as_str())).count()', '.filter(|turn| turn.number > 0).count()'),)),
        ('a full page counts the words it has no room for', (('packages/device/crates/journal/src/talk/session.rs', 'SpokenWords::new(self.stored.words.clone(), true)]', 'SpokenWords::new(self.stored.words.clone(), false)]'),)),
        ('a misfit found by an answer keeps its mark', (('packages/device/crates/journal/src/talk/recovery.rs', '        if TakeRecovery::misfits(mark, desk.held().text()) {\n            self.drop_mark(desk);\n            return None;\n        }\n', ''),)),
        ('a passage read over other words', (('packages/device/crates/journal/src/talk/passage.rs', 'true => rest.is_empty(),', "true => rest.is_empty() || rest.starts_with(' '),"),)),
        ('a page read whose take wrote nothing and another did', (('packages/device/crates/journal/src/talk/passage.rs', 'false => !Document::is_writing(rest),', 'false => true,'),)),
        ('the first of two equal pages is the taken one', (('packages/device/crates/journal/src/talk/desk.rs', '.rposition(|left| left.holds_same(held))', '.position(|left| left.holds_same(held))'),)),
        ('frames that do not follow join a run', (('packages/device/crates/journal/src/talk/desk.rs', '            && *last + 1 == frame\n', '            && *last < frame\n'),)),
        ('a digest is printed', (('packages/device/crates/journal/src/talk/mark.rs', 'formatter.write_str("PageDigest")', 'write!(formatter, "{:x}", self.0)'),)),
        ("a mark without a session's name", (('packages/device/crates/journal/src/talk/mark.rs', 'CallId::new(session.get("callId")?.as_str()?)?', 'CallId::new(session.get("callId")?.as_str()?).or(CallId::new("AAAAAAAAAAAAAAAAAAAAAA"))?'),)),
        ('spoken words that are gone delete the page', (('packages/device/crates/journal/src/edit.rs', '        let is_another_body = typed.document().body() != typed_over.document().body();\n        let has_words', '        let is_another_body = typed != typed_over;\n        let has_words'),)),
        ('a save that waits is not joined here', (('packages/device/crates/journal/src/held.rs', 'is_kept_by_phone || !self.refused.is_empty()', 'is_kept_by_phone'),)),
    ]
]
