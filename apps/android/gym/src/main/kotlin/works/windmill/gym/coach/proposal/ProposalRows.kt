package works.windmill.gym.coach.proposal

import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import works.windmill.coach.R as OfCoach
import works.windmill.design.R as Design
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.gym.R
import works.windmill.gym.coach.Author
import works.windmill.gym.coach.Proposal
import works.windmill.gym.coach.ProposalStanding
import works.windmill.gym.coach.ProposalTarget
import works.windmill.gym.coach.Proposals
import works.windmill.gym.log.LogDates
import works.windmill.gym.routines.Program

// The proposals that stand over the routines, the newest first: each that waits, and one of a connected tool that is out
// of date, for as long as it is the newest of a routine that is there. One of Coach's has its card, and a tool's no other
// place.
internal fun Proposals.overRoutines(program: Program): List<Proposal> {
    val ofRoutines = window(0, count).filter { it.routine != null }
    val newest = ofRoutines.distinctBy { it.routine }.map(Proposal::id).toSet()

    return ofRoutines.filter { proposal ->
        when (proposal.standing) {
            ProposalStanding.Waiting -> true
            is ProposalStanding.Outdated ->
                proposal.author is Author.Agent && proposal.id in newest && program.routines.any { it.id == proposal.routine }
            is ProposalStanding.Decided -> false
        }
    }
}

private val Proposal.routine: String?
    get() = when (target) {
        is ProposalTarget.OfRoutine -> target.id
        is ProposalTarget.OfWorkout -> null
    }

@Composable
internal fun ProposalRow(proposal: Proposal, dates: LogDates, place: RowPlace, onOpen: () -> Unit) {
    val isOutdated = proposal.standing is ProposalStanding.Outdated
    val symbol = when {
        isOutdated -> Design.drawable.history
        proposal.author == Author.Coach -> Design.drawable.forum
        else -> Design.drawable.link
    }
    val line = if (isOutdated) stringResource(OfCoach.string.out_of_date) else proposal.origin(dates)

    ListRow(
        RowWords(proposal.title(), line),
        voice = RowVoice.Body,
        place = place,
        acts = RowActs(onTap = onOpen),
        lead = {
            val ink = if (isOutdated) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.primary
            Icon(painterResource(symbol), contentDescription = null, tint = ink)
        },
    )
}
