package works.windmill.gym.coach

import java.time.LocalDate

// What only the network and an account can give Coach. The app passes none of it until step 27 of android.md §12: an act
// that is none has no button.
class CoachCalls(
    val stands: CoachStands = CoachStands.Open,
    val isSignedIn: Boolean = false,

    // Why the last question was not taken.
    val refusal: CoachRefusal? = null,

    // Asks what is kept in the field of a conversation, or begins one with it where none is named.
    val onSend: ((conversation: String?) -> Unit)? = null,
    val onStop: (() -> Unit)? = null,
    val onSignIn: (() -> Unit)? = null,
    val onWindmillOne: (() -> Unit)? = null,
    val onKeepRoutines: (() -> Unit)? = null,
)

// While the account changes a question waits in its field. A Windmill may have no Coach at all.
enum class CoachStands { Open, AccountChanges, Absent }

sealed interface CoachRefusal {
    // The day the allowance is whole again, where it is known.
    data class AllowanceUsed(val until: LocalDate?) : CoachRefusal
}
