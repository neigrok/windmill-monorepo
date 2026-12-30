package works.windmill.journal.talk

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.flow.MutableSharedFlow
import works.windmill.core.SpokenPage
import works.windmill.core.SpokenRange
import works.windmill.core.TalkAnswer
import works.windmill.core.TalkFeel
import works.windmill.core.TalkListening
import works.windmill.core.TalkPhase
import works.windmill.core.TalkSentence
import works.windmill.core.TalkShown

// Talk that shows what a test has it show, and keeps what the room did.
class PlayedTalk : Talk {
    override var shown by mutableStateOf(shown())
    override val feels = MutableSharedFlow<TalkFeel>()
    override var isAsking = false
    override var goesOn by mutableStateOf(false)
    val acts = mutableListOf<String>()
    var time = 0UL

    override fun now() = time

    override fun press() {
        goesOn = false
        acts += "press"
    }

    override fun held() {
        acts += "held"
    }

    override fun locked() {
        acts += "locked"
    }

    override fun end() {
        acts += "end"
    }

    override fun dismiss() {
        acts += "dismiss"
        shown = shown.copy(answer = null)
    }

    override fun open(door: TalkDoor) {
        acts += "open $door"
    }

    // The microphone is open, and `unsettled` ends the page.
    fun listens(words: String, unsettled: String = "", loudness: Int = 50, sound: Int = 1) {
        val whole = words + unsettled
        val mayChange = SpokenRange(words.length.toUInt(), whole.length.toUInt())
        val page = SpokenPage(whole, saved = words, listOf(mayChange), passage = null)
        val listening = TalkListening(0UL, 540_000UL, 600_000UL, loudness.toUByte(), sound.toULong())

        shown = shown(TalkPhase.LISTENING, listening, page)
    }

    fun added(typed: String, whole: String) {
        val passage = SpokenRange(typed.length.toUInt() + 2U, whole.length.toUInt())

        shown = shown(TalkPhase.ENDED, page = SpokenPage(whole, whole, emptyList(), passage), answer = TalkAnswer.Added)
    }

    fun says(sentence: TalkSentence) {
        shown = shown(answer = TalkAnswer.Says(sentence, isLit = false))
    }

    companion object {
        fun shown(phase: TalkPhase? = null, listening: TalkListening? = null, page: SpokenPage? = null, answer: TalkAnswer? = null) =
            TalkShown(phase, isChecking = false, listening, page, answer)
    }
}
