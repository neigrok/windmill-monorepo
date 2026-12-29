package works.windmill.gym.coach

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.time.Duration
import java.time.Instant
import works.windmill.design.theme.Space
import works.windmill.gym.coach.answer.AnswerBlock
import works.windmill.gym.coach.answer.Arrival
import works.windmill.gym.coach.answer.GrowingAnswer
import works.windmill.gym.coach.answer.firstArrived

// After so long a silence the next question says when it was asked.
private val Silence = Duration.ofHours(1)

// What stands in a conversation, from its top down. An answer is one of these for each of its blocks, so that a long one
// is drawn only where it is seen.
internal sealed interface TalkItem {
    val key: String

    data class Stamp(val question: String, val at: Instant) : TalkItem {
        override val key get() = "stamp $question"
    }

    data class Photo(val question: String, val picture: String) : TalkItem {
        override val key get() = "photo $picture of $question"
    }

    data class Asked(val question: Message.Question) : TalkItem {
        override val key get() = "question ${question.id}"
    }

    // `arrival` is none for words that nobody saw arrive.
    data class Written(
        val answer: Message.Answer,
        val at: Int,
        val block: AnswerBlock,
        val isLast: Boolean,
        val arrival: Arrival?,
    ) : TalkItem {
        override val key get() = "answer ${answer.id} $at"
    }

    // The whole answer at once, as long as its words can be selected.
    data class Selectable(val answer: Message.Answer, val blocks: List<AnswerBlock>) : TalkItem {
        override val key get() = "selectable ${answer.id}"
    }

    // Where the answer stands, unless it is whole.
    data class Stands(val answer: Message.Answer) : TalkItem {
        override val key get() = "standing ${answer.id}"
    }

    // What one can do with it, and what it read.
    data class Foot(val answer: Message.Answer) : TalkItem {
        override val key get() = "foot ${answer.id}"
    }

    data class NeedsAccount(val answer: String) : TalkItem {
        override val key get() = "account $answer"
    }

    data class Routines(val answer: String, val made: List<Made.OfRoutine>) : TalkItem {
        override val key get() = "routines $answer"
    }

    // They lie on this phone alone until there is an account.
    data class OnlyHere(val answer: String) : TalkItem {
        override val key get() = "only here $answer"
    }

    data class SavedNote(val answer: String, val note: Note) : TalkItem {
        override val key get() = "note ${note.id} of $answer"
    }

    data class MadeMovement(val answer: String, val made: Made.OfMovement) : TalkItem {
        override val key get() = "movement ${made.movement.id} of $answer"
    }

    data class Proposed(val answer: String, val proposal: Proposal) : TalkItem {
        override val key get() = "proposal ${proposal.id} of $answer"
    }

    // So many proposals of this answer are gone.
    data class GoneProposals(val answer: String, val count: Int) : TalkItem {
        override val key get() = "gone proposals of $answer"
    }
}

// Reads a conversation into what is drawn of it. It knows what it drew before, so an answer that grows is read on from
// there, and what is new in it is told from what was in sight.
internal class Transcript {
    private class Seen(val text: String, val blocks: List<AnswerBlock>, val arrivals: List<Arrival?>)

    private val answers = mutableMapOf<String, GrowingAnswer>()
    private val seen = mutableMapOf<String, Seen>()

    // The last `size` messages, or none where one of them cannot be read.
    fun items(conversation: Conversation, size: Int, selecting: String?, canSignIn: Boolean, canKeep: Boolean = false): List<TalkItem>? {
        val first = maxOf(0, conversation.count - size)
        val messages = conversation.window(first, conversation.count - first) ?: return null
        val earlier = if (first == 0) emptyList() else conversation.window(maxOf(0, first - 2), minOf(2, first)) ?: return null
        var askedBefore = earlier.filterIsInstance<Message.Question>().lastOrNull()?.at

        val last = messages.lastOrNull() as? Message.Answer
        val onlyHere = last?.takeIf { canKeep && it.made.any { made -> made is Made.OfRoutine } }?.let { TalkItem.OnlyHere(it.id) }

        return messages.flatMapIndexed { at, message ->
            when (message) {
                is Message.Question -> asked(message, askedBefore).also { askedBefore = message.at }
                is Message.Answer -> answered(message, message.id == selecting, canSignIn && at == messages.lastIndex)
            }
        } + listOfNotNull(onlyHere)
    }

    private fun asked(question: Message.Question, before: Instant?): List<TalkItem> {
        val isAfterSilence = before == null || Duration.between(before, question.at) >= Silence
        val stamp = TalkItem.Stamp(question.id, question.at).takeIf { isAfterSilence }
        val words = TalkItem.Asked(question).takeIf { question.text.isNotBlank() }

        return listOfNotNull(stamp) + question.pictures.map { TalkItem.Photo(question.id, it) } + listOfNotNull(words)
    }

    private fun answered(answer: Message.Answer, isSelected: Boolean, offersAccount: Boolean): List<TalkItem> {
        val isUnderWay = when (answer.standing) {
            is Standing.Working, Standing.WorkingElsewhere -> true
            Standing.Whole, Standing.CutShort, Standing.Declined, Standing.Failed, Standing.Stopped, Standing.Interrupted -> false
        }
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

        return words + listOfNotNull(stands, foot, account) + made(answer)
    }

    private fun read(answer: Message.Answer, isUnderWay: Boolean): Seen {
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

    // The proposals first, for they wait on the person.
    private fun made(answer: Message.Answer): List<TalkItem> {
        val routines = answer.made.filterIsInstance<Made.OfRoutine>()
        val proposals = answer.made.filterIsInstance<Made.OfProposal>().map { TalkItem.Proposed(answer.id, it.proposal) }
        val gone = answer.made.count { it == Made.GoneProposal }
        val others = answer.made.mapNotNull {
            when (it) {
                is Made.OfNote -> TalkItem.SavedNote(answer.id, it.note)
                is Made.OfMovement -> TalkItem.MadeMovement(answer.id, it)
                is Made.OfRoutine, is Made.OfProposal, Made.GoneProposal -> null
            }
        }

        return proposals +
            listOfNotNull(
                TalkItem.GoneProposals(answer.id, gone).takeIf { gone > 0 },
                TalkItem.Routines(answer.id, routines).takeIf { routines.isNotEmpty() },
            ) + others
    }
}

// How far a part stands under the one before it.
internal fun TalkItem.gap(before: TalkItem?): Dp = when (this) {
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
        is TalkItem.Routines,
        is TalkItem.OnlyHere,
        is TalkItem.SavedNote,
        is TalkItem.MadeMovement,
        is TalkItem.Proposed,
        is TalkItem.GoneProposals,
        -> Space.side
    }
    is TalkItem.Written -> if (before is TalkItem.Written) block.gap(before.block) else Space.side
    is TalkItem.Selectable -> Space.side
    is TalkItem.Stands -> if (before is TalkItem.Written || before is TalkItem.Selectable) Space.line else Space.side
    is TalkItem.Foot -> 0.dp
    is TalkItem.NeedsAccount,
    is TalkItem.Routines,
    is TalkItem.OnlyHere,
    is TalkItem.SavedNote,
    is TalkItem.MadeMovement,
    is TalkItem.GoneProposals,
    -> Space.close
    is TalkItem.Proposed -> if (before is TalkItem.Proposed) Space.line else Space.close
}

// Of one block under another in the same answer.
internal fun AnswerBlock.gap(before: AnswerBlock): Dp = when {
    before is AnswerBlock.Heading -> Space.hair
    before is AnswerBlock.Item && this is AnswerBlock.Item -> Space.close
    else -> Space.line
}
