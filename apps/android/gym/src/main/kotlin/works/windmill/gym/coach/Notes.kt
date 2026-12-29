package works.windmill.gym.coach

// Something the person wrote for Coach to remember. It is written as one text, whose first line names it.
data class Note(val id: String, val title: String, val body: String, val text: String)

// What is typed beside what a note may hold. Of the text only what a save counts is measured.
data class NoteLength(val bytes: Int, val most: Int, val fits: Boolean)

// Why a note is not kept as it is.
enum class NoteRefusal { Blank, TooLong, Full, ChangedElsewhere, Gone, Other }
