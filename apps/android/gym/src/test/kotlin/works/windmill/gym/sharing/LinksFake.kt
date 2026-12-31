package works.windmill.gym.sharing

import java.time.Instant
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope

// A service in memory that makes a link and ends it, or answers as a test says.
class LinksFake(private val endsAt: Instant) : WorkoutLinks {
    val asked = mutableListOf<String>()

    // What stands against the next asks, and what they wait for.
    var trouble: LinkTrouble? = null
    var answersOnce: CompletableDeferred<Unit>? = null

    private var made = 0

    override suspend fun make(account: String, workout: String): LinkEnd = answer("make $workout of $account") {
        made++
        LinkEnd.Made(WorkoutLink("https://windmill.works/#/gym/shared/link-$made", endsAt))
    }

    override suspend fun revoke(account: String, workout: String): LinkEnd = answer("revoke $workout of $account") { LinkEnd.Revoked }

    private suspend fun answer(call: String, end: () -> LinkEnd): LinkEnd {
        asked += call
        answersOnce?.await()

        return trouble?.let(LinkEnd::NotDone) ?: end()
    }
}

// For a log whose workouts nobody shares.
fun sharesNothing(scope: CoroutineScope) = WorkoutSharing(LinkWork(LinksFake(Instant.EPOCH), scope), LinkSeat())
