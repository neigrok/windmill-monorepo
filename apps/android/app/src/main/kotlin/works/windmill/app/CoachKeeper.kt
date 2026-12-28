package works.windmill.app

import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import works.windmill.gym.coach.Decision
import works.windmill.gym.coach.ProposalId
import works.windmill.gym.coach.ProposalStanding
import works.windmill.gym.coach.TalkStore
import works.windmill.gym.coach.Talks
import works.windmill.gym.coach.Verdict

// What was said with Coach, beside the newest moment of the gym: whatever changes one is read again with it.
class CoachKeeper(private val store: CoachStore, private val newest: NewestGym, private val now: () -> Instant) : TalkStore {
    // None until the gym is read for the first time.
    val talks: Talks? by derivedStateOf { newest.moment?.let { ReadTalks() } }

    override suspend fun delete(conversation: String): Boolean {
        val end = store.conversations()?.delete(conversation) ?: return false
        val isGone = when (end) {
            GymEnd.Done -> true
            is GymEnd.Refused, GymEnd.NotWritten -> false
            GymEnd.NotKnown -> store.conversations()?.let { it.place(conversation) == null } == true
        }
        newest.readAgain()

        return isGone
    }

    override suspend fun decide(proposal: ProposalId, verdict: Verdict): Decision {
        val end = store.proposals()?.decide(proposal, verdict) ?: return Decision.NotWritten
        val decision = when (end) {
            GymEnd.Done -> Decision.Done
            is GymEnd.Refused -> Decision.Refused(end.why)
            GymEnd.NotWritten -> Decision.NotWritten
            GymEnd.NotKnown -> if (stands(proposal, verdict)) Decision.Done else Decision.NotWritten
        }
        newest.readAgain()

        return decision
    }

    private suspend fun stands(proposal: ProposalId, verdict: Verdict): Boolean =
        store.proposals()?.find(proposal)?.standing == ProposalStanding.Decided(verdict)

    override suspend fun readAgain() {
        newest.readAgain()
    }

    private inner class ReadTalks : Talks {
        override val today: LocalDate by lazy { now().atZone(ZoneId.systemDefault()).toLocalDate() }

        override suspend fun conversation(id: String) = store.conversation(id)

        override suspend fun conversations() = store.conversations()

        override suspend fun proposals() = store.proposals()

        override suspend fun sentPicture(id: String) = store.sentPicture(id)
    }
}
