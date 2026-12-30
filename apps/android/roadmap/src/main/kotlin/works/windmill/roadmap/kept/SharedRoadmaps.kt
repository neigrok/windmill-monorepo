package works.windmill.roadmap.kept

import kotlinx.coroutines.flow.Flow

// The roadmaps that somebody else shows to whoever has their links. None of them is ever among a person's own.
interface SharedRoadmaps {
    // Where these words lead that are the address of a roadmap. None where they are the address of none.
    suspend fun addressed(words: String): RoadmapLink?

    // One as it stands, for as long as it is looked at. Nothing of it stays here afterwards.
    fun seen(roadmap: String): Flow<Opening>

    // The same, and how far its owner is, which it waits for. Where nobody says so, the steps are as they were planted.
    fun seenWithProgress(roadmap: String): Flow<Opening>

    // Has the service make a copy, which is the person's own, under a name from `RoadmapStore.newRoadmapId`.
    suspend fun fork(roadmap: String, copyId: String): ForkEnd
}

// A roadmap's address, and the step of it that it names.
data class RoadmapLink(val roadmap: String, val step: String? = null)

sealed interface ForkEnd {
    // It is on its way into the person's roadmaps, under the name it was given.
    data class Made(val copyId: String) : ForkEnd

    // Only its person can go on, by signing in once more.
    data object SignedOut : ForkEnd

    // None is made under that name.
    data object Refused : ForkEnd

    // Nobody knows whether it is made. Asked for once more under the same name, it is made once.
    data object Unknown : ForkEnd
}

// A copy that was asked for, and what came of it. None as long as nothing has.
data class Fork(val copyId: String, val end: ForkEnd? = null)
