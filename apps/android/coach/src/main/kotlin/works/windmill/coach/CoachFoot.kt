package works.windmill.coach

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.res.stringResource
import works.windmill.coach.field.CoachField
import works.windmill.coach.field.FieldActs
import works.windmill.coach.field.NoticeActs
import works.windmill.coach.field.NoticeCard
import works.windmill.coach.field.PhotoSource
import works.windmill.coach.field.TypedPhoto
import works.windmill.coach.field.TypedQuestion
import works.windmill.coach.field.fieldNotice
import works.windmill.design.theme.Space

// What a product offers right over a field in which nothing is typed yet, and what it can do there.
class OverField(
    val isTyping: Boolean,
    val onPhoto: (PhotoSource) -> Unit,
    // Asks these words as if they were typed. Where they cannot be sent now they wait in the field.
    val onAsk: (String) -> Unit,
)

// The field of the conversation in sight, with what stands in its way over it. A Windmill without Coach has none. The keyboard
// comes with it once where the person came to write.
@Composable
fun <P : AnswerPart> CoachFoot(
    place: TalkPlace<P>,
    talk: Read<Conversation<P>>?,
    isAsking: Boolean = false,
    over: (@Composable (OverField) -> Unit)? = null,
) {
    if (place.calls.stands == CoachStands.Absent) return

    val field = place.field ?: return
    key(field) { FootOf(field, talk?.told?.newestAnswer?.standing, place, isAsking, over) }
}

@Composable
private fun FootOf(
    field: FieldKey,
    newest: Standing?,
    place: TalkPlace<*>,
    isAsking: Boolean,
    over: (@Composable (OverField) -> Unit)?,
) {
    val conversation = place.open.conversation
    val calls = place.calls
    val work = place.work
    val begun by produceState(work.begunQuestion(field)) {
        val question = work.question(field)
        value = question
        question.keepAsTyped()
    }
    val question = begun ?: return

    LaunchedEffect(place.talks, question) { question.readWhereEmpty() }

    val interactions = remember { MutableInteractionSource() }
    val isTyping by interactions.collectIsFocusedAsState()
    val tooLongBy = remember(question.words.text) { work.tooLongBy(question) }

    val isAnswering = newest?.isUnderWay == true
    val isFree = !isAnswering && calls.awaited == null && calls.stands == CoachStands.Open
    val isReady = question.stands == TypedQuestion.Stands.Here && !question.isEmpty && question.photo !is TypedPhoto.Preparing
    val isOpen = question.stands == TypedQuestion.Stands.Here && newest !is Standing.Working
    val focus = rememberFocus(isOpen && isAsking, isAsking)
    val send = calls.onSend?.let { sent -> { work.send(field, conversation, sent) } }
    val maySend = isReady && tooLongBy == 0 && isFree

    // As a question leaves its field nothing stands over it, and its own conversation shows its answer.
    val isLeaving = question.stands == TypedQuestion.Stands.Leaving || work.outcome is TalkWork.Outcome.Begun
    val awaitedIn = calls.awaited?.conversation?.takeIf { it != conversation && !isLeaving }
    val choose = { source: PhotoSource -> place.sources.open(source, field) }
    val ask = { words: String ->
        question.words.setTextAndPlaceCursorAtEnd(words)
        if (isFree) send?.invoke()
    }

    Column(
        Modifier.fillMaxWidth().navigationBarsPadding().padding(start = Space.side, end = Space.side, bottom = Space.close),
        Arrangement.spacedBy(Space.close),
    ) {
        if (calls.stands == CoachStands.Open && question.isEmpty) over?.invoke(OverField(isTyping, choose, ask))

        val acts = NoticeActs(onChat = awaitedIn?.let { chat -> { place.pages.show(chat) } }, onSend = send.takeIf { maySend })
        fieldNotice(question, tooLongBy, work.questionBytes, calls, acts, place.words, place.dates)?.let { NoticeCard(it) }

        CoachField(
            question,
            place.words.hint,
            place.sources.all,
            FieldActs(
                isAnsweringHere = newest is Standing.Working,
                isStopping = calls.awaited?.isStopping == true,
                maySend,
                choose,
                send,
                calls.onStop,
            ),
            interactions,
            focus,
        )
    }
}

// Where the keyboard goes, which comes by itself once, as soon as something can be typed.
@Composable
private fun rememberFocus(mayType: Boolean, isAsking: Boolean): FocusRequester {
    val focus = remember { FocusRequester() }
    var isTaken by rememberSaveable(isAsking) { mutableStateOf(false) }

    LaunchedEffect(mayType) {
        if (!mayType || isTaken) return@LaunchedEffect

        isTaken = true
        focus.requestFocus()
    }
    return focus
}

// None where it cannot be read, or where a question waits for one.
val <P : AnswerPart> Conversation<P>.newestAnswer: Message.Answer<P>?
    get() = window(maxOf(0, count - 1), minOf(1, count))?.lastOrNull() as? Message.Answer
