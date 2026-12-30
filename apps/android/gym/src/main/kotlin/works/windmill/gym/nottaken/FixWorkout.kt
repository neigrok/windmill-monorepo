package works.windmill.gym.nottaken

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.OnOff
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.log.LogDates
import works.windmill.gym.log.SetCard
import works.windmill.gym.log.SetLine
import works.windmill.gym.log.logDates
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.asksBeforeLeaving
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.spoken

internal class FixActs(
    val onChange: (WorkoutDraft) -> Unit,
    val onSet: (DraftSet, number: Int) -> Unit,

    // For every set of a movement.
    val onSwap: (movement: String) -> Unit,
    val onSave: () -> Unit,
    val onClose: () -> Unit,
)

// A workout put right before it is sent again: its times, the routine it is linked to and its sets, or the sets alone where
// the workout itself is there. While the account would refuse it still, the foot says why, and the sets that lie outside of
// it are marked.
@Composable
internal fun FixWorkout(
    fix: OpenFix,
    trouble: WhyNotTaken?,
    program: Program,
    today: LocalDate,
    numbers: Numbers,
    isSaving: Boolean,
    acts: FixActs,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()
    val draft = fix.draft
    val dates = logDates(today)
    val zone = ZoneId.systemDefault()
    val outside = (trouble as? WhyNotTaken.Undated)?.outside.orEmpty()
    val isInFront = fix.set == null && fix.picking == null
    val leave = asksBeforeLeaving(fix.isChanged && isInFront, stringResource(R.string.discard_changes), acts.onClose)

    PageColumn(
        bar = { TopBar(stringResource(R.string.fix_workout), lead = { CloseButton(leave) }) },
        snackbar = snackbar,
        foot = { SaveFoot(draft, trouble, isSaving, acts.onSave) },
    ) { inside ->
        LazyColumn(
            Modifier.fillMaxSize().padding(top = inside.calculateTopPadding()).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, 0.dp, Space.side, Space.side + inside.calculateBottomPadding()),
        ) {
            if (!draft.isOnlySets) {
                item("times") { SectionHead(stringResource(R.string.workout_times), voice = HeadVoice.Quiet) }
                item("started") {
                    Moment(R.string.workout_started, draft.startedMs, today, dates, RowPlace.Top) {
                        acts.onChange(draft.startingAt(it, zone))
                    }
                }
                item("finished") {
                    Moment(R.string.workout_finished, draft.finishedMs, today, dates, RowPlace.Bottom) {
                        acts.onChange(draft.finishingAt(it, zone))
                    }
                }
            }
            if (!draft.isOnlySets && draft.routine != null) {
                item("routine") {
                    ListRow(
                        RowWords(stringResource(R.string.linked_to, draft.routine)),
                        Modifier.padding(top = Space.side),
                        RowVoice.Body,
                        acts = RowActs(onTap = { acts.onChange(draft.copy(keepsRoutine = !draft.keepsRoutine)) }),
                        trail = { OnOff(draft.keepsRoutine) },
                    )
                }
            }

            for ((id, sets) in draft.movements) {
                val movement = program.movement(id)

                item(id) {
                    SectionHead(
                        movement?.name ?: stringResource(R.string.missing_movement),
                        voice = HeadVoice.Quiet,
                        action = if (movement != null) null else ({ SwapButton { acts.onSwap(id) } }),
                    )
                }
                itemsIndexed(sets, key = { _, set -> set.id }) { at, set ->
                    DraftSetRow(set, at, sets.size, draft, dates, numbers, isOutside = set.id in outside, Modifier.animateItem()) {
                        acts.onSet(set, at + 1)
                    }
                }
            }
        }
    }
}

@Composable
private fun SwapButton(onClick: () -> Unit) {
    Button(stringResource(R.string.swap_movement), onClick, style = ButtonStyle.Text, size = ButtonSize.Small)
}

@Composable
private fun DraftSetRow(
    set: DraftSet,
    at: Int,
    count: Int,
    draft: WorkoutDraft,
    dates: LogDates,
    numbers: Numbers,
    isOutside: Boolean,
    modifier: Modifier,
    onTap: () -> Unit,
) {
    val time = dates.timeBeside(Instant.ofEpochMilli(draft.startedMs).localDay, Instant.ofEpochMilli(set.doneMs))
    val told = if (isOutside) "$time · ${stringResource(R.string.outside_workout)}" else time
    val shown = LoggedSet(set.id, at + 1, set.lift, set.note)
    val spoken = listOf(shown.spoken(numbers), told, set.note).filter(String::isNotEmpty).joinToString(", ")

    Column(modifier) {
        SetCard(at, count) {
            SetLine(
                shown,
                told,
                numbers,
                Modifier.clickable(role = Role.Button, onClick = onTap).clearAndSetSemantics {
                    contentDescription = spoken
                    role = Role.Button
                    onClick {
                        onTap()
                        true
                    }
                },
                ink = if (isOutside) MaterialTheme.colorScheme.error else Color.Unspecified,
            )
        }
    }
}

// What an instant of the workout is, with its day and its time to be chosen apart.
@Composable
internal fun Moment(name: Int, ms: Long, today: LocalDate, dates: LogDates, place: RowPlace, onChoose: (LocalDateTime) -> Unit) {
    val at = Instant.ofEpochMilli(ms)
    val pickers = rememberMomentPickers(at.localTime, today, onChoose)

    ListRow(
        place,
        Modifier.padding(bottom = RowGap),
        RowVoice.Body,
        padding = PaddingValues(start = Space.side, top = Space.hair, end = Space.close, bottom = Space.hair),
    ) {
        FlowRow(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Arrangement.Center, itemVerticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(name), Modifier.padding(end = Space.close), style = MaterialTheme.typography.bodyLarge)
            FlowRow {
                Button(dates.short(at.localDay), pickers.onDay, style = ButtonStyle.Text, size = ButtonSize.Small)
                Button(dates.time(at), pickers.onTime, style = ButtonStyle.Text, size = ButtonSize.Small)
            }
        }
    }
}

@Composable
private fun SaveFoot(draft: WorkoutDraft, trouble: WhyNotTaken?, isSaving: Boolean, onSave: () -> Unit) {
    val held = when (trouble) {
        null -> null
        is WhyNotTaken.TooManySets -> stringResource(R.string.over_most_sets_remove, "${trouble.excess}")
        WhyNotTaken.AccountWorkoutOpen, WhyNotTaken.Overlap, is WhyNotTaken.Undated, WhyNotTaken.MovementGone, WhyNotTaken.SetsMissed,
        WhyNotTaken.WorkoutDiscarded, WhyNotTaken.ThereAlready, WhyNotTaken.Waits, WhyNotTaken.LoadUnderZero, WhyNotTaken.Other,
        -> trouble.words(draft.sets.size)
    }

    Foot {
        held?.let {
            Text(it, Modifier.padding(horizontal = Space.side), MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        }
        Button(
            stringResource(R.string.save_and_retry),
            onSave,
            Modifier.fillMaxWidth(),
            ButtonStyle.Filled,
            state = when {
                isSaving -> ButtonState.Working
                held != null || draft.sets.isEmpty() -> ButtonState.Disabled
                else -> ButtonState.Enabled
            },
        )
    }
}
