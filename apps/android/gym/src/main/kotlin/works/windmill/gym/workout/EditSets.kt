package works.windmill.gym.workout

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.SectionHead
import works.windmill.design.rows.SwipedRow
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.routines.ActRow
import works.windmill.gym.routines.FormVerb
import works.windmill.gym.routines.LastSet
import works.windmill.gym.routines.Limits
import works.windmill.gym.routines.Loading
import works.windmill.gym.routines.ProgramRules
import works.windmill.gym.routines.RestRow
import works.windmill.gym.routines.SetRow
import works.windmill.gym.routines.asksBeforeLeaving
import works.windmill.gym.routines.fault

// The rests that a workout offers, in seconds. The library may allow others, and one that is set already stays among them.
private val Rests = listOf(15, 30, 45, 60, 75, 90, 105, 120, 150, 180, 210, 240, 300, 360, 420, 480, 540, 600, 720, 900)

internal class PlanActs(
    val onChange: (PlanDraft) -> Unit,
    val onSave: () -> Unit,
    val onSwap: () -> Unit,
    val onRemove: () -> Unit,
    val onClose: () -> Unit,
)

// What a movement aims at in this workout, before any set of it is logged: its sets one by one, its rest, and whether it
// stays at all. Nothing is kept before Save, and the routine stays as it is.
@Composable
internal fun EditSets(
    draft: PlanDraft,
    last: LastSet?,
    rules: ProgramRules,
    isBusy: Boolean,
    acts: PlanActs,
    snackbar: @Composable () -> Unit,
) {
    val now by rememberUpdatedState(draft)
    val change by rememberUpdatedState(acts.onChange)
    val scroll = rememberScrollState()
    val lifted = draft.movement
    val loading = Loading(lifted.equipment, lifted.isPair, rules.takesAssistance(lifted.equipment, lifted.isPair))
    val canBe = draft.rows.all { it.target.fault(rules.limits, loading.isAssistable) == null }
    var asksToRemove by rememberSaveable { mutableStateOf(false) }

    val leave = asksBeforeLeaving(draft.isChanged, stringResource(R.string.discard_changes), acts.onClose)

    PageColumn(
        bar = {
            TopBar(stringResource(R.string.edit_sets), lead = { CloseButton(leave) }) {
                FormVerb(R.string.save, acts.onSave, isReady = draft.isChanged && canBe, isWorking = isBusy)
            }
        },
        snackbar = snackbar,
    ) { inside ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(top = inside.calculateTopPadding())
                .fade(scroll)
                .verticalScroll(scroll)
                .padding(Space.side, Space.close, Space.side, Space.side + inside.calculateBottomPadding()),
        ) {
            SectionHead(stringResource(R.string.of_this_workout, lifted.name), voice = HeadVoice.Quiet)
            SetsCard(draft, { change(it) }, last, loading, rules.limits)

            RestRow(
                draft.restSeconds,
                onRest = { change(now.copy(restSeconds = it)) },
                Modifier.padding(top = Space.side),
                choices = Rests,
                menuWidth = 152.dp,
            )

            Column(Modifier.padding(top = Space.side), Arrangement.spacedBy(RowGap)) {
                ActRow(
                    stringResource(R.string.swap_movement),
                    Design.drawable.sync,
                    RowPlace.Top,
                    acts.onSwap,
                    ink = MaterialTheme.colorScheme.onSurface,
                )
                ActRow(
                    stringResource(R.string.remove_from_workout),
                    Design.drawable.delete,
                    RowPlace.Bottom,
                    onTap = { asksToRemove = true },
                    destroys = true,
                )
            }
        }
    }

    if (asksToRemove) {
        RemoveQuestion(lifted, onNo = { asksToRemove = false }) {
            asksToRemove = false
            acts.onRemove()
        }
    }
}

// Every set on one card, and after them one more. One opens in its place, and closes the one that was open.
@Composable
private fun SetsCard(draft: PlanDraft, onChange: (PlanDraft) -> Unit, last: LastSet?, loading: Loading, limits: Limits) {
    val ground = MaterialTheme.colorScheme.surfaceContainerLow

    Column(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(ground)) {
        draft.rows.forEachIndexed { at, row ->
            key(row.key) {
                if (at > 0) HorizontalDivider(Modifier.padding(horizontal = Space.side), color = MaterialTheme.colorScheme.outlineVariant)

                DeletableRow(onDelete = { onChange(draft.withoutRow(row.key)) }) { modifier, onHold ->
                    Box(Modifier.background(ground)) {
                        SetRow(
                            at,
                            row.target,
                            isOpen = draft.openRow == row.key,
                            onOpen = { onChange(draft.copy(openRow = row.key.takeIf { it != draft.openRow })) },
                            loading,
                            limits,
                            modifier,
                            isNext = at == 0,
                            onHold,
                            last,
                        ) { onChange(draft.withTarget(row.key, it)) }
                    }
                }
            }
        }

        if (draft.rows.isNotEmpty()) {
            HorizontalDivider(Modifier.padding(horizontal = Space.side), color = MaterialTheme.colorScheme.outlineVariant)
        }
        ActRow(
            stringResource(R.string.add_set),
            Design.drawable.add,
            RowPlace.Bare,
            onTap = { onChange(draft.withRow()) },
            isPossible = draft.rows.size < limits.sets,
        )
    }
}

// A swipe to the left takes the row away, and so does the menu of a held finger. Neither asks: nothing is kept yet.
@Composable
private fun DeletableRow(onDelete: () -> Unit, row: @Composable (Modifier, onHold: () -> Unit) -> Unit) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val delete = stringResource(R.string.delete_set)
    val spoken = Modifier.semantics {
        customActions = listOf(
            CustomAccessibilityAction(delete) {
                onDelete()
                true
            },
        )
    }

    Box {
        SwipedRow(RowPlace.Middle, onAway = onDelete) { row(spoken) { isMenuOpen = true } }

        Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, atEnd = true) {
            MenuItem(
                delete,
                onClick = {
                    isMenuOpen = false
                    onDelete()
                },
                Design.drawable.delete,
                destroys = true,
            )
        }
    }
}
