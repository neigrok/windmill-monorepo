# The mistakes that lived or hung in the trial of what waited, planted again with one test named for each.
from mistakes import Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=3.5)

MISTAKES = [
    Mistake(
        'answers: the answers of the one before decide for whoever comes',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'it.account == account && it.journalAsk == null', 'it.journalAsk == null'),
        ),
        APP.only('EchoKeeperTest.nothing is asked for whoever signs in next until they have answered themselves, though the one before had said yes'),
        (APP,),
    ),
    Mistake(
        'leftover: what the binding tells of them does not reach the keeper',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/StoredRoadmap.kt', 'lane.ask { held.hasTwinsToSettle() }', 'false'),
        ),
        APP.only('RoadmapKeeperTest.a folder that two phones made under one name becomes one on both by itself, with the guide of the younger one'),
        (APP,),
    ),
    Mistake(
        'follow: a session that cannot be read now counts as none',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt', 'Holding.Unknown -> return ForkEnd.Unknown', 'Holding.Unknown -> return ForkEnd.SignedOut'),
        ),
        APP.only('SharedRoadmapsKeeperTest.a copy is asked for under its own name by whoever is signed in, and one made under another name counts and is told of'),
        (APP,),
    ),
    Mistake(
        'cover: the way back from Apple is taken for a link',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/outside/Way.kt', 'intent.data?.takeIf { it.path != APPLES_WAY_BACK } ?: return null', 'intent.data ?: return null'),
        ),
        APP.only("WindmillApplicationTest.a link from Apple's page is heard once, whether it starts the activity or finds it there"),
        (APP,),
    ),
    Mistake(
        'sharing: a share whose end is not known is taken for done',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/RoadmapKeeper.kt', '(roadmap.sharing?.link != null) == change.isPublic', 'true'),
        ),
        APP.only('RoadmapKeeperTest.a write whose end is not known is told by what stands afterwards'),
        (APP,),
    ),
    Mistake(
        'sharing: the sheet lies over the page of the address',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/KeptSignIn.kt', 'asks || update.stands || account.isJoining || standing?.isOfSignIn == true', 'asks || update.stands || account.isJoining'),
        ),
        APP.only('RestoreKeyKeeperTest.whoever has begun to sign in goes on, and the key opens the account once they turn back'),
        (APP,),
    ),
    Mistake(
        'sharing: whoever is paused is offered a first sign-in',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt', 'val offer = if (account.person == null) first else SignInOffer.Again', 'val offer = first'),
        ),
        APP.only('WindmillApplicationTest.whoever signs in again to share a roadmap goes on with it where they were'),
        (APP,),
    ),
    Mistake(
        'roadmap-coach: what goes is marked as what changes',
        (
            ('packages/device/crates/android/src/graph.rs', 'ReviewMark::Removed => 3', 'ReviewMark::Removed => 2'),
        ),
        APP.only('RoadmapCoachKeeperTest.the map of a proposal shows what stays, what changes and what goes'),
        (APP,),
    ),
    Mistake(
        'echo-seat: what was found for whoever left is held on to',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', '            known = null\n            arrivedOn = null\n', '            arrivedOn = null\n'),
        ),
        APP.only('EchoKeeperTest.whoever comes back after a sign-out finds no echoes until the service has told of them again'),
        (APP,),
    ),
    Mistake(
        'echo-seat: Talk hears of nobody who left',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt', '        talk.hear(TalkHeard.Woke)\n', ''),
        ),
        APP.only('TalkInAppTest.whoever signs out is heard no more, and nothing more of theirs goes out'),
        (APP,),
    ),
    Mistake(
        'echo-seat: a press that is owed is owed whoever answers',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/talk/JournalTalk.kt', 'isOwed = it == OfferTurn.SignedIn', 'isOwed = true'),
        ),
        APP.only('TalkInAppTest.a press that asked its person in is not owed to them once they gave that up, though they sign in later'),
        (APP,),
    ),
    Mistake(
        'pause: it stays open after its end',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '                record.release()\n', '                record.audioSessionId\n'),
        ),
        APP.only('PhoneMicrophoneTest.other apps are silent while it is open, and have the sound and the microphone again as nobody listens any more'),
        (APP,),
    ),
    Mistake(
        "pause: another recording's silence ends it",
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'it.clientAudioSessionId == record.audioSessionId && it.isClientSilenced', 'it.isClientSilenced'),
        ),
        APP.only('PhoneMicrophoneTest.an app that takes the microphone or the sound ends it, and one that is muted itself or only wants others lower does not'),
        (APP,),
    ),
    Mistake(
        'pause: only a short loss of the sound ends it',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)', 'change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)'),
        ),
        APP.only('PhoneMicrophoneTest.an app that takes the microphone or the sound ends it, and one that is muted itself or only wants others lower does not'),
        (APP,),
    ),
    Mistake(
        'pause: another microphone goes on',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '            if (source.isGone(record.routedDevice?.id)) return MicrophoneEnd.Gone\n', ''),
        ),
        APP.only('PhoneMicrophoneTest.whoever loses the earbuds they spoke into is not heard by the phone'),
        (APP,),
    ),
    Mistake(
        'pause: a second wait begins beside the first',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '            if (showing != null) return\n', ''),
        ),
        APP.only('CoachTurnsTest.an answer is over as soon as the service has ended it, whatever words still wait to be shown'),
        (APP,),
    ),
    Mistake(
        'pause: a wait outlives the turn',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '            showing?.cancel()\n', ''),
        ),
        APP.only('CoachTurnsTest.an answer is over as soon as the service has ended it, whatever words still wait to be shown'),
        (APP,),
    ),
    Mistake(
        'pause: only one wait a turn',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '                showing = null\n', ''),
        ),
        APP.only("CoachTurnsTest.words that come right after others stand in the gym's conversation though nothing follows them, each time"),
        (APP,),
    ),
    Mistake(
        "answers: the answers are nobody's",
        (
            ('packages/device/crates/app/src/ai_answers.rs', 'account: phone.ai_account()?,', 'account: None,'),
        ),
        APP.only('EchoKeeperTest.new echoes come by themselves while something may come of what was written last, and then the phone is still'),
        (APP,),
    ),
    Mistake(
        'answers: the journal asks about Talk',
        (
            ('packages/device/crates/android/src/ai_answers.rs', 'answers.ask(AiUse::OpenJournal)', 'answers.ask(AiUse::PressTalk)'),
        ),
        APP.only('EchoKeeperTest.new echoes come by themselves while something may come of what was written last, and then the phone is still'),
        (APP,),
    ),
    Mistake(
        'answers: the journal never asks',
        (
            ('packages/device/crates/android/src/ai_answers.rs', 'journal_ask: answers.ask(AiUse::OpenJournal).map(AiAskOut::from)', 'journal_ask: None'),
        ),
        APP.only('EchoKeeperTest.nothing is asked before the person has said whether it may be, and then it is at once'),
        (APP,),
    ),
    Mistake(
        'proposals-first: the line stays held after its turn',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '                    carry(turn, shown)\n                } finally {\n                    line.value = Line.Free\n                }', '                    carry(turn, shown)\n                } finally {\n                    shown.placed.complete(Unit)\n                }'),
        ),
        APP.only('CoachTurnsTest.a question goes on without the page that asked it, and a second one waits for its turn'),
        (APP,),
    ),
    Mistake(
        'pause: a call that goes on is not heeded',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (!silence.begin()) return@withContext MicrophoneEnd.Failed', 'silence.begin()'),
        ),
        APP.only('PhoneMicrophoneTest.a call that goes on or a microphone that is off for every app lets nobody be heard'),
        (APP,),
    ),
    Mistake(
        'pause: silence is heard as sound',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (isMuted || silence.isBroken) return MicrophoneEnd.Taken', 'if (silence.isBroken) return MicrophoneEnd.Taken'),
        ),
        APP.only('PhoneMicrophoneTest.an app that takes the microphone or the sound ends it, and one that is muted itself or only wants others lower does not'),
        (APP,),
    ),
    Mistake(
        'pause: a call does not end it',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (isMuted || silence.isBroken) return MicrophoneEnd.Taken', 'if (isMuted) return MicrophoneEnd.Taken'),
        ),
        APP.only('PhoneMicrophoneTest.an app that takes the microphone or the sound ends it, and one that is muted itself or only wants others lower does not'),
        (APP,),
    ),
    Mistake(
        'pause: a microphone that breaks is asked for ever',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'if (read < 0) return null', 'if (read < -100) return null'),
        ),
        APP.only('PhoneMicrophoneTest.each tenth of a second is given whole and in its order, until the microphone breaks'),
        (APP,),
    ),
    Mistake(
        'pause: only a lasting loss of the sound ends it',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)', 'change == AudioManager.AUDIOFOCUS_LOSS)'),
        ),
        APP.only('PhoneMicrophoneTest.an app that takes the microphone or the sound ends it, and one that is muted itself or only wants others lower does not'),
        (APP,),
    ),
    Mistake(
        'pause: nobody shows the words that wait',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '                act { turn.showText() }\n', ''),
        ),
        APP.only("CoachTurnsTest.words that come right after others stand in the gym's conversation though nothing follows them, each time"),
        (APP,),
    ),
    Mistake(
        'pause: nobody waits',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', '            showing = launch {\n                delay(left.toLong())\n                showing = null\n                act { turn.showText() }\n            }\n', ''),
        ),
        APP.only("CoachTurnsTest.words that come right after others stand in the gym's conversation though nothing follows them, each time"),
        (APP,),
    ),
    Mistake(
        'pause: the wait takes twenty times as long',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', 'delay(left.toLong())', 'delay(left.toLong() * 20)'),
        ),
        APP.only("CoachTurnsTest.words that come right after others stand in the gym's conversation though nothing follows them, each time"),
        (APP,),
    ),
    Mistake(
        'echo-seat: what is awaited is looked up for anybody',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/EchoKeeper.kt', 'words?.leftTo(account)?.let { lookFor', 'words?.let { lookFor'),
        ),
        APP.only('EchoKeeperTest'),
        (APP,),
        harmless="whatever is awaited is made the next person's, or let go of, before the first look is due",
    ),
    Mistake(
        'pause: other apps hear along',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', '.setPrivacySensitive(true)', '.setPrivacySensitive(false)'),
        ),
        APP.only('PhoneMicrophoneTest'),
        (APP,),
        harmless='only a phone shows it, and the first real one is looked at for it (android.md, 11.3)',
    ),
    Mistake(
        'pause: it hears as in a call',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'setAudioSource(AudioSource.VOICE_RECOGNITION)', 'setAudioSource(AudioSource.VOICE_COMMUNICATION)'),
        ),
        APP.only('PhoneMicrophoneTest'),
        (APP,),
        harmless='only a phone shows it, and the first real one is looked at for it (android.md, 11.3)',
    ),
    Mistake(
        'pause: only old earbuds are looked for',
        (
            ('apps/android/system/src/main/kotlin/works/windmill/system/PhoneMicrophone.kt', 'it.type == AudioDeviceInfo.TYPE_BLE_HEADSET || ', ''),
        ),
        APP.only('PhoneMicrophoneTest'),
        (APP,),
        harmless='only a phone shows it, and the first real one is looked at for it (android.md, 11.3)',
    ),
    Mistake(
        'pause: the wait is over at once',
        (
            ('apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt', 'delay(left.toLong())', 'delay(1)'),
        ),
        APP.only('CoachTurnsTest'),
        (APP,),
        harmless='it asks again until the second is over, and the words stand there at the same moment',
    ),
]
