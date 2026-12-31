package works.windmill.journal.talk

import kotlinx.coroutines.flow.Flow
import works.windmill.core.TalkFeel
import works.windmill.core.TalkPhase
import works.windmill.core.TalkShown

// Talk as the app runs it, for tonight's page.
interface Talk {
    val shown: TalkShown

    // What a hand is to feel, each once.
    val feels: Flow<TalkFeel>

    // The system asks its person for the microphone now, over the page.
    val isAsking: Boolean

    // A press that led away from the page may be made now, and goes on as soon as nothing stands over the page.
    val goesOn: Boolean

    // By the clock that `shown` counts in.
    fun now(): ULong

    fun press()

    fun held()

    fun locked()

    fun end()

    // The answer to a press has been read, or its person goes on without it.
    fun dismiss()

    fun open(door: TalkDoor)
}

// Where an answer leads.
enum class TalkDoor { SignIn, TurnOn, Update, Settings }

// How far a take has come, for whoever draws it. A press that is looked into is one that opens.
enum class TalkStage { Rests, Opens, Listens, Bridges, Ends }

internal val TalkShown.stage: TalkStage
    get() = when (phase) {
        TalkPhase.CONNECTING -> if (listening == null) TalkStage.Opens else TalkStage.Listens
        TalkPhase.LISTENING -> TalkStage.Listens
        TalkPhase.BRIDGING -> TalkStage.Bridges
        TalkPhase.ENDING -> TalkStage.Ends
        TalkPhase.ENDED, TalkPhase.RECOVERING, TalkPhase.RECOVERED, null -> if (isChecking) TalkStage.Opens else TalkStage.Rests
    }
