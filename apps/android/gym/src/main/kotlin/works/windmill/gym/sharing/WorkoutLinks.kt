package works.windmill.gym.sharing

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

// What anybody reads one workout by until it ends. It is no data class, since nothing may print its address.
class WorkoutLink(val address: String, val endsAt: Instant)

// The links of an account's workouts. The service makes them and ends them, and the phone keeps none.
interface WorkoutLinks {
    // A workout has one at a time, so asked for again it is the same one.
    suspend fun make(account: String, workout: String): LinkEnd

    suspend fun revoke(account: String, workout: String): LinkEnd
}

sealed interface LinkEnd {
    data class Made(val link: WorkoutLink) : LinkEnd

    data object Revoked : LinkEnd

    // The link stands as it did.
    data class NotDone(val why: LinkTrouble) : LinkEnd
}

enum class LinkTrouble {
    // The service takes the session no more.
    SignedOut,

    // The account does not hold the workout, or not yet.
    NoWorkout,
    NoConnection,
    Failed,
}

// The workout whose sheet is open, and what its person was told of its link since.
data class SharedWorkout(
    val id: String,

    // Whose link it is, once anybody has asked for it.
    val account: String? = null,
    val link: LinkStands = LinkStands.Unasked,
    val isUnderWay: Boolean = false,
    val trouble: LinkTrouble? = null,
) {
    // What was told to one account is nothing to another.
    fun toldTo(account: String?) = if (this.account == account) this else SharedWorkout(id, account)
}

sealed interface LinkStands {
    data object Unasked : LinkStands

    data class Live(val link: WorkoutLink, val isCopied: Boolean = false) : LinkStands

    data object Revoked : LinkStands
}

// From the sheet's opening to its closing. It outlives the screen, and lives on the main thread.
class LinkWork(private val links: WorkoutLinks, private val scope: CoroutineScope) {
    var shared by mutableStateOf<SharedWorkout?>(null)
        private set

    fun share(workout: String) {
        shared = SharedWorkout(workout)
    }

    fun close() {
        shared = null
    }

    fun getLink(account: String) = ask(account) { links.make(account, it) }

    fun revokeLink(account: String) = ask(account) { links.revoke(account, it) }

    fun copied() {
        val live = shared?.link as? LinkStands.Live ?: return
        shared = shared?.copy(link = live.copy(isCopied = true))
    }

    fun forgetTrouble() {
        shared = shared?.copy(trouble = null)
    }

    // What is asked goes on where the sheet is closed meanwhile, but is told to nobody then.
    private fun ask(account: String, call: suspend (workout: String) -> LinkEnd) {
        val asked = shared?.toldTo(account)?.copy(isUnderWay = true, trouble = null) ?: return
        shared = asked

        scope.launch {
            val end = call(asked.id)
            if (shared !== asked) return@launch

            val told = asked.copy(isUnderWay = false)
            shared = when (end) {
                is LinkEnd.Made -> told.copy(link = LinkStands.Live(end.link))
                LinkEnd.Revoked -> told.copy(link = LinkStands.Revoked)
                is LinkEnd.NotDone -> told.copy(trouble = end.why)
            }
        }
    }
}

// What only an account can give sharing.
class LinkSeat(
    // None while nobody is signed in, or has to do so again.
    val account: String? = null,
    // A sign-in lies over the room, or a question that it ends with.
    val isCovered: Boolean = false,
    val onSignIn: () -> Unit = {},
)

class WorkoutSharing(val work: LinkWork, val seat: LinkSeat) {
    val shared: SharedWorkout? get() = work.shared?.toldTo(seat.account)
}
