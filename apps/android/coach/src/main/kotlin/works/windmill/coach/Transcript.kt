package works.windmill.coach

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.time.Duration
import java.time.Instant
import works.windmill.coach.answer.AnswerBlock
import works.windmill.coach.answer.Arrival
import works.windmill.coach.answer.GrowingAnswer
import works.windmill.coach.answer.firstArrived
import works.windmill.design.theme.Space

// After so long a silence the next question says when it was asked.
private val Silence = Duration.ofHours(1)

// What stands in a conversation, from its top down. An answer is one of these for each of its blocks, so that a long one
// is drawn only where it is seen.
internal sealed interface TalkItem<out P : AnswerPart> {
    val key: String

    data class Stamp(val question: String, val at: Instant) : TalkItem<Nothing> {
        override val key get() = "stamp $question"
    }

    data class Photo(val question: String, val picture: String) : TalkItem<Nothing> {
        override val key get() = "photo $picture of $question"
    }

    data class Asked(val question: Message.Question) : TalkItem<Nothing> {
        override val key get() = "question ${question.id}"
    }

    // `arrival` is none for words that nobody saw arrive.
    data class Written(
        val answer: Message.Answer<*>,
        val at: Int,
        val block: AnswerBlock,
        val isLast: Boolean,
        val arrival: Arrival?,
    ) : TalkItem<Nothing> {
        override val key get() = "answer ${answer.id} $at"
    }

    // The whole answer at once, as long as its words can be selected.
    data class Selectable(val answer: Message.Answer<*>, val blocks: List<AnswerBlock>) : TalkItem<Nothing> {
        override val key get() = "selectable ${answer.id}"
    }

    // Where the answer stands, unless it is whole.
    data class Stands(val answer: Message.Answer<*>) : TalkItem<Nothing> {
        override val key get() = "standing ${answer.id}"
    }

    // What one can do with it, and what it read.
    data class Foot(val answer: Message.Answer<*>) : TalkItem<Nothing> {
        override val key get() = "foot ${answer.id}"
    }

    data class NeedsAccount(val answer: String) : TalkItem<Nothing> {
        override val key get() = "account $answer"
    }

    // What only the product of the conversation has there.
    data class Part<out P : AnswerPart>(val answer: String, val part: P) : TalkItem<P> {
        override val key get() = "${part.key} of $answer"
    }
}

// Reads a conversation into what is drawn of it. It knows what it drew before, so an answer that grows is read on from
// there, and what is new in it is told from what was in sight.
internal class Transcript {
    private class Seen(val text: String, val blocks: List<AnswerBlock>, val arrivals: List<Arrival?>)

    private val answers = mutableMapOf<String, GrowingAnswer>()
    private val seen = mutableMapOf<String, Seen>()

    // The last `size` messages, or none where one of them cannot be read.
    fun <P : AnswerPart> items(conversation: Conversation<P>, size: Int, selecting: String?, canSignIn: Boolean): List<TalkItem<P>>? {
        val first = maxOf(0, conversation.count - size)
        val messages = conversation.window(first, conversation.count - first) ?: return null
        val earlier = if (first == 0) emptyList() else conversation.window(maxOf(0, first - 2), minOf(2, first)) ?: return null
        var askedBefore = earlier.filterIsInstance<Message.Question>().lastOrNull()?.at

        return messages.flatMapIndexed { at, message ->
            when (message) {
                is Message.Question -> asked(message, askedBefore).also { askedBefore = message.at ?: askedBefore }
                is Message.Answer -> answered(message, message.id == selecting, canSignIn && at == messages.lastIndex)
            }
        }
    }

    private fun asked(question: Message.Question, before: Instant?): List<TalkItem<Nothing>> {
        val stamp = question.at?.let { at ->
            val isAfterSilence = before == null || Duration.between(before, at) >= Silence
            TalkItem.Stamp(question.id, at).takeIf { isAfterSilence }
        }
        val words = TalkItem.Asked(question).takeIf { question.text.isNotBlank() }

        return listOfNotNull(stamp) + question.pictures.map { TalkItem.Photo(question.id, it) } + listOfNotNull(words)
    }

    private fun <P : AnswerPart> answered(answer: Message.Answer<P>, isSelected: Boolean, offersAccount: Boolean): List<TalkItem<P>> {
        val isUnderWay = answer.standing.isUnderWay
        val read = read(answer, isUnderWay)

        val words = if (isSelected && !isUnderWay && read.blocks.isNotEmpty()) {
            listOf(TalkItem.Selectable(answer, read.blocks))
        } else {
            read.blocks.mapIndexed { at, block ->
                TalkItem.Written(answer, at, block, isLast = at == read.blocks.lastIndex, read.arrivals[at])
            }
        }

        val stands = TalkItem.Stands(answer).takeIf { answer.standing != Standing.Whole }
        val foot = TalkItem.Foot(answer).takeIf { !isUnderWay && (answer.text.isNotBlank() || answer.read != null) }
        val account = TalkItem.NeedsAccount(answer.id).takeIf { offersAccount && !isUnderWay && answer.needsAccount }

        return words + listOfNotNull(stands, foot, account) + answer.parts.map { TalkItem.Part(answer.id, it) }
    }

    private fun read(answer: Message.Answer<*>, isUnderWay: Boolean): Seen {
        val before = seen[answer.id]
        val blocks = answers.getOrPut(answer.id, ::GrowingAnswer).blocks(answer.text, isUnderWay)

        val arrivals = when {
            before == null -> blocks.map { null }
            before.text == answer.text && before.blocks == blocks -> before.arrivals
            else -> blocks.mapIndexed { at, block ->
                firstArrived(before.blocks.getOrNull(at), block)?.let(::Arrival) ?: before.arrivals.getOrNull(at)
            }
        }
        return Seen(answer.text, blocks, arrivals).also { seen[answer.id] = it }
    }
}

// The item where whoever opens a conversation begins to read: the first words of its newest answer, or the end while those
// are still written or there are none.
internal fun List<TalkItem<*>>.readFrom(newest: Message.Answer<*>?): Int {
    val begins = indexOfFirst { it is TalkItem.Written && it.answer.id == newest?.id && !it.answer.standing.isUnderWay }

    return if (begins >= 0) begins else lastIndex
}

// How far a part stands under the one before it.
internal fun TalkItem<*>.gap(before: TalkItem<*>?): Dp = when (this) {
    is TalkItem.Stamp -> if (before == null) 0.dp else Space.group
    is TalkItem.Photo, is TalkItem.Asked -> when (before) {
        null -> 0.dp
        is TalkItem.Stamp, is TalkItem.Photo -> Space.close
        is TalkItem.Asked,
        is TalkItem.Written,
        is TalkItem.Selectable,
        is TalkItem.Stands,
        is TalkItem.Foot,
        is TalkItem.NeedsAccount,
        is TalkItem.Part,
        -> Space.side
    }
    is TalkItem.Written -> if (before is TalkItem.Written) block.gap(before.block) else Space.side
    is TalkItem.Selectable -> Space.side
    is TalkItem.Stands -> if (before is TalkItem.Written || before is TalkItem.Selectable) Space.line else Space.side
    is TalkItem.Foot -> 0.dp
    is TalkItem.NeedsAccount -> Space.close
    is TalkItem.Part -> if (part.isCard && before is TalkItem.Part && before.part.isCard) Space.line else Space.close
}

// Of one block under another in the same answer.
internal fun AnswerBlock.gap(before: AnswerBlock): Dp = when {
    before is AnswerBlock.Heading -> Space.hair
    before is AnswerBlock.Item && this is AnswerBlock.Item -> Space.close
    else -> Space.line
}
