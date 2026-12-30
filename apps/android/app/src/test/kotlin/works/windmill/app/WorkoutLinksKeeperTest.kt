package works.windmill.app

import java.io.File
import java.time.Instant
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.gym.sharing.LinkEnd
import works.windmill.gym.sharing.LinkTrouble
import works.windmill.system.Credential
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.Session
import works.windmill.system.SessionVault

class WorkoutLinksKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private fun answer(status: Int, body: String = "") = ServiceAnswer(status, body.toByteArray())

    private fun told(end: LinkEnd): Any = when (end) {
        is LinkEnd.Made -> end.link.address to end.link.endsAt
        LinkEnd.Revoked -> end
        is LinkEnd.NotDone -> end.why
    }

    @Test
    fun `a link is asked for and ended with the session of the account it is for, and each failure is told of`() = runBlocking {
        val link = """{"token":"link-1","url":"https://windmill.works/#/gym/shared/link-1","expiresAt":3000}"""
        val network = PlayedAnswers(
            answer(200, link),
            answer(204),
            answer(404, """{"code":"unknown-record"}"""),
            null,
            answer(200, "a page of the network's"),
            answer(401),
        )
        val events = mutableListOf<AppEvent>()
        val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        vault.keep(Session("John Doe", Credential("John's session")))
        val keeper = WorkoutLinksKeeper(network, vault, events::add)

        val ends = listOf(
            keeper.make("John Doe", "workout-1"),
            keeper.revoke("John Doe", "workout-1"),
            keeper.make("John Doe", "workout-1"),
            keeper.make("John Doe", "workout-1"),
            keeper.make("John Doe", "workout-1"),
            keeper.revoke("John Doe", "workout-1"),
            keeper.make("Jane Doe", "workout-1"),
        )

        val expected = listOf(
            "https://windmill.works/#/gym/shared/link-1" to Instant.ofEpochMilli(3000),
            LinkEnd.Revoked,
            LinkTrouble.NoWorkout,
            LinkTrouble.NoConnection,
            LinkTrouble.Failed,
            LinkTrouble.SignedOut,
            LinkTrouble.SignedOut,
        )
        assertEquals(expected, ends.map(::told))

        val make = "POST /gym/v1/sessions/workout-1/share John's session "
        val revoke = "DELETE /gym/v1/sessions/workout-1/share John's session null"
        assertEquals(listOf(make, revoke, make, make, make, revoke), network.asked)

        val failures = events.map { it as AppEvent.ApiRequestFailed }.map { Triple(it.operation, it.failure, it.status?.toInt()) }
        assertEquals(
            listOf(
                Triple(ApiOperation.SHARE_WORKOUT, ApiFailure.HTTP, 404),
                Triple(ApiOperation.SHARE_WORKOUT, ApiFailure.TRANSPORT, null),
                Triple(ApiOperation.SHARE_WORKOUT, ApiFailure.DECODE, 200),
                Triple(ApiOperation.REVOKE_WORKOUT_LINK, ApiFailure.HTTP, 401),
            ),
            failures,
        )
    }
}
