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

// So many messages are shown at first, and so many more each time that a reader comes near the oldest of them.
internal const val MESSAGES_AT_ONCE = 16

// The conversation in sight and what lies over it. Android keeps it for an app it has ended, by these names.
@Serializable
data class OpenCoach(
    // None is a conversation that has not begun.
    val conversation: String? = null,
    val messages: Int = MESSAGES_AT_ONCE,

    // Whether it lies over the workout, where no tabs are.
    val isOverWorkout: Boolean = false,
    val isHistory: Boolean = false,

    // The answer whose steps are shown, the one whose words can be selected, and a picture that fills the screen.
    val steps: String? = null,
    val selecting: String? = null,
    val photo: String? = null,

    // The proposal that is reviewed, and whether what it removes is asked about.
    val review: ProposalId? = null,
    val isRemovalAsked: Boolean = false,

    // The notes, the one that is written, and one that is asked about before it is deleted.
    val isNotes: Boolean = false,
    val note: NoteDraft? = null,
    val deletingNote: String? = null,

    // The conversation that is asked about before it is deleted.
    val deleting: String? = null,

    // The answer that is reported, and why it did not come through the last time.
    val report: OpenReport? = null,
)

@Serializable
data class OpenReport(val answer: String, val trouble: ReportTrouble? = null)

@Stable
class CoachPages(kept: OpenCoach = OpenCoach()) {
    var open by mutableStateOf(kept)
        private set

    val isAnyOpen
        get() = open.isOverWorkout || open.isHistory || open.isNotes || open.photo != null || open.review != null || open.note != null

    fun openConversation(id: String?) {
        open = OpenCoach(id, isOverWorkout = open.isOverWorkout)
    }

    // Where the question of a new chat has gone. Whoever went on to another conversation stays there.
    fun beginConversation(id: String) {
        if (open.conversation == null) open = open.copy(conversation = id, messages = MESSAGES_AT_ONCE)
    }

    // The conversation in sight is no longer there. What was read of it closes with it, and what lies over it stays.
    fun dropConversation() {
        open = open.copy(
            conversation = null,
            messages = MESSAGES_AT_ONCE,
            steps = null,
            selecting = null,
            photo = null,
            report = null,
            deleting = open.deleting?.takeIf { it != open.conversation },
        )
    }

    fun showOlder() {
        open = open.copy(messages = open.messages + MESSAGES_AT_ONCE)
    }

    fun openOverWorkout() {
        open = open.copy(isOverWorkout = true)
    }

    fun openHistory() {
        open = open.copy(isHistory = true, selecting = null)
    }

    fun openSteps(answer: String) {
        open = open.copy(steps = answer)
    }

    fun closeSteps() {
        open = open.copy(steps = null)
    }

    fun select(answer: String?) {
        open = open.copy(selecting = answer)
    }

    fun openPhoto(id: String) {
        open = open.copy(photo = id)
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
        open = open.copy(isNotes = true, selecting = null)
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

    fun ask(conversation: String?) {
        open = open.copy(deleting = conversation)
    }

    fun openReport(answer: String) {
        open = open.copy(report = OpenReport(answer))
    }

    // It came through, or it did not. Whoever closed it, or reports another answer by now, is left alone.
    fun endReport(answer: String, trouble: ReportTrouble?) {
        if (open.report?.answer == answer) open = open.copy(report = trouble?.let { OpenReport(answer, it) })
    }

    fun closeReport() {
        open = open.copy(report = null)
    }

    // One page of Coach's at a time, from the top.
    fun goBack() {
        open = when {
            open.photo != null -> open.copy(photo = null)
            open.review != null -> open.copy(review = null, isRemovalAsked = false)
            open.note != null -> open.copy(note = null, deletingNote = null)
            open.isNotes -> open.copy(isNotes = false)
            open.isHistory -> open.copy(isHistory = false)
            else -> open.copy(isOverWorkout = false)
        }
    }

    fun leaveWorkout() {
        open = open.copy(isOverWorkout = false)
    }

    // Down to the conversation, for something that is asked for from outside the app. Words that are typed stay.
    fun closePages() {
        open = OpenCoach(open.conversation, open.messages, note = open.note?.takeIf(NoteDraft::isChanged))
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
