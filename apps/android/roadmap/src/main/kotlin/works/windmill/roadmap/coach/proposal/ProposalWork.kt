package works.windmill.roadmap.coach.proposal

import kotlinx.coroutines.CoroutineScope
import works.windmill.coach.AskedActs

// Where a person's answer to a proposal is written.
interface ProposalStore {
    suspend fun apply(conversation: String, proposal: OpenProposal): ProposalEnd

    suspend fun reject(conversation: String, proposal: String): ProposalEnd
}

sealed interface ProposalEnd {
    // How it stands from then on, which another device or a newer proposal may have decided before.
    data class Stands(val standing: ProposalStanding) : ProposalEnd

    data class Refused(val why: ProposalRefusal) : ProposalEnd

    data object NotWritten : ProposalEnd
}

// A person's answers to Coach's proposals, from the tap until a screen has told what came of it. It outlives the screen, and
// lives on the main thread.
class ProposalWork(private val store: ProposalStore, scope: CoroutineScope) {
    private val asked = AskedActs<Act, Outcome>(scope)

    // The first that has no answer yet.
    val underWay: Act? get() = asked.underWay.firstOrNull()

    // The oldest that no screen has taken yet.
    val outcome: Outcome? get() = asked.outcome

    fun take(outcome: Outcome) = asked.take(outcome)

    fun apply(conversation: String, proposal: OpenProposal) =
        asked.ask(Act.Apply(conversation, proposal)) { act -> Outcome(act, store.apply(act.conversation, act.open)) }

    fun reject(conversation: String, proposal: String) =
        asked.ask(Act.Reject(conversation, proposal)) { act -> Outcome(act, store.reject(act.conversation, act.proposal)) }

    sealed interface Act {
        val conversation: String
        val proposal: String

        data class Apply(override val conversation: String, val open: OpenProposal) : Act {
            override val proposal get() = open.id
        }

        data class Reject(override val conversation: String, override val proposal: String) : Act
    }

    data class Outcome(val act: Act, val end: ProposalEnd) {
        // It came to what the person asked for.
        val isDone: Boolean
            get() = end is ProposalEnd.Stands && end.standing == when (act) {
                is Act.Apply -> ProposalStanding.Applied
                is Act.Reject -> ProposalStanding.Rejected
            }
    }
}
