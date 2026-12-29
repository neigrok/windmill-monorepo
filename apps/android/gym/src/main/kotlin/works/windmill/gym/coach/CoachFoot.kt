package works.windmill.gym.coach

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import works.windmill.design.theme.Space
import works.windmill.gym.coach.field.CoachField
import works.windmill.gym.coach.field.FieldActs
import works.windmill.gym.coach.field.FirstSteps
import works.windmill.gym.coach.field.NoticeCard
import works.windmill.gym.coach.field.PhotoSource
import works.windmill.gym.coach.field.TypedPhoto
import works.windmill.gym.coach.field.TypedQuestion
import works.windmill.gym.coach.field.fieldNotice

// The field of the conversation in sight, with what stands in its way over it. A Windmill without Coach has none.
@Composable
internal fun CoachFoot(place: CoachPlace, talk: Read<Conversation>?) {
    if (place.coach.calls.stands == CoachStands.Absent) return

    val id = place.open.conversation
    key(id) { FootOf(id, talk?.told?.newestAnswer?.standing, place) }
}

@Composable
private fun FootOf(conversation: String?, newest: Standing?, place: CoachPlace) {
    val calls = place.coach.calls
    val work = place.coach.work
    val begun by produceState(work.begunQuestion(conversation)) {
        val question = work.question(conversation)
        value = question
        question.keepAsTyped()
    }
    val question = begun ?: return

    val interactions = remember { MutableInteractionSource() }
    val isTyping by interactions.collectIsFocusedAsState()
    val tooLongBy = remember(question.words.text) { work.tooLongBy(question) }

    val isAnswering = when (newest) {
        is Standing.Working, Standing.WorkingElsewhere -> true
        Standing.Whole, Standing.CutShort, Standing.Declined, Standing.Failed, Standing.Stopped, Standing.Interrupted, null -> false
    }
    val isReady = question.stands == TypedQuestion.Stands.Here && !question.isEmpty && question.photo !is TypedPhoto.Preparing
    val choose = { source: PhotoSource -> place.sources.open(source, conversation) }

    Column(
        Modifier.fillMaxWidth().navigationBarsPadding().padding(start = Space.side, end = Space.side, bottom = Space.close),
        Arrangement.spacedBy(Space.close),
    ) {
        if (place.greets && calls.stands == CoachStands.Open && !isTyping && question.isEmpty) {
            FirstSteps(onScreenshot = { choose(PhotoSource.Library) }, place.onBuildOwn)
        }

        fieldNotice(question, tooLongBy, work.questionBytes, calls, place.dates, place.numbers)?.let { NoticeCard(it) }

        CoachField(
            question,
            place.sources.all,
            FieldActs(
                isAnsweringHere = newest is Standing.Working,
                maySend = isReady && tooLongBy == 0 && !isAnswering && calls.stands == CoachStands.Open,
                onPhoto = choose,
                onSend = calls.onSend?.let { send -> { question.send { send(conversation) } } },
                onStop = calls.onStop,
            ),
            interactions,
        )
    }
}

// None where it cannot be read, or where a question waits for one.
private val Conversation.newestAnswer: Message.Answer?
    get() = window(maxOf(0, count - 1), minOf(1, count))?.lastOrNull() as? Message.Answer
