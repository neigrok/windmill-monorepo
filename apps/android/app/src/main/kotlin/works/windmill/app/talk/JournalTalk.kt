package works.windmill.app.talk

import android.os.SystemClock
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import works.windmill.app.JournalKeeper
import works.windmill.app.account.OfferTurn
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.Whose
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.core.AccountProgress
import works.windmill.core.AiAsk
import works.windmill.core.AiUse
import works.windmill.core.AppEvent
import works.windmill.core.TalkBandStep
import works.windmill.core.TalkHeard
import works.windmill.journal.talk.Talk
import works.windmill.journal.talk.TalkDoor
import works.windmill.shell.SignInOffer

// Talk as the journal's room has it. What a hand does is told in its order, and a press only once the page is today's and all that was typed on it is kept. Its scope runs on the main thread.
@Stable
class JournalTalk(
    private val keeper: TalkKeeper,
    private val journal: JournalKeeper,
    private val signIn: SignInKeeper,
    private val aiAnswers: AiAnswersKeeper,
    private val openStore: () -> Boolean,
    private val openSettings: () -> Unit,
    private val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
) : Talk {
    private val acts = Channel<suspend () -> Unit>(Channel.UNLIMITED)

    override var shown by mutableStateOf(keeper.shown.value)
        private set

    override val feels = keeper.feels
    val question = keeper.question

    override var isAsking by mutableStateOf(false)
        private set

    // The question that has to be answered before Talk is on. The next press takes.
    var ask by mutableStateOf<AiAsk?>(null)
        private set

    // A press found nobody signed in, and its person has signed in since. It goes on once the account rests and has said whether Talk is on.
    private var isOwed by mutableStateOf(false)
    override val goesOn: Boolean
        get() {
            val account = signIn.account

            return isOwed && account.whose is Whose.Persons && account.progress == AccountProgress.Rests && !aiAnswers.isReading
        }

    // A press waits until what was typed is kept. The last one alone is made then, and none whose person has left the app since.
    private var lastPress = 0

    init {
        scope.launch { keeper.shown.collect { shown = it } }
        scope.launch { for (act in acts) act() }
    }

    override fun now() = SystemClock.elapsedRealtime().toULong()

    override fun press() {
        isOwed = false
        lastPress += 1
        val press = lastPress
        acts.trySend {
            val writing = journal.open?.writing
            if (writing?.handsOver() == true && press == lastPress) {
                if (writing.given.day != journal.today()) journal.comeToToday()
                keeper.press()
            }
        }
    }

    override fun held() = tellKeeper(TalkHeard.Held)

    override fun locked() = tellKeeper(TalkHeard.Locked)

    override fun end() {
        isOwed = false
        tellKeeper(TalkHeard.Ended)
    }

    override fun dismiss() = tellKeeper(TalkHeard.Dismissed)

    // The app is no longer before its person, which nothing that waits here holds up. No press outlives it, so the microphone does not open behind them, nor by itself once they are back.
    fun leaveFront() {
        isOwed = false
        lastPress += 1
        keeper.hear(TalkHeard.LeftFront)
    }

    fun arrive() = tellKeeper(TalkHeard.RoomOpened)

    override fun open(door: TalkDoor) {
        when (door) {
            TalkDoor.SignIn -> {
                val offer = when (signIn.account.whose) {
                    is Whose.Persons -> SignInOffer.Again
                    Whose.Phones, null -> SignInOffer.Talk
                }
                signIn.offer(offer) { isOwed = it == OfferTurn.SignedIn }
            }
            TalkDoor.TurnOn -> scope.launch { ask = aiAnswers.ask(AiUse.PRESS_TALK) }
            TalkDoor.Update -> {
                tell(AppEvent.JournalTalkBand(TalkBandStep.UPDATE))
                signIn.update.getUpdate(openStore)
            }
            TalkDoor.Settings -> {
                tell(AppEvent.JournalTalkBand(TalkBandStep.SETTINGS))
                openSettings()
            }
        }
    }

    fun answered() {
        ask = null
    }

    // Whether the system is to be asked for the microphone, by whoever hears it here first.
    fun takeQuestion(): Boolean {
        if (!keeper.takeQuestion()) return false

        isAsking = true
        return true
    }

    fun answerMicrophone(isAllowed: Boolean) {
        isAsking = false
        tellKeeper(TalkHeard.MicrophoneAnswered(isAllowed))
    }

    private fun tellKeeper(heard: TalkHeard) {
        acts.trySend { keeper.hear(heard) }
    }
}
