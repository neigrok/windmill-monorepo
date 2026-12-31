# What waited in the line of trials as thirteen lists, each mistake behind the name of its list.
from mistakes import Cargo, Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=3.5)
JOURNAL = Gradle(":journal:testDebugUnitTest", minutes=1)
SYSTEM = Gradle(":system:testDebugUnitTest", minutes=0.5)


def crate(name: str) -> Cargo:
    return Cargo(f"-p device_{name}", "packages/device")


MISTAKES = []

MISTAKES += [
    Mistake(f"answers: {name}", changes, APP.only("EchoKeeperTest", "KeptJournalTest", "AiAnswersKeeperTest", "KeptAiServicesTest"), (APP,))
    for name, changes in [
        ('the answers of the one before decide for whoever comes', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'it.account == account && it.journalAsk == null', 'it.journalAsk == null'),)),
        ('an open question counts as an answer', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'it.account == account && it.journalAsk == null', 'it.account == account'),)),
        ('an open question counts as a no', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'Grounds(account, isOnline, said?.isEchoesOn)', 'Grounds(account, isOnline, said?.isEchoesOn ?: false)'),)),
        ('a no takes away what was found before', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'if (!now.isOnline) return@collectLatest', 'if (!now.isOnline || !isEchoesOn) return@collectLatest'),)),
        ('the service is asked without a network', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', '            if (!now.isOnline) return@collectLatest\n', ''),)),
        ('new echoes are looked for after a no', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'if (isEchoesOn) awaited', 'awaited'),)),
        ("tonight's page looks at the switch alone", (('apps/android/app/src/main/kotlin/works/windmill/app/KeptJournal.kt', 'LaunchedEffect(aiAnswers?.answers) {', 'LaunchedEffect(aiAnswers?.answers?.isEchoesOn) {'),)),
        ("tonight's page looks at the answers once", (('apps/android/app/src/main/kotlin/works/windmill/app/KeptJournal.kt', 'LaunchedEffect(aiAnswers?.answers) {', 'LaunchedEffect(Unit) {'),)),
        ("tonight's page is written on before it is known whether it asks", (('apps/android/app/src/main/kotlin/works/windmill/app/KeptJournal.kt', '                if (aiAnswers != null && aiAnswers.answers == null) delay(LongestSilence)\n', ''),)),
    ]
]

MISTAKES += [
    Mistake(f"answers: {name}", changes, APP.only("EchoKeeperTest", "KeptJournalTest", "AiAnswersKeeperTest", "KeptAiServicesTest"), (APP, crate("app"),))
    for name, changes in [
        ("the answers are nobody's", (('packages/device/crates/app/src/ai_answers.rs', 'account: phone.ai_account()?,', 'account: None,'),)),
    ]
]

MISTAKES += [
    Mistake(f"answers: {name}", changes, APP.only("EchoKeeperTest", "KeptJournalTest", "AiAnswersKeeperTest", "KeptAiServicesTest"), (APP, crate("android"),))
    for name, changes in [
        ('the journal asks about Talk', (('packages/device/crates/android/src/ai_answers.rs', 'answers.ask(AiUse::OpenJournal)', 'answers.ask(AiUse::PressTalk)'),)),
        ('the journal never asks', (('packages/device/crates/android/src/ai_answers.rs', 'journal_ask: answers.ask(AiUse::OpenJournal).map(AiAskOut::from)', 'journal_ask: None'),)),
        ("the journal's question can be put off", (('packages/device/crates/android/src/ai_answers.rs', 'is_blocking: ask.is_blocking()', 'is_blocking: false'),)),
    ]
]

MISTAKES += [
    Mistake(f"leftover: {name}", changes, APP.only("RoadmapKeeperTest"), (APP,))
    for name, changes in [
        ('what the binding tells of them does not reach the keeper', (('apps/android/app/src/main/kotlin/works/windmill/app/StoredRoadmap.kt', 'lane.ask { held.hasTwinsToSettle() }', 'false'),)),
    ]
]

MISTAKES += [
    Mistake(f"follow: {name}", changes, APP.only("SharedRoadmapsKeeperTest", "RoadmapKeeperTest", "DriverTest", "WindmillApplicationTest"), (APP,))
    for name, changes in [
        ('a look that ends keeps following', (('apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt', 'withContext(NonCancellable) { tell { it.letGoOfRoadmap(roadmap) } }', 'if (roadmap.isEmpty()) tell { it.letGoOfRoadmap(roadmap) }'),)),
        ('the store tells nobody of a change', (('apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt', '                sharedRoadmaps.readAgain()\n', ''),)),
        ('whoever is signed out asks as nobody at all', (('apps/android/app/src/main/kotlin/works/windmill/app/syncing/Driver.kt', 'Speaker.Nobody -> null', 'Speaker.Nobody -> return null'),)),
        ('whoever has no session copies all the same', (('apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt', 'Holding.Nothing, null -> return ForkEnd.SignedOut', 'Holding.Nothing, null -> null'),)),
        ('a session that cannot be read now counts as none', (('apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt', 'Holding.Unknown -> return ForkEnd.Unknown', 'Holding.Unknown -> return ForkEnd.SignedOut'),)),
        ('what is wrong with an answer is told to nobody', (('apps/android/app/src/main/kotlin/works/windmill/app/ServiceCalls.kt', 'failure?.let { tell(', 'failure?.takeIf { false }?.let { tell('),)),
    ]
]

MISTAKES += [
    Mistake(f"cover: {name}", changes, APP.only("LinksTest", "SharedRoadmapsKeeperTest", "WindmillApplicationTest"), (APP,))
    for name, changes in [
        ('the app opens every page of the site', (('apps/android/app/src/main/AndroidManifest.xml', 'android:pathPrefix="/t/t_"', 'android:pathPrefix="/"'),)),
        ('the app opens each link that begins like one', (('apps/android/app/src/main/AndroidManifest.xml', 'android:pathPrefix="/t/t_"', 'android:pathPrefix="/t"'),)),
        ('the way back from Apple is taken for a link', (('apps/android/app/src/main/kotlin/works/windmill/app/outside/Way.kt', 'intent.data?.takeIf { it.path != APPLES_WAY_BACK } ?: return null', 'intent.data ?: return null'),)),
        ('nobody asks who sent a link that finds the app open', (('apps/android/app/src/main/kotlin/works/windmill/app/MainActivity.kt', 'Way.asked(intent, referrer)?.let', 'Way.asked(intent, null)?.let'),)),
        ('the link before it answers for who sent this one', (('apps/android/app/src/main/kotlin/works/windmill/app/MainActivity.kt', '        setIntent(intent)\n', ''),)),
        ("a link without a sender counts as this app's own", (('apps/android/app/src/main/kotlin/works/windmill/app/outside/Way.kt', 'sender?.toString() != OURSELVES', 'sender != null && "$sender" != OURSELVES'),)),
        ('the page stays for the next time', (('apps/android/app/src/main/kotlin/works/windmill/app/Windmill.kt', '    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { endLeaving() }\n    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { endLeaving() }\n', ''),)),
        ('a link is followed again by an app made anew', (('apps/android/app/src/main/kotlin/works/windmill/app/Windmill.kt', '                onLinkOpen()\n', ''),)),
        ('what the link lies over is left', (('apps/android/app/src/main/kotlin/works/windmill/app/Pages.kt', '        stack.removeAll { it is Page.OfLink }\n', '        stack.clear()\n'),)),
        ('how far the owner is is asked for with each change', (('apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt', 'if (opening is Opening.Read && !isAsked) {', 'if (opening is Opening.Read) {'),)),
        ('a service that does not say it is asked again with each change', (('apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt', '                isAsked = true\n                progress = progress(roadmap)\n', '                progress = progress(roadmap)\n                isAsked = progress != null\n'),)),
        ('what the service says of the owner is not shown', (('apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt', 'if (progress == null) opening else', 'if (progress != null) opening else'),)),
    ]
]

MISTAKES += [
    Mistake(f"link: {name}", changes, APP.only("WorkoutLinksKeeperTest", "WindmillApplicationTest"), (APP,))
    for name, changes in [
        ('a link is asked for with no session', (('apps/android/app/src/main/kotlin/works/windmill/app/WorkoutLinksKeeper.kt', 'calls.carry(it, session)', 'calls.carry(it, session = null)'),)),
        ('whoever has no session is told that it failed', (('apps/android/app/src/main/kotlin/works/windmill/app/WorkoutLinksKeeper.kt', 'Holding.Nothing -> return LinkEnd.NotDone(LinkTrouble.SignedOut)', 'Holding.Nothing -> return LinkEnd.NotDone(LinkTrouble.Failed)'),)),
        ('what is ended is asked for instead', (('apps/android/app/src/main/kotlin/works/windmill/app/WorkoutLinksKeeper.kt', 'revokeWorkoutLinkCall(workout), ::hearWorkoutLinkRevoked', 'workoutLinkCall(workout), ::hearWorkoutLink'),)),
        ('the sheet waits for whoever came out elsewhere', (('apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt', 'signIn.offer(offer) { if (it == OfferTurn.Strayed) workoutLinks.close() }', 'signIn.offer(offer) { }'),)),
        ('whoever signed in is still asked to', (('apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt', 'person?.takeUnless { it.isPaused }?.account', 'person?.takeIf { it.isPaused }?.account'),)),
    ]
]

MISTAKES += [
    Mistake(f"block: {name}", changes, APP.only("SharedRoadmapsKeeperTest", "BlockedPeopleTest", "LinksTest"), (APP,))
    for name, changes in [
        ('an unblocking blocks', (('apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt', 'if (block.isBlocked) blockCall(block.roadmap) else unblockCall(block.roadmap)', 'if (block.isBlocked) blockCall(block.roadmap) else blockCall(block.roadmap)'),)),
        ('a report says whose it is', (('apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt', 'doors.report(it, session = null)', 'doors.report(it, account()?.let { whose -> (vault.holding(whose) as? Holding.Kept)?.credential })'),)),
        ('whoever was not unblocked leaves the list', (('apps/android/app/src/main/kotlin/works/windmill/app/BlockedPeopleKeeper.kt', 'if (end == BlockEnd.Done) heard = heard?.without(roadmap)', 'heard = heard?.without(roadmap)'),)),
        ('the count stays as somebody goes', (('apps/android/app/src/main/kotlin/works/windmill/app/BlockedPeopleKeeper.kt', 'BlockedRoadmaps(left, count - (roadmaps.size - left.size).toULong())', 'BlockedRoadmaps(left, count)'),)),
        ('the same person stands there twice', (('apps/android/app/src/main/kotlin/works/windmill/app/BlockedPeopleKeeper.kt', 'said.roadmaps.filterNot { it.id in here }', 'said.roadmaps'),)),
        ('what was heard goes where nobody answers', (('apps/android/app/src/main/kotlin/works/windmill/app/BlockedPeopleKeeper.kt', 'if (said != null) heard = said', 'heard = said'),)),
        ('an answer for whoever has left is shown', (('apps/android/app/src/main/kotlin/works/windmill/app/BlockedPeopleKeeper.kt', '        if (person.account != account) return@withLock\n\n        isUnread', '\n        account = person.account\n        isUnread'),)),
        ('the next ones are never asked for', (('apps/android/shell/src/main/kotlin/works/windmill/shell/BlockedPeoplePage.kt', 'people.size < blocked.count && lastInSight', 'people.size > blocked.count && lastInSight'),)),
        ('You leads to nobody', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptSignIn.kt', '.takeIf { blockedCount > 0 }', ''),)),
        ('whoever could not be unblocked is not told why', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptBlockedPeople.kt', 'if (trouble != null) scope.launch { snacks.showSnackbar(trouble) }', ''),)),
        ('a page that another app opened leads into this one', (('apps/android/app/src/main/kotlin/works/windmill/app/Windmill.kt', 'if (page.isFromOtherApp) wayToOtherApp(onGone = close) else close', 'close'),)),
        ('whoever is back before Android has stopped the app still sees the link', (('apps/android/app/src/main/kotlin/works/windmill/app/Windmill.kt', '    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { endLeaving() }\n', ''),)),
        ('a page that nobody sees any more stands until somebody is back', (('apps/android/app/src/main/kotlin/works/windmill/app/Windmill.kt', '    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { endLeaving() }\n', ''),)),
        ('the next Home closes the link that was opened again', (('apps/android/app/src/main/kotlin/works/windmill/app/Windmill.kt', '            isLeaving = false\n            onGone()', '            onGone()'),)),
    ]
]

MISTAKES += [
    Mistake(f"coach-share: {name}", changes, APP.only("CoachTurnsTest", "StoredGymCoachTest"), (APP,))
    for name, changes in [
        ('a link is asked for with no session', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '                        if (session == null) {\n                            act { turn.hearLink(status = null, ByteArray(0)).turn }\n                            return@use\n                        }\n', ''),)),
        ('nobody hears that the service refused', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '                                failure = heard.failure\n', ''),)),
        ('a link that Coach made is shown as ended', (('apps/android/app/src/main/kotlin/works/windmill/app/StoredGymCoach.kt', 'GymAbility.SHARE_SESSION -> Ability.ShareWorkout', 'GymAbility.SHARE_SESSION -> Ability.EndWorkoutLink'),)),
    ]
]

MISTAKES += [
    Mistake(f"coach-share: {name}", changes, APP.only("CoachTurnsTest", "StoredGymCoachTest"), (APP, crate("android"),))
    for name, changes in [
        ('a link that is made is told to us as one that ends', (('packages/device/crates/android/src/workout_link.rs', 'LinkCall::Make(_) => ApiOperation::ShareWorkout', 'LinkCall::Make(_) => ApiOperation::RevokeWorkoutLink'),)),
    ]
]

MISTAKES += [
    Mistake(f"sharing: {name}", changes, APP.only("RoadmapKeeperTest", "StepKeeperTest", "WindmillApplicationTest", "SignInKeeperTest"), (APP,))
    for name, changes in [
        ('a share whose end is not known is taken for done', (('apps/android/app/src/main/kotlin/works/windmill/app/RoadmapKeeper.kt', '(roadmap.sharing?.link != null) == change.isPublic', 'true'),)),
        ('the sheet lies over the page of the address', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptSignIn.kt', 'asks || update.stands || account.isJoining || standing?.isOfSignIn == true', 'asks || update.stands || account.isJoining'),)),
        ('whoever is paused is offered a first sign-in', (('apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt', 'val offer = if (account.person == null) first else SignInOffer.Again', 'val offer = first'),)),
    ]
]

MISTAKES += [
    Mistake(f"proposals-first: {name}", changes, APP.only("CoachTurnsTest"), (APP,))
    for name, changes in [
        ('the line stays held after its turn', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '                    carry(turn, shown)\n                } finally {\n                    line.value = Line.Free\n                }', '                    carry(turn, shown)\n                } finally {\n                    shown.placed.complete(Unit)\n                }'),)),
    ]
]

MISTAKES += [
    Mistake(f"roadmap-coach: {name}", changes, APP.only("RoadmapCoachKeeperTest", "StoredRoadmapCoachTest", "StoredProposalTest", "RoadmapGraphTest", "CoachTurnsTest"), (APP,))
    for name, changes in [
        ('a stopped answer is told as one that failed', (('apps/android/app/src/main/kotlin/works/windmill/app/RoadmapCoachKeeper.kt', 'Standing.Stopped -> return', 'Standing.Stopped -> false'),)),
        ('an answer that was seen is told of again', (('apps/android/app/src/main/kotlin/works/windmill/app/RoadmapCoachKeeper.kt', 'if (it.conversation == null) it.about != about else it.conversation != conversation', 'if (it.conversation == null) it.about != about else true'),)),
        ('an answer in a deleted conversation is told of', (('apps/android/app/src/main/kotlin/works/windmill/app/RoadmapCoachKeeper.kt', '        if (isGone) ended = ended.filter { it.conversation != conversation }\n', ''),)),
        ('the Board stays old after Apply', (('apps/android/app/src/main/kotlin/works/windmill/app/RoadmapCoachKeeper.kt', '        readBoth()\n', '        readAgain()\n'),)),
        ('one that nobody knows to be written is called not written', (('apps/android/app/src/main/kotlin/works/windmill/app/RoadmapCoachKeeper.kt', 'found.proposal.read.standing.takeIf { it != ProposalStanding.Waiting }', 'found.proposal.read.standing.takeIf { false }'),)),
        ('the answer to a change says what it rests on', (('apps/android/app/src/main/kotlin/works/windmill/app/StoredRoadmapCoach.kt', '.takeIf { held.text.isNotBlank() }', ''),)),
        ('an earlier act that waits is not told', (('apps/android/app/src/main/kotlin/works/windmill/app/StoredProposal.kt', 'ProposalRefusal.RoadmapBusy.takeIf { waitsForEarlier }', 'ProposalRefusal.RoadmapBusy.takeIf { waitsForEarlier && held.after == null }'),)),
        ('a renamed step says its new name before too', (('apps/android/app/src/main/kotlin/works/windmill/app/StoredProposal.kt', 'held.renamed?.takeIf { it != label }', 'held.renamed'),)),
        ('what goes is marked as what changes', (('packages/device/crates/android/src/graph.rs', 'ReviewMark::Removed => 3', 'ReviewMark::Removed => 2'),)),
    ]
]

MISTAKES += [
    Mistake(f"survivors-again: {name}", changes, APP.only("AppLifeTest", "AccountKeeperTest", "EventKeeperTest"), (APP,))
    for name, changes in [
        ('they look before it is known whose the phone is', (('apps/android/app/src/main/kotlin/works/windmill/app/AppLife.kt', '            isKnown.await()\n            while (true) {', '            while (true) {'),)),
        ('a phone that cannot read its session is told as paused', (('apps/android/app/src/main/kotlin/works/windmill/app/account/AccountKeeper.kt', 'is Holding.Kept, Holding.Unknown -> RestoreOutcome.SIGNED_IN', 'is Holding.Kept -> RestoreOutcome.SIGNED_IN\n            Holding.Unknown -> RestoreOutcome.PAUSED'),)),
    ]
]

MISTAKES += [
    Mistake(f"page: {name}", changes, APP.only("AccountKeeperTest", "DeletionTest"), (APP,))
    for name, changes in [
        ('whoever comes to the page again is taken at their word', (('apps/android/app/src/main/kotlin/works/windmill/app/account/DeletionKeeper.kt', '        question = null\n        isMeant = false\n', '        question = null\n'),)),
        ('no address is needed', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptDeletion.kt', 'confirms = { confirmsDeletion(it, person.email) }', 'confirms = { true }'),)),
    ]
]

MISTAKES += [
    Mistake(f"echo-seat: {name}", changes, APP.only("EchoKeeperTest"), (APP,))
    for name, changes in [
        ('what is awaited is looked up for anybody', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'words?.leftTo(account)?.let { lookFor', 'words?.let { lookFor'),)),
        ("what is awaited is nobody's", (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'Awaited(journal.noEchoes()?.account(), day', 'Awaited(null, day'),)),
        ('what somebody else wrote is left to anybody', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', '            else -> null\n', '            else -> this\n'),)),
        ('what was written signed out is left to nobody', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'null -> copy(account = account)', 'null -> null'),)),
        ('what was written signed out is left to everybody', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'null -> copy(account = account)', 'null -> this'),)),
        ('whoever leaves keeps what is awaited', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', '        awaited.update { it?.leftTo(journal.noEchoes()?.account()) }\n', ''),)),
        ("what is new is measured against another's echoes", (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'known?.takeIf { it.account() == account }?.let { on(page) }', 'known?.let { on(page) }'),)),
        ('what was found for whoever left is held on to', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', '            known = null\n            arrivedOn = null\n', '            arrivedOn = null\n'),)),
        ('what was new for whoever left is new for the next', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', '            known = null\n            arrivedOn = null\n', '            known = null\n'),)),
        ('the page hears of nobody who left', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', '            arrivedOn = null\n            return true\n', '            arrivedOn = null\n            return false\n'),)),
        ('calls go side by side', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'account: String): Boolean = carrying.withLock {', 'account: String): Boolean = run {'),)),
        ('the first list is said to be new', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'before?.map(Echo::day) ?: return true', 'before.orEmpty().map(Echo::day)'),)),
        ('useful is said again of what was useful', (('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'on(day).filterNot(Echo::isUseful).all', 'on(day).all'),)),
        ('the words of an echo end one later', (('apps/android/app/src/main/kotlin/works/windmill/app/StoredJournal.kt', 'echo.start.toInt() until echo.end.toInt()', 'echo.start.toInt()..echo.end.toInt()'),)),
    ]
]

MISTAKES += [
    Mistake(f"echo-seat: {name}", changes, APP.only("EchoKeeperTest"), (APP, JOURNAL,))
    for name, changes in [
        ('whoever left leaves their failure', (('apps/android/journal/src/main/kotlin/works/windmill/journal/LookingBack.kt', '        introduces = false\n        hasFailed = false\n        answers.clear()', '        introduces = false\n        answers.clear()'),)),
        ('whoever left leaves their day', (('apps/android/journal/src/main/kotlin/works/windmill/journal/LookingBack.kt', '        letDown()\n        day = null\n', '        letDown()\n'),)),
    ]
]

MISTAKES += [
    Mistake(f"echo-seat: {name}", changes, APP.only("TalkKeeperTest", "TalkInAppTest"), (APP,))
    for name, changes in [
        ('Talk hears of nobody who left', (('apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt', '        talk.hear(TalkHeard.Woke)\n', ''),)),
        ('whoever left is heard on', (('apps/android/app/src/main/kotlin/works/windmill/app/talk/TalkKeeper.kt', '            TalkOrder.LetGoOfAll -> {\n                listening?.cancel()\n', '            TalkOrder.LetGoOfAll -> {\n'),)),
        ('what whoever left waits for comes to the next', (('apps/android/app/src/main/kotlin/works/windmill/app/talk/TalkKeeper.kt', '                carried.values.forEach(Job::cancel)\n                carried.clear()\n', ''),)),
        ('a press that is owed goes on for anybody', (('apps/android/app/src/main/kotlin/works/windmill/app/talk/JournalTalk.kt', 'isOwed && account.whose is Whose.Persons && account.progress', 'isOwed && account.progress'),)),
        ('a press that is owed is owed whoever answers', (('apps/android/app/src/main/kotlin/works/windmill/app/talk/JournalTalk.kt', 'isOwed = it == OfferTurn.SignedIn', 'isOwed = true'),)),
    ]
]

MISTAKES += [
    Mistake(f"pause: {name}", changes, APP.only("PhoneMicrophoneTest", "TalkInAppTest"), (APP, SYSTEM,))
    for name, changes in [
        ('it is allowed always', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'context.checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED', 'context.checkSelfPermission(RECORD_AUDIO) <= PERMISSION_GRANTED'),)),
        ('a call that goes on is not heeded', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (!silence.begin()) return@withContext MicrophoneEnd.Failed', 'silence.begin()'),)),
        ('other apps stay silent', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '            silence.end()\n', ''),)),
        ('it stays open after its end', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '                record.release()\n', '                record.audioSessionId\n'),)),
        ('other apps play on', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE)\n', 'AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)\n'),)),
        ('other apps hear along', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '.setPrivacySensitive(true)', '.setPrivacySensitive(false)'),)),
        ('it hears as in a call', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'setAudioSource(AudioSource.VOICE_RECOGNITION)', 'setAudioSource(AudioSource.VOICE_COMMUNICATION)'),)),
        ('earbuds are not looked for', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '                earbuds.begin()\n', ''),)),
        ('earbuds are kept', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '            earbuds.end()\n', ''),)),
        ('earbuds that are refused take the app down', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'catch (_: RuntimeException) {\n            false', 'catch (_: java.io.IOException) {\n            false'),)),
        ('earbuds that were not given are let go of', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'catch (_: RuntimeException) {\n            false', 'catch (_: RuntimeException) {\n            true'),)),
        ('earbuds that are not taken back cost the take its end', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'catch (_: RuntimeException) {\n            // Android', 'catch (_: java.io.IOException) {\n            // Android'),)),
        ('earbuds that are given are not known', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'worn != null && audio.setCommunicationDevice(worn)', 'worn != null && !audio.setCommunicationDevice(worn)'),)),
        ('only new earbuds are looked for', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', ' || it.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO', ''),)),
        ('only old earbuds are looked for', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'it.type == AudioDeviceInfo.TYPE_BLE_HEADSET || ', ''),)),
        ('the speaker counts as earbuds', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'it.type == AudioDeviceInfo.TYPE_BLE_HEADSET || ', 'it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER || '),)),
        ('a microphone that is off is told as taken', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (isMuted && !hasHeard) return MicrophoneEnd.Failed\n', ''),)),
        ('a microphone that is taken did not open', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (isMuted && !hasHeard) return MicrophoneEnd.Failed\n', 'if (isMuted) return MicrophoneEnd.Failed\n'),)),
        ('silence is heard as sound', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (isMuted || silence.isBroken) return MicrophoneEnd.Taken', 'if (silence.isBroken) return MicrophoneEnd.Taken'),)),
        ('a call does not end it', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (isMuted || silence.isBroken) return MicrophoneEnd.Taken', 'if (isMuted) return MicrophoneEnd.Taken'),)),
        ("another recording's silence ends it", (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'it.clientAudioSessionId == record.audioSessionId && it.isClientSilenced', 'it.isClientSilenced'),)),
        ('another microphone goes on', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '            if (source.isGone(record.routedDevice?.id)) return MicrophoneEnd.Gone\n', ''),)),
        ('the first sound is never known', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '            hasHeard = true\n', ''),)),
        ('sounds are half as long', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'const val BYTES_A_SOUND = SAMPLES_A_SECOND / 10 * 2', 'const val BYTES_A_SOUND = SAMPLES_A_SECOND / 10'),)),
        ('a second piece lies over the first', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'record.read(sound, filled, sound.size - filled,', 'record.read(sound, 0, sound.size - filled,'),)),
        ('a piece counts as a sound', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'while (filled < sound.size) {', 'while (filled == 0) {'),)),
        ('a microphone that breaks is asked for ever', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (read < 0) return null', 'if (read < -100) return null'),)),
        ('only a lasting loss of the sound ends it', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)', 'change == AudioManager.AUDIOFOCUS_LOSS)'),)),
        ('only a short loss of the sound ends it', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)', 'change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)'),)),
        ('an app that wants others lower ends it', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)', 'change < 0)'),)),
        ("Android's change over counts as gone", (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (hears == null || hears == before) return false', 'if (hears == before) return false'),)),
        ('putting earbuds on ends it', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'return before != null && before !in present()', 'return before != null'),)),
        ('the first microphone counts as another', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'return before != null && before !in present()', 'return before !in present()'),)),
        ('the microphone before is remembered for good', (('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '        microphone = hears\n', '        microphone = microphone ?: hears\n'),)),
    ]
]

MISTAKES += [
    Mistake(f"pause: {name}", changes, APP.only("CoachTurnsTest", "RoadmapCoachKeeperTest"), (APP,))
    for name, changes in [
        ('nobody shows the words that wait', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '                act { turn.showText() }\n', ''),)),
        ('nobody waits', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '            showing = launch {\n                delay(left.toLong())\n                showing = null\n                act { turn.showText() }\n            }\n', ''),)),
        ('a second wait begins beside the first', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '            if (showing != null) return\n', ''),)),
        ('only one wait a turn', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '                showing = null\n', ''),)),
        ('a wait outlives the turn', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '            showing?.cancel()\n', ''),)),
        ('the wait is over at once', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', 'delay(left.toLong())', 'delay(1)'),)),
        ('the wait takes twenty times as long', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', 'delay(left.toLong())', 'delay(left.toLong() * 20)'),)),
    ]
]
