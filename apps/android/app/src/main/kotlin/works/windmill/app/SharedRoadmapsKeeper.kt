package works.windmill.app

import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import works.windmill.core.Device
import works.windmill.core.ForkEnd as StoredForkEnd
import works.windmill.core.LaneName
import works.windmill.core.SharedRoadmap as StoredSharedRoadmap
import works.windmill.core.Turn
import works.windmill.core.forkCall
import works.windmill.core.hearFork
import works.windmill.core.roadmapAddress
import works.windmill.journal.wellFormed
import works.windmill.roadmap.kept.ForkEnd
import works.windmill.roadmap.kept.SharedRoadmap
import works.windmill.roadmap.kept.SharedRoadmaps
import works.windmill.system.Holding
import works.windmill.system.SessionVault

// The roadmaps that others show. The phone's store holds one for as long as somebody looks at it, with an account or without,
// and the service makes copies for whoever is signed in.
class SharedRoadmapsKeeper(
    private val phone: PhoneDevice,
    private val calls: ServiceCalls,
    private val vault: SessionVault,
    private val account: () -> String?,
) : SharedRoadmaps {
    private val lane = phone.lane(LaneName.ROADMAP)

    // How often the store has told of a change.
    private val changes = MutableStateFlow(0)

    fun readAgain() = changes.update { it + 1 }

    override suspend fun addressed(words: String): String? = lane.ask { roadmapAddress(wellFormed(words))?.roadmap }

    // However it ends, it is let go of as often as it was followed.
    override fun seen(roadmap: String): Flow<SharedRoadmap> = flow {
        withContext(NonCancellable) { tell { it.followRoadmap(roadmap) } }

        try {
            changes.collect {
                val read = lane.ask { it.sharedRoadmap(roadmap) }
                phone.tell(read.turn)
                read.roadmap?.let { emit(shown(it)) }
            }
        } finally {
            withContext(NonCancellable) { tell { it.letGoOfRoadmap(roadmap) } }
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
}

private fun shown(held: StoredSharedRoadmap): SharedRoadmap = when (held) {
    is StoredSharedRoadmap.Readable -> SharedRoadmap.Readable(held.title?.ifBlank { null })
    is StoredSharedRoadmap.OnItsWay -> SharedRoadmap.OnItsWay(shownAwaits(held.awaits))
    StoredSharedRoadmap.Missing -> SharedRoadmap.Missing
}
