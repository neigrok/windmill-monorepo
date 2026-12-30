package works.windmill.gym.coach.notes

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Field
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.TopBar
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.RowPlace
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.coach.NoteDraft
import works.windmill.gym.coach.NoteLength
import works.windmill.gym.routines.ActRow
import works.windmill.gym.routines.FormVerb
import works.windmill.gym.routines.asksBeforeLeaving

internal class NoteEditorActs(val onSave: () -> Unit, val onDelete: () -> Unit, val onClose: () -> Unit)

// One note as one text, whose first line names it. How much of it is taken shows once little is left.
@Composable
internal fun NoteEditor(
    draft: NoteDraft,
    onChange: (NoteDraft) -> Unit,
    length: NoteLength,
    isSaving: Boolean,
    acts: NoteEditorActs,
    snackbar: @Composable () -> Unit,
) {
    val words = rememberTextFieldState(draft.text)
    val now by rememberUpdatedState(draft)
    val change by rememberUpdatedState(onChange)
    val leave = asksBeforeLeaving(draft.isChanged, stringResource(R.string.discard_changes), acts.onClose)

    val requester = remember { FocusRequester() }
    var isNewHere by rememberSaveable { mutableStateOf(true) }
    LaunchedEffect(Unit) {
        if (isNewHere) requester.requestFocus()
        isNewHere = false
    }
    LaunchedEffect(words) {
        snapshotFlow { words.text.toString() }.collect { if (it != now.text) change(now.copy(text = it)) }
    }

    PageColumn(
        bar = {
            TopBar(stringResource(R.string.note), lead = { CloseButton(leave) }) {
                FormVerb(R.string.save, acts.onSave, isReady = draft.isChanged && draft.text.isNotBlank() && length.fits, isWorking = isSaving)
            }
        },
        snackbar = snackbar,
    ) { inside ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(inside)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Space.side, vertical = Space.close),
        ) {
            Field(
                words,
                draft.hint?.words() ?: stringResource(R.string.note),
                Modifier.focusRequester(requester).heightIn(min = 136.dp),
                labelShown = draft.hint != null,
                support = stringResource(R.string.one_of_all, "${length.bytes}", "${length.most}").takeIf { length.bytes * 5 >= length.most * 4 },
                error = if (length.fits) null else stringResource(R.string.note_too_long),
                severalLines = true,
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            )

            if (!draft.isNew) {
                ActRow(
                    stringResource(R.string.delete_coach_note),
                    Design.drawable.delete,
                    RowPlace.Alone,
                    acts.onDelete,
                    Modifier.padding(top = Space.side),
                    destroys = true,
                )
            }
        }
    }
}
