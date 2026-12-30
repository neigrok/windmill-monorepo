package works.windmill.coach

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import works.windmill.coach.R
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.theme.Space
import works.windmill.design.words.Dates

private val WidestQuestion = 316.dp

// The symbol of a button stands on the edge of the text, and the finger's room around it reaches over that.
private val AroundSymbol = Space.line

// Whatever stands in a conversation beside the words of an answer. A `part` is drawn by the product that has it.
@Composable
internal fun <P : AnswerPart> TalkPart(
    item: TalkItem<P>,
    talks: Talks<*>,
    dates: Dates,
    acts: TranscriptActs,
    part: @Composable (P) -> Unit,
) {
    when (item) {
        is TalkItem.Stamp -> Stamp(item, dates)
        is TalkItem.Photo -> AtEnd { SentPhoto(item.picture, talks) { acts.onPhoto(item.picture) } }
        is TalkItem.Asked -> AtEnd { Asked(item.question, acts.onCopy) }
        is TalkItem.Stands -> Stands(item.answer.standing)
        is TalkItem.Foot -> AnswerFoot(item.answer, acts)
        is TalkItem.NeedsAccount -> acts.onSignIn?.let { Button(stringResource(R.string.coach_sign_in), it, size = ButtonSize.Small) }
        is TalkItem.Part -> part(item.part)
        // They are the answer's own words, which the list draws.
        is TalkItem.Written, is TalkItem.Selectable -> Unit
    }
}

@Composable
private fun AtEnd(part: @Composable () -> Unit) = Box(Modifier.fillMaxWidth(), Alignment.CenterEnd) { part() }

@Composable
private fun Stamp(stamp: TalkItem.Stamp, dates: Dates) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    Row(
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
        Arrangement.spacedBy(Space.hair, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        Text(dates.spoken(dates.day(stamp.at)), color = quiet, style = MaterialTheme.typography.labelMedium)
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
        is Standing.Working -> Working(standing)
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

// The step it took last, or that one waits before the first.
@Composable
fun Standing.Working.words(): String = latest?.words() ?: stringResource(R.string.coach_is_thinking)

// It shows no list of the steps before the last. TalkBack is told each as it comes.
@Composable
private fun Working(standing: Standing.Working) {
    val says = standing.words()

    Row(
        Modifier.semantics(mergeDescendants = true) {
            liveRegion = LiveRegionMode.Polite
            contentDescription = says
        },
        Arrangement.spacedBy(Space.close),
        Alignment.CenterVertically,
    ) {
        Progress(ProgressSize.QuietLine, colour = MaterialTheme.colorScheme.primary)
        if (standing.latest != null) QuietWords(says)
    }
}

@Composable
fun QuietWords(words: String, modifier: Modifier = Modifier) {
    Text(words, modifier, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun AnswerFoot(answer: Message.Answer<*>, acts: TranscriptActs) {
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
private fun WhatWasRead(read: Worded, onOpen: () -> Unit) {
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
