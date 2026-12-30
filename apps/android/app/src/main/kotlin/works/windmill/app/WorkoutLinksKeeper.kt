package works.windmill.app

import java.time.Instant
import works.windmill.core.AppEvent
import works.windmill.core.DoorCall
import works.windmill.core.HeardLink
import works.windmill.core.LinkEnd as StoredLinkEnd
import works.windmill.core.LinkTrouble as StoredLinkTrouble
import works.windmill.core.hearWorkoutLink
import works.windmill.core.hearWorkoutLinkRevoked
import works.windmill.core.revokeWorkoutLinkCall
import works.windmill.core.workoutLinkCall
import works.windmill.gym.sharing.LinkEnd
import works.windmill.gym.sharing.LinkTrouble
import works.windmill.gym.sharing.WorkoutLink
import works.windmill.gym.sharing.WorkoutLinks
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.SessionVault

// The links of workouts, which the gym's service makes and ends for the account that holds them.
class WorkoutLinksKeeper(network: Network, private val vault: SessionVault, tell: (AppEvent) -> Unit) : WorkoutLinks {
    private val calls = ServiceCalls(network, tell)

    override suspend fun make(account: String, workout: String) = ask(account, workoutLinkCall(workout), ::hearWorkoutLink)

    override suspend fun revoke(account: String, workout: String) = ask(account, revokeWorkoutLinkCall(workout), ::hearWorkoutLinkRevoked)

    private suspend fun ask(account: String, call: DoorCall?, hear: (UShort?, ByteArray) -> HeardLink): LinkEnd {
        val asking = checkNotNull(call) { "a workout of Kotlin's has no name of a workout's" }

        return asking.use {
            val session = when (val holding = vault.holding(account)) {
                is Holding.Kept -> holding.credential
                Holding.Nothing -> return LinkEnd.NotDone(LinkTrouble.SignedOut)
                Holding.Unknown -> return LinkEnd.NotDone(LinkTrouble.Failed)
            }

            calls.carry(it, session) { status, body -> hear(status, body).let { heard -> heard.end.told() to heard.failure } }
        }
    }
}

private fun StoredLinkEnd.told(): LinkEnd = when (this) {
    is StoredLinkEnd.Made -> link.use { LinkEnd.Made(WorkoutLink(it.address(), Instant.ofEpochMilli(it.endsAtMs()))) }
    StoredLinkEnd.Revoked -> LinkEnd.Revoked
    is StoredLinkEnd.NotDone -> LinkEnd.NotDone(
        when (why) {
            StoredLinkTrouble.SIGNED_OUT -> LinkTrouble.SignedOut
            StoredLinkTrouble.NO_WORKOUT -> LinkTrouble.NoWorkout
            StoredLinkTrouble.NO_CONNECTION -> LinkTrouble.NoConnection
            StoredLinkTrouble.FAILED -> LinkTrouble.Failed
        },
    )
}
