package works.windmill.roadmap.steps

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.bars.Foot
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.board.OwnStepActs
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.LineTarget
import works.windmill.roadmap.kept.StepEdit
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kept.StepState

// All that is done to the step from its page, but for what its foot does.
@Composable
internal fun StepMenu(page: StepPage, acts: OwnStepActs, onHistory: () -> Unit, onCopy: (String) -> Unit) {
    var isOpen by rememberSaveable { mutableStateOf(false) }
    val row = page.step.row
    val pick = { act: () -> Unit ->
        isOpen = false
        act()
    }

    Box {
        IconButton(Design.drawable.more_vert, stringResource(R.string.open_menu), onClick = { isOpen = true })

        Menu(isOpen, onDismiss = { isOpen = false }, minWidth = 232.dp, atEnd = true) {
            if (page.step.state == StepState.Done && row.opens == null && acts.work.mark(row.id) == null) {
                MenuItem(
                    stringResource(R.string.reset),
                    onClick = { pick { acts.reset(row.id) } },
                    symbol = Design.drawable.replay,
                    line = page.relocks.takeIf { it > 0 }?.let { counted(R.plurals.returns_to_locked, it) },
                )
            }
            MenuItem(stringResource(R.string.add_next_step), onClick = { pick { acts.begin(after = row.id) } }, Design.drawable.add)
            MenuItem(stringResource(R.string.edit_details), onClick = { pick { acts.edit(row.id) } }, Design.drawable.tune)
            MenuItem(stringResource(R.string.open_in_graph), { pick { acts.openInGraph(row.id) } }, Design.drawable.graph_3)
            MenuItem(stringResource(R.string.history), onClick = { pick(onHistory) }, Design.drawable.history)
            page.link?.let { MenuItem(stringResource(R.string.copy_link), onClick = { pick { onCopy(it) } }, Design.drawable.link) }

            if (row.canBeDeleted) {
                MenuDivider()
                MenuItem(
                    stringResource(R.string.delete_step),
                    onClick = { pick { acts.askToDelete(row.id) } },
                    symbol = Design.drawable.delete,
                    destroys = true,
                )
            }
        }
    }
}

// Over the keyboard while something is written, and after it until that is saved: a cross that lets go, what a new line is to
// become, and the tick that saves.
@Composable
internal fun EditBar(edit: StepEdit, isOnLine: Boolean, onLetGo: () -> Unit, onSave: () -> Unit, onNote: () -> Unit) {
    val hasNote = edit.page?.beside?.note.orEmpty().isNotEmpty() || edit.note.typed != null
    val isNewLine = isOnLine && (edit.target == LineTarget.NewSubtask || edit.target == LineTarget.NewLink)

    Foot {
        if (edit.isUnsaved) {
            Text(
                stringResource(R.string.words_not_saved),
                color = MaterialTheme.colorScheme.error,
                style = MaterialTheme.typography.bodyMedium,
            )
        }

        EndOfWriting(onLetGo, onSave, isReady = edit.isReady && !edit.isSaving) {
            if (isNewLine) TurnsOfLine(edit, hasNote, onNote)
        }
    }
}

// What a new line can become instead.
@Composable
private fun TurnsOfLine(edit: StepEdit, hasNote: Boolean, onNote: () -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
        if (!hasNote) {
            IconButton(Design.drawable.sticky_note_2, stringResource(R.string.make_a_note), onNote, style = IconButtonStyle.Neutral)
        }
        if (edit.target == LineTarget.NewLink) {
            IconButton(
                Design.drawable.check_box_outline_blank,
                stringResource(R.string.new_subtask),
                edit::turnLine,
                style = IconButtonStyle.Neutral,
            )
        } else {
            IconButton(Design.drawable.link, stringResource(R.string.make_a_link), edit::turnLine, style = IconButtonStyle.Neutral)
        }
    }
}

// Under a thumb: the cross that lets go of what is written, and the tick that saves it, or what stands in its place where
// it cannot be saved.
@Composable
internal fun EndOfWriting(
    onLetGo: () -> Unit,
    onSave: () -> Unit,
    isReady: Boolean,
    instead: (@Composable () -> Unit)? = null,
    between: @Composable () -> Unit = {},
) {
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        IconButton(Design.drawable.close, stringResource(R.string.let_changes_go), onLetGo, style = IconButtonStyle.Neutral)
        between()
        if (instead == null) {
            IconButton(Design.drawable.check, stringResource(R.string.save_words), onSave, style = IconButtonStyle.Main, enabled = isReady)
        } else {
            instead()
        }
    }
}
