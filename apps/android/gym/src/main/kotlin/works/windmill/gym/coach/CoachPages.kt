package works.windmill.gym.coach

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.setValue
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.serialization.Serializable
import works.windmill.coach.BroughtWords
import works.windmill.coach.FieldKey
import works.windmill.coach.OpenTalk
import works.windmill.coach.TalkPages

// The conversation in sight and what lies over it. Android keeps it for an app it has ended, by these names.
@Serializable
data class OpenCoach(
    val talk: OpenTalk = OpenTalk(),

    // Whether it lies over the workout, where no tabs are.
    val isOverWorkout: Boolean = false,

    // The proposal that is reviewed, and whether what it removes is asked about.
    val review: ProposalId? = null,
    val isRemovalAsked: Boolean = false,

    // The notes, the one that is written, and one that is asked about before it is deleted.
    val isNotes: Boolean = false,
    val note: NoteDraft? = null,
    val deletingNote: String? = null,
)

@Stable
class CoachPages(kept: OpenCoach = OpenCoach()) : TalkPages {
    var open by mutableStateOf(kept)
        private set

    val isAnyOpen
        get() = open.isOverWorkout || open.talk.isUnderPage || open.isNotes || open.review != null || open.note != null

    override val talk get() = open.talk

    override fun turn(change: OpenTalk.() -> OpenTalk) {
        open = open.copy(talk = open.talk.change())
    }

    override fun show(conversation: String?) = turn { OpenTalk.opened(conversation) }

    // A new chat that begins with these words.
    fun bring(words: BroughtWords) = turn { OpenTalk(brought = words) }

    // Of all new chats there is one field.
    override fun begun(field: FieldKey, conversation: String) = turn { begun(conversation) }

    fun openOverWorkout() {
        open = open.copy(isOverWorkout = true)
    }

    fun openReview(proposal: ProposalId) {
        open = open.copy(review = proposal, isRemovalAsked = false)
    }

    fun closeReview() {
        open = open.copy(review = null, isRemovalAsked = false)
    }

    fun askRemoval(isAsked: Boolean) {
        open = open.copy(isRemovalAsked = isAsked)
    }

    fun openNotes() {
        open = open.copy(talk = open.talk.copy(selecting = null), isNotes = true)
    }

    // The draft of a note, as it is opened and with each sign that is typed.
    fun write(note: NoteDraft) {
        open = open.copy(note = note)
    }

    fun closeNote() {
        open = open.copy(note = null, deletingNote = null)
    }

    fun askDeleteNote(id: String?) {
        open = open.copy(deletingNote = id)
    }

    // One page of Coach's at a time, from the top.
    fun goBack() {
        open = when {
            open.talk.photo != null -> open.copy(talk = open.talk.back())
            open.review != null -> open.copy(review = null, isRemovalAsked = false)
            open.note != null -> open.copy(note = null, deletingNote = null)
            open.isNotes -> open.copy(isNotes = false)
            open.talk.isHistory -> open.copy(talk = open.talk.back())
            else -> open.copy(isOverWorkout = false)
        }
    }

    fun leaveWorkout() {
        open = open.copy(isOverWorkout = false)
    }

    // Down to the conversation, for something that is asked for from outside the app. Words that are typed stay.
    fun closePages() {
        open = OpenCoach(OpenTalk(open.talk.conversation, open.talk.messages), note = open.note?.takeIf(NoteDraft::isChanged))
    }

    companion object {
        val Saver = Saver<CoachPages, SavedState>(
            save = { pages -> encodeToSavedState(OpenCoach.serializer(), pages.open) },
            restore = { kept ->
                try {
                    CoachPages(decodeFromSavedState(OpenCoach.serializer(), kept))
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )
    }
}
