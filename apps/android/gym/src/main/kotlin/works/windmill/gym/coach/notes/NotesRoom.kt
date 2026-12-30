package works.windmill.gym.coach.notes

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.pages.whileOpen
import works.windmill.gym.R
import works.windmill.gym.coach.CoachPlace
import works.windmill.gym.coach.CoachWork
import works.windmill.gym.coach.Ended
import works.windmill.gym.coach.NoteDraft
import works.windmill.gym.coach.NoteRefusal
import works.windmill.gym.coach.read

@Composable
internal fun CoachNotesPage(place: CoachPlace) {
    val pages = place.pages
    val work = place.coach.work
    val read = read(place.talks, "notes", place.open.isNotes) { notes() }

    NotesPage(
        read,
        NotesActs(
            onOpen = { pages.write(NoteDraft.over(it)) },
            onNew = { hint -> work.begin(hint, pages::write) },
            onMove = work::move,
            onDelete = pages::askDeleteNote,
            onReadAgain = place.talk.work::readAgain,
            onBack = pages::goBack,
        ),
        place.talk.snackbar,
    )
}

@Composable
internal fun CoachNotePage(place: CoachPlace) {
    val draft = whileOpen(place.open.note) ?: return
    val pages = place.pages
    val work = place.coach.work

    NoteEditor(
        draft,
        onChange = pages::write,
        work.length(draft.text),
        isSaving = work.isKeeping(draft.id),
        NoteEditorActs(
            onSave = { work.keep(draft) },
            onDelete = { pages.askDeleteNote(draft.id) },
            onClose = pages::closeNote,
        ),
        place.talk.snackbar,
    )
}

@Composable
internal fun DeleteNoteQuestion(place: CoachPlace) {
    val note = place.open.deletingNote ?: return
    val pages = place.pages

    Dialog(
        stringResource(R.string.delete_coach_note_question),
        yes = Answer(stringResource(R.string.delete_coach_note), destroys = true) {
            pages.askDeleteNote(null)
            place.coach.work.deleteNote(note)
        },
        onNo = { pages.askDeleteNote(null) },
        text = stringResource(Design.string.cannot_undo_this),
        no = stringResource(Design.string.cancel),
    )
}

// What a person must be told of a note that is not kept, moved or deleted.
@Composable
internal fun CoachWork.Outcome.OfNote.told(): String? = when (end) {
    Ended.Done -> null
    Ended.NotWritten -> stringResource(R.string.gym_not_saved)
    is Ended.Refused -> when (end.why) {
        NoteRefusal.TooLong -> stringResource(R.string.note_too_long)
        NoteRefusal.Full -> stringResource(R.string.ten_notes_of_ten)
        NoteRefusal.ChangedElsewhere -> stringResource(R.string.changed_elsewhere)
        NoteRefusal.Gone -> stringResource(R.string.note_is_gone)
        NoteRefusal.Blank, NoteRefusal.Other -> stringResource(R.string.gym_not_saved)
    }
}
