package works.windmill.app

import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import works.windmill.core.AppEvent
import works.windmill.core.Device
import works.windmill.core.ForkEnd as StoredForkEnd
import works.windmill.core.LaneName
import works.windmill.core.OwnersProgress
import works.windmill.core.Turn
import works.windmill.core.forkCall
import works.windmill.core.hearFork
import works.windmill.core.hearOwnersProgress
import works.windmill.core.ownersProgressCall
import works.windmill.core.roadmapAddress
import works.windmill.journal.wellFormed
import works.windmill.roadmap.kept.ForkEnd
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.RoadmapLink
import works.windmill.roadmap.kept.SharedRoadmaps
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.SessionVault

// The roadmaps that others show. The phone's store holds one for as long as somebody looks at it, with an account or without,
// and the service makes copies for whoever is signed in.
class SharedRoadmapsKeeper(
    private val phone: PhoneDevice,
    private val shelf: StoredRoadmap,
    network: Network,
    private val vault: SessionVault,
    tell: (AppEvent) -> Unit,
    private val account: () -> String?,
) : SharedRoadmaps {
    private val lane = phone.lane(LaneName.ROADMAP)
    private val calls = ServiceCalls(network, tell, longestAnswer = LONGEST_ANSWER)

    // How often the store has told of a change.
    private val changes = MutableStateFlow(0)

    fun readAgain() = changes.update { it + 1 }

    override suspend fun addressed(words: String): RoadmapLink? =
        lane.ask { roadmapAddress(wellFormed(words)) }?.let { RoadmapLink(it.roadmap, it.step) }

    // However it ends, it is let go of as often as it was followed.
    override fun seen(roadmap: String): Flow<Opening> = flow {
        withContext(NonCancellable) { tell { it.followRoadmap(roadmap) } }

        try {
            changes.collect { emit(shelf.openShared(roadmap, progress = null)) }
        } finally {
            withContext(NonCancellable) { tell { it.letGoOfRoadmap(roadmap) } }
        }
    }

    // The service is asked once, as the roadmap comes in. Whatever it says, no later change waits for it.
    override fun seenWithProgress(roadmap: String): Flow<Opening> = flow {
        var isAsked = false
        var progress: OwnersProgress? = null

        seen(roadmap).collect { opening ->
            if (opening is Opening.Read && !isAsked) {
                isAsked = true
                progress = progress(roadmap)
            }
            emit(if (progress == null) opening else shelf.openShared(roadmap, progress))
        }
    }

    // Nobody has to be signed in for it, and the service is not told who asks.
    private suspend fun progress(roadmap: String): OwnersProgress? {
        val call = checkNotNull(ownersProgressCall(roadmap)) { "a roadmap of Kotlin's has no name of a roadmap's" }

        return call.use { asking ->
            calls.carry(asking, session = null) { status, body -> hearOwnersProgress(status, body).let { it.progress to it.failure } }
        }
    }

    override suspend fun fork(roadmap: String, copyId: String): ForkEnd {
        val session = when (val holding = account()?.let { vault.holding(it) }) {
            is Holding.Kept -> holding.credential
            Holding.Nothing, null -> return ForkEnd.SignedOut
            Holding.Unknown -> return ForkEnd.Unknown
        }
        val call = checkNotNull(forkCall(roadmap, copyId)) { "a roadmap of Kotlin's has no name of a roadmap's" }

        val end = call.use { fork ->
            calls.carry(fork, session) { status, body -> hearFork(copyId, status, body).let { it.end to it.failure } }
        }
        return when (end) {
            is StoredForkEnd.Made -> ForkEnd.Made(end.id)
            StoredForkEnd.SignedOut -> ForkEnd.SignedOut
            StoredForkEnd.Refused -> ForkEnd.Refused
            StoredForkEnd.Unknown -> ForkEnd.Unknown
        }
    }

    private suspend fun tell(word: (Device) -> Turn) = phone.tell(lane.ask(word))

    private companion object {
        // Of every step of the largest roadmap there may be, the service says how far its owner is with it.
        const val LONGEST_ANSWER = 4L * 1024 * 1024
    }
}
