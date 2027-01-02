package works.windmill.gym.coach

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.coach.QuietWords
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.KeepLine
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.coach.proposal.ProposalActs
import works.windmill.gym.coach.proposal.ProposalCard
import works.windmill.gym.coach.proposal.ProposalReader
import works.windmill.gym.coach.proposal.QuietProposalLine
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.counted
import works.windmill.gym.routines.equipmentName

private const val DOT = " · "

// What a person can do with what an answer made. An act that is none has no button.
internal class GymPartActs(
    val reader: ProposalReader,
    val isWorkoutOpen: Boolean,
    val answers: ProposalActs,
    val onReview: (Proposal) -> Unit,
    val onRoutine: ((String) -> Unit)?,
    val onNote: ((Note) -> Unit)?,
    val onKeep: (() -> Unit)?,
)

@Composable
internal fun GymPartView(part: GymPart, acts: GymPartActs) {
    when (part) {
        is GymPart.Proposed -> ProposalCard(part.proposal, acts.reader, acts.isWorkoutOpen, acts.answers, acts.onReview)
        is GymPart.GoneProposals -> Column { repeat(part.count) { QuietProposalLine(stringResource(R.string.proposal_is_gone)) } }
        is GymPart.Routines -> MadeRoutines(part.routines, acts.onRoutine)
        is GymPart.SavedNote -> SavedNote(part.note, acts.onNote)
        is GymPart.MadeMovement -> MadeMovement(part.movement)
        GymPart.OnlyHere -> acts.onKeep?.let { Box(Modifier.fillMaxWidth(), Alignment.Center) { KeepLine(it) } }
    }
}

@Composable
private fun MadeRoutines(routines: List<Routine>, onOpen: ((String) -> Unit)?) {
    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        routines.forEachIndexed { at, routine ->
            val facts = stringResource(R.string.routine_created) + DOT + counted(R.plurals.count_of_movements, routine.lines.size)

            ListRow(
                RowWords(routine.name, facts),
                place = RowPlace.at(at, routines.size),
                acts = onOpen?.let { open -> RowActs(onTap = { open(routine.id) }) },
                lead = { MadeSymbol(Design.drawable.check_circle) },
                trail = onOpen?.let { { Icon(painterResource(Design.drawable.chevron_right), contentDescription = null, Modifier.size(20.dp)) } },
            )
        }
    }
}

@Composable
private fun MadeSymbol(symbol: Int, modifier: Modifier = Modifier) =
    Icon(painterResource(symbol), contentDescription = null, modifier, MaterialTheme.colorScheme.primary)

@Composable
private fun SavedNote(note: Note, onOpen: ((Note) -> Unit)?) {
    val open = onOpen?.let { { it(note) } }

    MadeCard(Design.drawable.sticky_note_2, stringResource(R.string.saved_a_note), open) {
        Text(note.title, style = MaterialTheme.typography.titleMedium)
        if (note.body.isNotBlank()) QuietWords(note.body)
    }
}

@Composable
private fun MadeMovement(movement: Movement) {
    val equipment = "${stringResource(R.string.equipment)}: ${stringResource(equipmentName(movement.equipment, movement.isPair))}"

    MadeCard(Design.drawable.exercise, stringResource(R.string.made_a_movement)) {
        Text(movement.name, style = MaterialTheme.typography.titleMedium)
        QuietWords(equipment)
    }
}

@Composable
private fun MadeCard(symbol: Int, title: String, onOpen: (() -> Unit)? = null, what: @Composable () -> Unit) {
    val colours = MaterialTheme.colorScheme

    Surface(Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.large, color = colours.surfaceContainerLow, contentColor = colours.onSurface) {
        Row(
            Modifier
                .then(if (onOpen == null) Modifier else Modifier.clickable(role = Role.Button, onClick = onOpen))
                .padding(Space.side)
                .semantics(mergeDescendants = true) {},
            Arrangement.spacedBy(Space.line),
            Alignment.CenterVertically,
        ) {
            MadeSymbol(symbol, Modifier.align(Alignment.Top))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.hair)) {
                Text(title, style = MaterialTheme.typography.titleMedium)
                what()
            }
            if (onOpen != null) Icon(painterResource(Design.drawable.chevron_right), contentDescription = null, Modifier.size(20.dp))
        }
    }
}
