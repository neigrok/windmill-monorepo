package works.windmill.app

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import works.windmill.app.account.Person
import works.windmill.coach.AskedActs
import works.windmill.core.AppEvent
import works.windmill.core.BlockedRoadmap
import works.windmill.core.BlockedRoadmaps
import works.windmill.core.blockedPeopleCall
import works.windmill.core.hearBlockedPeople
import works.windmill.roadmap.kept.Block
import works.windmill.roadmap.kept.BlockEnd
import works.windmill.roadmap.kept.SharedRoadmaps
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.SessionVault

// The people whom an account has blocked, as the service said last. It is in memory alone, and they are asked for some at a
// time.
@Stable
class BlockedPeopleKeeper(
    network: Network,
    private val vault: SessionVault,
    private val shared: SharedRoadmaps,
    tell: (AppEvent) -> Unit,
    scope: CoroutineScope,
) {
    // What came of an unblocking, by the roadmap that its person was blocked by.
    data class Unblocked(val roadmap: String, val end: BlockEnd)

    private val calls = ServiceCalls(network, tell)

    // One question or act after another, so that no older answer brings back whoever was unblocked meanwhile.
    private val turns = Mutex()
    private var account by mutableStateOf<String?>(null)
    private var heard by mutableStateOf<BlockedRoadmaps?>(null)

    var isUnread by mutableStateOf(false)
        private set

    val unblocks = AskedActs<String, Unblocked>(scope)

    // None as long as nobody has said it.
    fun known(person: Person): BlockedRoadmaps? = heard?.takeIf { person.account == account }

    // Whoever comes to a page that shows them, or back to one, hears how it stands now. What was heard before stands until
    // then, and where nobody answers.
    suspend fun read(person: Person) = turns.withLock {
        turnTo(person)
        val said = ask(person, after = 0u)
        if (person.account != account) return@withLock

        isUnread = said == null
        if (said != null) heard = said
    }

    // Those who come after the ones that are here. A person who was blocked meanwhile has moved them all on by one.
    suspend fun readMore(person: Person) = turns.withLock {
        val before = known(person) ?: return@withLock
        val said = ask(person, after = before.roadmaps.size.toULong()) ?: return@withLock
        if (person.account != account) return@withLock

        val here = before.roadmaps.map(BlockedRoadmap::id).toSet()
        heard = BlockedRoadmaps(before.roadmaps + said.roadmaps.filterNot { it.id in here }, said.count)
    }

    fun unblock(roadmap: String) = unblocks.ask(roadmap) {
        turns.withLock {
            val end = shared.put(Block(roadmap, isBlocked = false))
            if (end == BlockEnd.Done) heard = heard?.without(roadmap)
            Unblocked(roadmap, end)
        }
    }

    // Whoever signs out takes them along.
    fun forget() {
        account = null
        heard = null
        isUnread = false
    }

    private fun turnTo(person: Person) {
        if (person.account == account) return

        forget()
        account = person.account
    }

    private suspend fun ask(person: Person, after: ULong): BlockedRoadmaps? {
        val session = (vault.holding(person.account) as? Holding.Kept)?.credential ?: return null

        return blockedPeopleCall(after).use { call ->
            calls.carry(call, session) { status, body -> hearBlockedPeople(status, body).let { it.blocked to it.failure } }
        }
    }

    private fun BlockedRoadmaps.without(roadmap: String): BlockedRoadmaps {
        val left = roadmaps.filterNot { it.id == roadmap }

        return BlockedRoadmaps(left, count - (roadmaps.size - left.size).toULong())
    }
}
