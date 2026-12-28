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

    // The conversation that is asked about before it is deleted.
    val deleting: String? = null,
)

@Stable
class CoachPages(kept: OpenCoach = OpenCoach()) {
    var open by mutableStateOf(kept)
        private set

    val isAnyOpen get() = open.isOverWorkout || open.isHistory || open.photo != null || open.review != null

    fun openConversation(id: String?) {
        open = OpenCoach(id, isOverWorkout = open.isOverWorkout)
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

    fun ask(conversation: String?) {
        open = open.copy(deleting = conversation)
    }

    // One page of Coach's at a time, from the top.
    fun goBack() {
        open = when {
            open.photo != null -> open.copy(photo = null)
            open.review != null -> open.copy(review = null, isRemovalAsked = false)
            open.isHistory -> open.copy(isHistory = false)
            else -> open.copy(isOverWorkout = false)
        }
    }

    fun leaveWorkout() {
        open = open.copy(isOverWorkout = false)
    }

    // Down to the conversation, for something that is asked for from outside the app.
    fun closePages() {
        open = open.copy(isOverWorkout = false, isHistory = false, steps = null, photo = null, deleting = null, review = null, isRemovalAsked = false)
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
