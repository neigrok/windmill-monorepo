package works.windmill.gym.coach

import works.windmill.coach.AnswerPart
import works.windmill.coach.Conversation
import works.windmill.coach.Message
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.Routine

// What stands under an answer about the gym.
sealed interface GymPart : AnswerPart {
    override val isCard get() = this is Proposed

    data class Proposed(val proposal: Proposal) : GymPart {
        override val key get() = "proposal ${proposal.id}"
    }

    // So many proposals of the answer are gone.
    data class GoneProposals(val count: Int) : GymPart {
        override val key get() = "gone proposals"
    }

    data class Routines(val routines: List<Routine>) : GymPart {
        override val key get() = "routines"
    }

    data class SavedNote(val note: Note) : GymPart {
        override val key get() = "note ${note.id}"
    }

    data class MadeMovement(val movement: Movement) : GymPart {
        override val key get() = "movement ${movement.id}"
    }

    // What the answer made lies on this phone alone until there is an account.
    data object OnlyHere : GymPart {
        override val key get() = "only here"
    }

    companion object {
        // The proposals first, for they wait on the person.
        fun all(made: List<Made>): List<GymPart> {
            val proposals = made.filterIsInstance<Made.OfProposal>().map { Proposed(it.proposal) }
            val gone = made.count { it == Made.GoneProposal }
            val routines = made.filterIsInstance<Made.OfRoutine>().map(Made.OfRoutine::routine)
            val others = made.mapNotNull {
                when (it) {
                    is Made.OfNote -> SavedNote(it.note)
                    is Made.OfMovement -> MadeMovement(it.movement)
                    is Made.OfRoutine, is Made.OfProposal, Made.GoneProposal -> null
                }
            }

            return proposals +
                listOfNotNull(GoneProposals(gone).takeIf { gone > 0 }, Routines(routines).takeIf { routines.isNotEmpty() }) +
                others
        }
    }
}

// The conversation as whoever has no account sees it: under the routines of its last answer it says where they lie.
internal class OnThisPhone(private val conversation: Conversation<GymPart>) : Conversation<GymPart> by conversation {
    override fun window(first: Int, size: Int): List<Message<GymPart>>? {
        val messages = conversation.window(first, size) ?: return null
        val last = messages.lastOrNull() as? Message.Answer ?: return messages
        val madeRoutines = first + messages.size == count && last.parts.any { it is GymPart.Routines }

        return if (madeRoutines) messages.dropLast(1) + last.copy(parts = last.parts + GymPart.OnlyHere) else messages
    }
}
