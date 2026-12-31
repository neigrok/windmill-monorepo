package works.windmill.gym.workout

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.Field
import works.windmill.design.over.Answer
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.Dialog
import works.windmill.design.over.SheetHead
import works.windmill.design.rows.RowPlace
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.routines.ActRow
import works.windmill.gym.routines.FormVerb
import works.windmill.gym.routines.Loading
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.asksBeforeLeaving

// What a person does with a set beyond typing.
internal class SetActs(val onChange: (SetDraft) -> Unit, val onSave: () -> Unit, val onDelete: () -> Unit, val onClose: () -> Unit)

// A logged set put right: its load, its reps and a note, or the whole of it deleted. A page that lets more of it be changed
// puts that under the note, and says whether anything has.
@Composable
internal fun FixSet(
    isOpen: Boolean,
    draft: SetDraft,
    movement: Movement,
    rules: RackRules,
    isSaving: Boolean,
    acts: SetActs,
    snackbar: @Composable () -> Unit,
    isChanged: Boolean = draft.isChanged,
    more: @Composable () -> Unit = {},
) {
    val now by rememberUpdatedState(draft)
    val nowChanged by rememberUpdatedState(isChanged)
    val change by rememberUpdatedState(acts.onChange)
    val limits = rules.workout.limits
    val loading = Loading(movement.equipment, movement.isPair, rules.program.takesAssistance(movement.equipment, movement.isPair))
    val name = stringResource(R.string.set_number, draft.opened.number)
    var asksToDelete by rememberSaveable(draft.opened.id) { mutableStateOf(false) }

    val leave = asksBeforeLeaving(isOpen && isChanged, stringResource(R.string.discard_changes), acts.onClose)

    BottomSheet(
        isOpen,
        acts.onClose,
        mayClose = {
            if (nowChanged) leave()
            !nowChanged
        },
    ) {
        SheetHead(name, line = movement.name, onClose = leave) {
            FormVerb(
                R.string.save,
                acts.onSave,
                isReady = isChanged && draft.note.countOfBytes <= limits.noteBytes,
                isWorking = isSaving,
            )
        }

        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
            Column(
                Modifier.padding(start = Space.side, top = Space.hair, end = Space.side, bottom = Space.close),
                verticalArrangement = Arrangement.spacedBy(Space.line),
            ) {
                LoadNumber(
                    draft.loadKg,
                    onLoad = { change(now.copy(loadKg = it)) },
                    loading,
                    rules.program.limits,
                    remember { MutableInteractionSource() },
                    Modifier.fillMaxWidth(),
                )
                RepsRow(draft.reps, { change(now.copy(reps = it)) }, limits.reps, remember { MutableInteractionSource() })
                NoteField(draft.note, { change(now.copy(note = it)) }, limits.noteBytes)
            }
            more()

            ActRow(
                stringResource(R.string.delete_set),
                Design.drawable.delete,
                RowPlace.Bare,
                onTap = { asksToDelete = true },
                destroys = true,
            )
            snackbar()
        }
    }

    if (isOpen && asksToDelete) {
        Dialog(
            title = stringResource(R.string.delete_set_question, "${draft.opened.number}"),
            yes = Answer(stringResource(R.string.delete_set), destroys = true) {
                asksToDelete = false
                acts.onDelete()
            },
            onNo = { asksToDelete = false },
            no = stringResource(Design.string.cancel),
        )
    }
}

// As the store counts it.
private val String.countOfBytes get() = encodeToByteArray().size

// How much of the note is taken shows once little is left.
@Composable
private fun NoteField(note: String, onNote: (String) -> Unit, most: Int) {
    val words = rememberTextFieldState(note)
    val typed by rememberUpdatedState(onNote)
    val length = note.countOfBytes

    LaunchedEffect(words) { snapshotFlow { words.text.toString() }.collect { typed(it) } }

    Column {
        Field(
            words,
            stringResource(R.string.note),
            support = if (length * 5 >= most * 4) "$length/$most" else null,
            error = if (length > most) stringResource(R.string.note_too_long) else null,
            severalLines = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        )
        if (note.isNotEmpty()) {
            Button(stringResource(R.string.clear_note), { words.clearText() }, style = ButtonStyle.Text, size = ButtonSize.Small)
        }
    }
}
