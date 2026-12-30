package works.windmill.gym.coach

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.design.theme.Space
import works.windmill.gym.coach.field.CoachField
import works.windmill.gym.coach.field.FieldActs
import works.windmill.gym.coach.field.NoticeActs
import works.windmill.gym.coach.field.NoticeCard
import works.windmill.gym.coach.field.PhotoSource
import works.windmill.gym.coach.field.TypedPhoto
import works.windmill.gym.coach.field.TypedQuestion
import works.windmill.gym.coach.field.fieldNotice

// The field of the conversation in sight, with what stands in its way over it. A Windmill without Coach has none.
// `begin` is how one begins, right over the field, for as long as nothing is typed.
@Composable
fun <P : AnswerPart> CoachFoot(
    place: TalkPlace<P>,
    talk: Read<Conversation<P>>?,
    begin: (@Composable (onPhoto: (PhotoSource) -> Unit) -> Unit)? = null,
) {
    if (place.calls.stands == CoachStands.Absent) return

    val id = place.open.conversation
    key(id) { FootOf(id, talk?.told?.newestAnswer?.standing, place, begin) }
}

@Composable
private fun FootOf(
    conversation: String?,
    newest: Standing?,
    place: TalkPlace<*>,
    begin: (@Composable (onPhoto: (PhotoSource) -> Unit) -> Unit)?,
) {
    val calls = place.calls
    val work = place.work
    val begun by produceState(work.begunQuestion(conversation)) {
        val question = work.question(conversation)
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
    val send = calls.onSend?.let { sent -> { work.send(conversation, sent) } }
    val maySend = isReady && tooLongBy == 0 && isFree

    // As a question leaves its field nothing stands over it, and its own conversation shows its answer.
    val isLeaving = question.stands == TypedQuestion.Stands.Leaving || work.outcome is TalkWork.Outcome.Begun
    val awaitedIn = calls.awaited?.conversation?.takeIf { it != conversation && !isLeaving }
    val choose = { source: PhotoSource -> place.sources.open(source, conversation) }

    Column(
        Modifier.fillMaxWidth().navigationBarsPadding().padding(start = Space.side, end = Space.side, bottom = Space.close),
        Arrangement.spacedBy(Space.close),
    ) {
        if (calls.stands == CoachStands.Open && !isTyping && question.isEmpty) begin?.invoke(choose)

        val acts = NoticeActs(onChat = awaitedIn?.let { chat -> { place.pages.turn { OpenTalk(chat) } } }, onSend = send.takeIf { maySend })
        fieldNotice(question, tooLongBy, work.questionBytes, calls, acts, place.words, place.dates)?.let { NoticeCard(it) }

        CoachField(
            question,
            stringResource(place.words.hint),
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
        )
    }
}

// None where it cannot be read, or where a question waits for one.
internal val <P : AnswerPart> Conversation<P>.newestAnswer: Message.Answer<P>?
    get() = window(maxOf(0, count - 1), minOf(1, count))?.lastOrNull() as? Message.Answer
