package works.windmill.gym.nottaken

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import java.time.Duration
import java.time.LocalDate
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.log.FactTiles
import works.windmill.gym.log.SetCard
import works.windmill.gym.log.SetLine
import works.windmill.gym.log.logDates
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.QuietLine
import works.windmill.gym.workout.DiscardQuestion
import works.windmill.gym.workout.spoken

internal class NotTakenPageActs(val onRemedy: (Remedy) -> Unit, val onDiscard: () -> Unit, val onBack: () -> Unit)

// One of them, read only: what it came to, what keeps it from the account, and at the foot the one way out of that.
@Composable
internal fun NotTakenPage(
    workout: NotTakenWorkout,
    today: LocalDate,
    numbers: Numbers,
    isWorking: Boolean,
    acts: NotTakenPageActs,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()
    val dates = logDates(today)
    val day = workout.startedAt.localDay
    val minutes = workout.finishedAt?.takeIf { !workout.isOnlySets }?.let { Duration.between(workout.startedAt, it).toMinutes().toInt() }

    // Where no words of ours say why, the account's own code stands beside the day.
    val code = (workout.why as? WhyNotTaken.Other)?.code
    val line = listOfNotNull(dates.full(day), code).joinToString(" · ")

    PageColumn(
        bar = {
            TopBar(workout.shownName, line = line, lead = { BackButton(acts.onBack) }) { NotTakenMenu(workout, acts) }
        },
        snackbar = snackbar,
        foot = { MainAct(workout, isWorking, acts) },
    ) { inside ->
        LazyColumn(
            Modifier.fillMaxSize().padding(top = inside.calculateTopPadding()).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side + inside.calculateBottomPadding()),
        ) {
            item("facts") { FactTiles(minutes, workout.sets.size, workout.volumeKg, numbers) }
            item("reason") { QuietLine(workout.reason()) }
            if (workout.isUnplaced) item("unplaced") { QuietLine(stringResource(R.string.history_needs_a_connection)) }

            if (!workout.isOnlySets) {
                item("started") {
                    val apart = Modifier.padding(top = Space.side, bottom = RowGap)
                    TimeRow(R.string.workout_started, dates.time(workout.startedAt), RowPlace.Top, apart)
                }
                item("finished") {
                    val finished = workout.finishedAt?.let { dates.timeBeside(day, it) }
                    TimeRow(R.string.workout_finished, finished ?: stringResource(R.string.not_finished), RowPlace.Bottom)
                }
            }

            for (movement in workout.movements) {
                item(movement.id) {
                    SectionHead(movement.movement?.name ?: stringResource(R.string.missing_movement), voice = HeadVoice.Quiet)
                }
                itemsIndexed(movement.sets, key = { _, set -> set.set.id }) { at, set ->
                    val spoken = set.set.spoken(numbers)
                    SetCard(at, movement.sets.size) {
                        SetLine(set.set, null, numbers, Modifier.clearAndSetSemantics { contentDescription = spoken })
                    }
                }
            }
        }
    }
}

// Until the whole log is here nobody can say what mends it.
private val NotTakenWorkout.isUnplaced get() = remedy == null && why != WhyNotTaken.ThereAlready

// One that has no other way out is given up, after a question.
@Composable
private fun MainAct(workout: NotTakenWorkout, isWorking: Boolean, acts: NotTakenPageActs) {
    if (workout.isUnplaced) return

    val state = if (isWorking) ButtonState.Working else ButtonState.Enabled
    val wide = Modifier.fillMaxWidth()

    Foot {
        when (val remedy = workout.remedy) {
            null -> Button(workout.discardWords(), acts.onDiscard, wide, ButtonStyle.NeutralDanger, state = state)
            else -> Button(stringResource(remedy.title), { acts.onRemedy(remedy) }, wide, ButtonStyle.Filled, state = state)
        }
    }
}

@Composable
private fun TimeRow(name: Int, time: String, place: RowPlace, modifier: Modifier = Modifier) {
    ListRow(RowWords(stringResource(name), meta = time), modifier, RowVoice.Body, place)
}

@Composable
private fun NotTakenMenu(workout: NotTakenWorkout, acts: NotTakenPageActs) {
    var isOpen by rememberSaveable { mutableStateOf(false) }

    Box {
        IconButton(Design.drawable.more_vert, stringResource(R.string.workout_more), onClick = { isOpen = true })
        Menu(isOpen, onDismiss = { isOpen = false }, atEnd = true) {
            if (workout.remedy != null && workout.remedy != Remedy.Fix) {
                MenuItem(
                    stringResource(R.string.fix_workout),
                    onClick = {
                        isOpen = false
                        acts.onRemedy(Remedy.Fix)
                    },
                    symbol = Design.drawable.edit,
                )
            }
            MenuItem(
                workout.discardWords(),
                onClick = {
                    isOpen = false
                    acts.onDiscard()
                },
                symbol = Design.drawable.delete,
                destroys = true,
            )
        }
    }
}

// A whole workout goes as any other does. Sets whose workout stays are asked about as what they are, the copy on this phone.
@Composable
internal fun DiscardNotTaken(workout: NotTakenWorkout, onNo: () -> Unit, onYes: () -> Unit) {
    if (!workout.isOnlySets) {
        DiscardQuestion(workout.sets.size, onNo, onYes)
        return
    }

    Dialog(
        title = stringResource(R.string.discard_these_sets_question),
        yes = Answer(workout.discardWords(), destroys = true, act = onYes),
        onNo = onNo,
        text = copyIsGoneForGood,
        no = stringResource(Design.string.cancel),
    )
}
