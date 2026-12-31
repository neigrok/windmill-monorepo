package works.windmill.roadmap.kept

import kotlinx.coroutines.flow.Flow
import works.windmill.design.over.ReportTrouble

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

    // From then on the account opens nothing that the person shows who made the roadmap, or all of it again.
    suspend fun put(block: Block): BlockEnd

    // Whether the account blocked somebody by this very roadmap. Of another one of theirs nobody is told, and where the
    // service says nothing, it did not.
    suspend fun isBlocked(roadmap: String): Boolean

    // How many letters a person may add to a report.
    val reportLetters: Int

    // Tells Windmill about a roadmap, without saying who does. None where it came through.
    suspend fun report(report: RoadmapReport): ReportTrouble?
}

// A roadmap's address, and the step of it that it names.
data class RoadmapLink(val roadmap: String, val step: String? = null)

sealed interface ForkEnd {
    // It is on its way into the person's roadmaps, under the name it was given.
    data class Made(val copyId: String) : ForkEnd

    // Only its person can go on, by signing in once more.
    data object SignedOut : ForkEnd

    // There is no such roadmap, or this person may not open it, and asking once more changes nothing.
    data object NoSource : ForkEnd

    // None is made under that name.
    data object Refused : ForkEnd

    // Nobody knows whether it is made. Asked for once more under the same name, it is made once.
    data object Unknown : ForkEnd
}

// A copy that was asked for, and what came of it. None as long as nothing has. Two that say the same are two, and each is
// heard, so this is no data class.
class Fork(val copyId: String, val end: ForkEnd? = null)

// The person who made a roadmap is to be blocked, or no longer.
data class Block(val roadmap: String, val isBlocked: Boolean)

enum class BlockEnd {
    Done,

    // Only its person can go on, by signing in once more.
    SignedOut,

    // The account has blocked as many as it can.
    NoRoom,
    NoConnection,

    // The service said no, or something that is no answer. Everything is as it was.
    NotDone,
}

data class RoadmapReport(val roadmap: String, val words: String)
