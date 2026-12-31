# Talk's keepers, its page and its key in the Android app: the mistakes in Kotlin that lived in the trial 52883286808.
from mistakes import Gradle, Mistake

HANDS = 'apps/android/app/src/main/kotlin/works/windmill/app/talk/JournalTalk.kt'
KEEPER = 'apps/android/app/src/main/kotlin/works/windmill/app/talk/TalkKeeper.kt'
WHOLE_APP = 'apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt'
PAGE = 'apps/android/journal/src/main/kotlin/works/windmill/journal/JournalPage.kt'
FINGER = 'apps/android/journal/src/main/kotlin/works/windmill/journal/talk/TalkFinger.kt'
TALK = 'apps/android/journal/src/main/kotlin/works/windmill/journal/talk/Talk.kt'
WAY = 'apps/android/app/src/main/kotlin/works/windmill/app/outside/Way.kt'

SCREENS = Gradle(":app:testProbeUnitTest", minutes=3)
JOURNAL = Gradle(":journal:testDebugUnitTest", minutes=2)

MISTAKES = [
    Mistake(name, changes, SCREENS.only("TalkKeeperTest", "TalkInAppTest", "WindmillApplicationTest", "WaysInTest"), (SCREENS,))
    for name, changes in [
        ('a sound passes what happened before it', ((KEEPER, '                    happened.onReceive { it }\n                    sounds.onReceive { TalkHeard.Frame(it) }', '                    sounds.onReceive { TalkHeard.Frame(it) }\n                    happened.onReceive { it }'),)),
        ('the room does not read what was written', ((KEEPER, 'if (LaneName.JOURNAL in turn.turn.changed) onWritten()', 'if (turn.turn.changed.isEmpty()) onWritten()'),)),
        ("a press writes on yesterday's page", ((HANDS, '                if (writing.given.day != journal.today()) journal.comeToToday()\n', ''),)),
        ('a press that is owed does not wait for the account', ((HANDS, ' && account.progress == AccountProgress.Rests && !aiAnswers.isReading', ''),)),
        ('a press that is owed goes on for nobody', ((HANDS, 'return isOwed && account.whose is Whose.Persons && ', 'return isOwed && '),)),
        ('a press is owed for good', ((HANDS, '    override fun press() {\n        isOwed = false\n', '    override fun press() {\n'),)),
        ('an end leaves a press owed', ((HANDS, '    override fun end() {\n        isOwed = false\n', '    override fun end() {\n'),)),
        ('whoever is signed in already is asked in as somebody new', ((HANDS, 'is Whose.Persons -> SignInOffer.Again', 'is Whose.Persons -> SignInOffer.Talk'),)),
        ('a press is owed after a decline', ((HANDS, 'isOwed = it == OfferTurn.SignedIn', 'isOwed = it != OfferTurn.Strayed'),)),
        ('a press is owed to whoever went elsewhere', ((HANDS, 'isOwed = it == OfferTurn.SignedIn', 'isOwed = it != OfferTurn.Declined'),)),
        ('a declined offer to keep the pages comes again', ((WHOLE_APP, 'if (it == OfferTurn.Declined) journal.declineKeep()', 'if (it == OfferTurn.Strayed) journal.declineKeep()'),)),
        ('the microphone does not wait for the one before', ((KEEPER, 'opening.withLock { microphone.listen(sounds::send) }', 'microphone.listen(sounds::send)'),)),
        ('a press on its way outlives the app', ((HANDS, '        isOwed = false\n        lastPress += 1\n        keeper.hear', '        isOwed = false\n        keeper.hear'),)),
        ('a press asks nobody whether the app was left', ((HANDS, 'writing?.handsOver() == true && press == lastPress', 'writing?.handsOver() == true'),)),
        ('a kept way that is gone ends the app', ((WAY, 'catch (_: IllegalArgumentException)', 'catch (_: IllegalStateException)'),)),
    ]
]

MISTAKES += [
    Mistake(name, changes, JOURNAL.only("TalkTest"), (JOURNAL,))
    for name, changes in [
        ('Talk is pressed while a question stands', ((PAGE, 'canPress = take == TalkStage.Rests && !isWaiting', 'canPress = take == TalkStage.Rests'),)),
        ('whoever writes leaves the answer standing', ((PAGE, '            walk.end()\n            talk?.dismiss()\n', '            walk.end()\n'),)),
        ('the note stays while somebody speaks', ((PAGE, '            writing.began()\n            writing.ended()\n', '            writing.ended()\n'),)),
        ('a finger locks before it has held', ((FINGER, 'if (stand != Stand.Holds) return', 'if (stand == Stand.Away) return'),)),
        ('a press that is looked into rests', ((TALK, 'if (isChecking) TalkStage.Opens else TalkStage.Rests', 'TalkStage.Rests'),)),
    ]
]
