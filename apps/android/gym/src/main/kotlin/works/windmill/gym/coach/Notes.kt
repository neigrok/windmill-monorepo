package works.windmill.gym.coach

import kotlinx.serialization.Serializable

// Something the person wrote for Coach to remember. It is written as one text, whose first line names it.
data class Note(val id: String, val title: String, val body: String, val text: String)

interface Notes {
    // Whether every note is here. Until it is, nobody can say that there is none.
    val isWhole: Boolean

    // In the order they weigh with Coach.
    val all: List<Note>
    val most: Int
    val hasRoom: Boolean
}

// What a new note may be about, for one who has none yet.
enum class NoteHint { Manner, Goal }

// A note as it is typed, over the text it was opened with, or over none where it is new.
@Serializable
data class NoteDraft(val id: String, val opened: String?, val text: String, val hint: NoteHint? = null) {
    val isNew get() = opened == null
    val isChanged get() = text != opened.orEmpty()

    companion object {
        fun new(id: String, hint: NoteHint?) = NoteDraft(id, opened = null, text = "", hint)

        fun over(note: Note) = NoteDraft(note.id, opened = note.text, text = note.text)
    }
}

// What is typed beside what a note may hold. Of the text only what a save counts is measured.
data class NoteLength(val bytes: Int, val most: Int, val fits: Boolean)

// Why a note is not kept as it is.
enum class NoteRefusal { Blank, TooLong, Full, ChangedElsewhere, Gone, Other }
