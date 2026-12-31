package works.windmill.coach

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import works.windmill.coach.field.CoachField
import works.windmill.coach.field.FieldActs
import works.windmill.coach.field.FootColumn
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

// The field of the conversation in sight, with what stands in its way over it. A Windmill without Coach has none.
@Composable
fun <P : AnswerPart> CoachFoot(
    place: TalkPlace<P>,
    talk: Read<Conversation<P>>?,
    over: (@Composable (OverField) -> Unit)? = null,
) {
    if (place.calls.stands == CoachStands.Absent) return

    val field = place.field ?: return
    key(field) { FootOf(field, talk?.told?.newestAnswer?.standing, place, over) }
}

@Composable
private fun FootOf(
    field: FieldKey,
    newest: Standing?,
    place: TalkPlace<*>,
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

    LaunchedEffect(place.talks, question) { question.readWhereKept() }
    LaunchedEffect(conversation, calls.isSignedIn) { calls.onOpen?.invoke() }

    val interactions = remember { MutableInteractionSource() }
    val isTyping by interactions.collectIsFocusedAsState()
    val tooLongBy = remember(question.words.text) { work.tooLongBy(question) }

    val isAnswering = newest?.isUnderWay == true
    val isFree = !isAnswering && calls.awaited == null && calls.stands == CoachStands.Open
    val isOpen = question.stands == TypedQuestion.Stands.Here
    val isReady = isOpen && !question.isEmpty && question.photo !is TypedPhoto.Preparing
    val focus = remember { FocusRequester() }
    val send = calls.onSend?.let { sent -> { work.send(field, conversation, sent) } }
    val maySend = isReady && tooLongBy == 0 && isFree
    val ask = { words: String ->
        question.words.setTextAndPlaceCursorAtEnd(words)
        if (isFree) send?.invoke()
    }

    val wantsKeyboard = isOpen && place.open.purpose == Purpose.Write
    LaunchedEffect(wantsKeyboard) {
        if (!wantsKeyboard) return@LaunchedEffect

        place.pages.turn { copy(purpose = null) }
        focus.requestFocus()
    }

    LaunchedEffect(isOpen && place.open.brought != null) {
        val brought = place.open.brought
        if (!isOpen || brought == null) return@LaunchedEffect

        val isAsked = brought.areAsked && question.isEmpty
        place.pages.turn { copy(brought = null, purpose = Purpose.Write.takeUnless { isAsked }) }
        if (isAsked) ask(brought.words) else question.putAbove(brought.words)
    }

    // As a question leaves its field nothing stands over it, and its own conversation shows its answer.
    val isLeaving = question.stands == TypedQuestion.Stands.Leaving || work.outcome is TalkWork.Outcome.Begun
    val awaitedIn = calls.awaited?.conversation?.takeIf { it != conversation && !isLeaving }
    val choose = { source: PhotoSource -> place.sources.open(source, field) }

    FootColumn(
        offered = { if (calls.stands == CoachStands.Open && question.isEmpty) over?.invoke(OverField(isTyping, choose, ask)) },
        told = {
            val acts = NoticeActs(onChat = awaitedIn?.let { chat -> { place.pages.show(chat) } }, onSend = send.takeIf { maySend })
            fieldNotice(question, tooLongBy, work.questionBytes, calls, acts, place.words, place.dates)?.let { NoticeCard(it) }
        },
        field = {
            CoachField(
                question,
                place.words.hint,
                place.sources.all,
                FieldActs(
                    isAnsweringHere = newest is Standing.Working,
                    isStopping = calls.awaited?.isStopping == true,
                    maySend,
                    choose,
                    onEnlarge = { photo -> place.pages.turn { copy(photo = photo) } },
                    send,
                    calls.onStop,
                ),
                interactions,
                focus,
            )
        },
        Modifier.fillMaxWidth().navigationBarsPadding().padding(start = Space.side, end = Space.side, bottom = Space.close),
    )
}

// None where it cannot be read, or where a question waits for one.
val <P : AnswerPart> Conversation<P>.newestAnswer: Message.Answer<P>?
    get() = window(maxOf(0, count - 1), minOf(1, count))?.lastOrNull() as? Message.Answer
