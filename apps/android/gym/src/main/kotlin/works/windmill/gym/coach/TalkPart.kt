package works.windmill.gym.coach

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.coach.proposal.ProposalCard
import works.windmill.gym.coach.proposal.QuietProposalLine
import works.windmill.gym.log.LogDates
import works.windmill.gym.routines.counted
import works.windmill.gym.routines.equipmentName
import works.windmill.design.acts.KeepLine

private val WidestQuestion = 316.dp

// The symbol of a button stands on the edge of the text, and the finger's room around it reaches over that.
private val AroundSymbol = Space.line

// Whatever stands in a conversation beside the words of an answer.
@Composable
internal fun TalkPart(item: TalkItem, talks: Talks, dates: LogDates, acts: TranscriptActs) {
    when (item) {
        is TalkItem.Stamp -> Stamp(item, talks, dates)
        is TalkItem.Photo -> AtEnd { SentPhoto(item.picture, talks) { acts.onPhoto(item.picture) } }
        is TalkItem.Asked -> AtEnd { Asked(item.question, acts.onCopy) }
        is TalkItem.Stands -> Stands(item.answer.standing)
        is TalkItem.Foot -> AnswerFoot(item.answer, acts)
        is TalkItem.NeedsAccount -> acts.onSignIn?.let { Button(stringResource(R.string.coach_sign_in), it, size = ButtonSize.Small) }
        is TalkItem.Routines -> MadeRoutines(item.made, acts.onRoutine)
        is TalkItem.OnlyHere -> acts.onKeep?.let { Box(Modifier.fillMaxWidth(), Alignment.Center) { KeepLine(it) } }
        is TalkItem.SavedNote -> SavedNote(item.note, acts.onNote)
        is TalkItem.MadeMovement -> MadeMovement(item.made)
        is TalkItem.Proposed -> acts.proposals.run { ProposalCard(item.proposal, reader, isWorkoutOpen, this.acts) }
        is TalkItem.GoneProposals -> Column { repeat(item.count) { QuietProposalLine(stringResource(R.string.proposal_is_gone)) } }
        // They are the answer's own words, which the list draws.
        is TalkItem.Written, is TalkItem.Selectable -> Unit
    }
}

@Composable
private fun AtEnd(part: @Composable () -> Unit) = Box(Modifier.fillMaxWidth(), Alignment.CenterEnd) { part() }

@Composable
private fun Stamp(stamp: TalkItem.Stamp, talks: Talks, dates: LogDates) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    Row(
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
        Arrangement.spacedBy(Space.hair, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        Text(stamp.at.spokenDay(dates, talks), color = quiet, style = MaterialTheme.typography.labelMedium)
        Text(dates.time(stamp.at), color = quiet, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun Asked(question: Message.Question, onCopy: (String) -> Unit) {
    val copy = HeldAct(stringResource(R.string.copy_question), Design.drawable.content_copy) { onCopy(question.text) }

    HeldWords(listOf(copy), Modifier.widthIn(max = WidestQuestion), atEnd = true) {
        Text(
            question.text,
            Modifier
                .clip(MaterialTheme.shapes.medium)
                .background(MaterialTheme.colorScheme.primaryContainer)
                .padding(horizontal = Space.side, vertical = Space.line),
            color = MaterialTheme.colorScheme.onSurface,
            style = MaterialTheme.typography.bodyLarge,
        )
    }
}

@Composable
private fun Stands(standing: Standing) {
    when (standing) {
        is Standing.Working -> Working(standing.latest)
        Standing.WorkingElsewhere -> Row(
            Modifier.semantics(mergeDescendants = true) {},
            Arrangement.spacedBy(Space.close),
            Alignment.CenterVertically,
        ) {
            val quiet = MaterialTheme.colorScheme.onSurfaceVariant
            Icon(painterResource(Design.drawable.smartphone), contentDescription = null, Modifier.size(20.dp), quiet)
            QuietWords(stringResource(R.string.answering_elsewhere))
        }
        Standing.CutShort, Standing.Declined, Standing.Failed, Standing.Stopped, Standing.Interrupted, Standing.Whole ->
            standing.ending()?.let { QuietWords(it) }
    }
}

// The step it took last, and no list of those before it. TalkBack is told each as it comes, and that one waits before the first.
@Composable
private fun Working(latest: Ability?) {
    val step = latest?.words()
    val says = step ?: stringResource(R.string.coach_is_thinking)

    Row(
        Modifier.semantics(mergeDescendants = true) {
            liveRegion = LiveRegionMode.Polite
            contentDescription = says
        },
        Arrangement.spacedBy(Space.close),
        Alignment.CenterVertically,
    ) {
        Progress(ProgressSize.QuietLine, colour = MaterialTheme.colorScheme.primary)
        step?.let { QuietWords(it) }
    }
}

@Composable
private fun QuietWords(words: String, modifier: Modifier = Modifier) {
    Text(words, modifier, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun AnswerFoot(answer: Message.Answer, acts: TranscriptActs) {
    Row(Modifier.offset(x = -AroundSymbol), verticalAlignment = Alignment.CenterVertically) {
        if (answer.text.isNotBlank()) {
            IconButton(Design.drawable.content_copy, stringResource(R.string.copy_answer), { acts.onCopy(answer.text) })
        } else {
            Spacer(Modifier.size(AroundSymbol - Space.hair))
        }
        answer.read?.let { WhatWasRead(it) { acts.onSteps(answer.id) } }
    }
}

@Composable
private fun WhatWasRead(read: ReadLine, onOpen: () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    Row(
        Modifier
            .clip(MaterialTheme.shapes.small)
            .clickable(role = Role.Button, onClick = onOpen)
            .heightIn(min = 48.dp)
            .padding(start = Space.hair, end = Space.close),
        Arrangement.spacedBy(Space.close),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(Design.drawable.contract), contentDescription = null, Modifier.size(20.dp), quiet)
        QuietWords(read.words(), Modifier.weight(1f, fill = false))
        Icon(painterResource(Design.drawable.chevron_right), contentDescription = null, Modifier.size(20.dp), quiet)
    }
}

@Composable
private fun MadeRoutines(made: List<Made.OfRoutine>, onOpen: ((String) -> Unit)?) {
    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        made.forEachIndexed { at, (routine) ->
            val facts = "${stringResource(R.string.routine_created)} · ${counted(R.plurals.count_of_movements, routine.lines.size)}"

            ListRow(
                RowWords(routine.name, facts),
                place = RowPlace.at(at, made.size),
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
private fun MadeMovement(made: Made.OfMovement) {
    val equipment = "${stringResource(R.string.equipment)}: ${stringResource(equipmentName(made.movement.equipment, made.movement.isPair))}"

    MadeCard(Design.drawable.exercise, stringResource(R.string.made_a_movement)) {
        Text(made.movement.name, style = MaterialTheme.typography.titleMedium)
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
