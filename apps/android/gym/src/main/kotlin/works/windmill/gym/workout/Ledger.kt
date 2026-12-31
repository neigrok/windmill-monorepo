package works.windmill.gym.workout

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.theme.Space
import works.windmill.design.theme.WindmillTheme
import works.windmill.design.theme.isTablet
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers

internal enum class SetMark { Sent, OnlyHere, Current, Waiting }

// What a tap on a set does: a logged one is put right, and one to come is planned anew while that may be.
internal class LedgerActs(val onLogged: (LoggedSet) -> Unit, val onAhead: ((SetAhead) -> Unit)?)

// Every set of a movement on one card: those that are logged, the one to be logged now, and what is planned after it. The
// one to be logged now stands whole at its foot.
@Composable
internal fun Ledger(movement: WorkoutMovement, numbers: Numbers, acts: LedgerActs, modifier: Modifier = Modifier) {
    val list = rememberLazyListState()
    val current = movement.logged.size
    val notes = movement.logged.map { it.note }
    var height by remember { mutableIntStateOf(0) }

    LaunchedEffect(current, notes, height) { list.showWhole(current) }

    LazyColumn(
        modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.large)
            .background(MaterialTheme.colorScheme.surfaceContainerLow)
            .onSizeChanged { height = it.height },
        state = list,
    ) {
        // A set keeps its row as it is logged, so that its mark turns where it stands.
        items(movement.logged.size + movement.ahead.size, key = { it }) { at ->
            val logged = movement.logged.getOrNull(at)
            val ahead = movement.ahead.getOrNull(at - current)
            val ink = if (at > current) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface

            if (at > 0) {
                HorizontalDivider(Modifier.padding(horizontal = Space.side), color = MaterialTheme.colorScheme.outlineVariant)
            }
            if (logged != null) {
                LedgerRow(
                    logged.number,
                    if (logged.isSent) SetMark.Sent else SetMark.OnlyHere,
                    says = logged.spoken(numbers),
                    opens = stringResource(R.string.fix_set),
                    onTap = { acts.onLogged(logged) },
                    note = logged.note,
                ) { Reading(logged.lift.words(numbers), ink) }
            } else if (ahead != null) {
                LedgerRow(
                    ahead.number,
                    if (at == current) SetMark.Current else SetMark.Waiting,
                    says = ahead.spoken(isCurrent = at == current, numbers),
                    opens = stringResource(R.string.edit_sets),
                    onTap = acts.onAhead?.let { open -> { open(ahead) } },
                ) { AimReading(ahead.aim, numbers, ink) }
            }
        }
    }
}

// Moves only as far as it takes to have the row in sight as a whole, with those before it above.
private suspend fun LazyListState.showWhole(row: Int) {
    val isBeyond = layoutInfo.visibleItemsInfo.none { it.index == row }
    if (isBeyond) scrollToItem(row)

    val place = layoutInfo.visibleItemsInfo.find { it.index == row } ?: return
    val foot = layoutInfo.viewportEndOffset
    val past = place.offset + place.size - foot

    if (isBeyond) scrollBy(past.toFloat()) else if (past > 0) animateScrollBy(past.toFloat())
}

// A note stands under what was lifted, two lines of it. The whole of it is where a tap leads.
@Composable
private fun LedgerRow(
    number: Int,
    mark: SetMark,
    says: String,
    opens: String,
    onTap: (() -> Unit)?,
    note: String = "",
    reading: @Composable () -> Unit,
) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val small = MaterialTheme.typography.bodyMedium
    val place = Modifier.widthIn(min = 24.dp)
    val beside = Arrangement.spacedBy(Space.close)

    Column(
        Modifier
            .fillMaxWidth()
            .then(if (onTap == null) Modifier else Modifier.clickable(onClickLabel = opens, role = Role.Button, onClick = onTap))
            .clearAndSetSemantics { contentDescription = says }
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.side, vertical = if (note.isEmpty()) Space.hair else Space.close),
        Arrangement.Center,
    ) {
        Row(horizontalArrangement = beside, verticalAlignment = Alignment.CenterVertically) {
            Text("$number", place, color = if (mark == SetMark.Current) MaterialTheme.colorScheme.primary else quiet, style = small)
            Box(Modifier.weight(1f)) { reading() }
            Mark(mark)
        }
        if (note.isNotEmpty()) {
            Row(horizontalArrangement = beside) {
                // As wide as the number above it.
                Text("$number", place.alpha(0f), style = small)
                Text(note, color = quiet, overflow = TextOverflow.Ellipsis, maxLines = 2, style = small)
            }
        }
    }
}

@Composable
private fun Mark(mark: SetMark) {
    val motion = MaterialTheme.motionScheme

    AnimatedContent(
        mark,
        Modifier.size(24.dp),
        transitionSpec = { fadeIn(motion.fastEffectsSpec()) togetherWith fadeOut(motion.fastEffectsSpec()) },
        contentAlignment = Alignment.Center,
        label = "mark",
    ) {
        when (it) {
            SetMark.Sent -> Icon(painterResource(Design.drawable.check), contentDescription = null, tint = WindmillTheme.own.done)
            SetMark.OnlyHere -> Icon(
                painterResource(if (isTablet) Design.drawable.tablet_android else Design.drawable.smartphone),
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            SetMark.Current -> Dot()
            SetMark.Waiting -> Unit
        }
    }
}

// The set that waits.
@Composable
internal fun Dot(colour: Color = MaterialTheme.colorScheme.primary) {
    Box(Modifier.size(24.dp), Alignment.Center) { Box(Modifier.size(8.dp).background(colour, CircleShape)) }
}

@Composable
private fun Reading(words: String, ink: Color) = Text(words, color = ink, style = MaterialTheme.typography.bodyLarge)

@Composable
private fun AimReading(aim: Aim?, numbers: Numbers, ink: Color) {
    if (aim == null) {
        Reading(stringResource(R.string.open_in_a_row), ink)
        return
    }

    val words = aim.words(numbers)
    Row(horizontalArrangement = Arrangement.spacedBy(Space.hair), verticalAlignment = Alignment.CenterVertically) {
        // A load that is still being read keeps the place of two digits.
        if (words.load == null) {
            Box(Modifier.size(34.dp, 12.dp).background(MaterialTheme.colorScheme.outline, CircleShape))
        } else {
            Reading(words.load, ink)
        }
        Reading("× ${words.reps}", ink)
    }
}
