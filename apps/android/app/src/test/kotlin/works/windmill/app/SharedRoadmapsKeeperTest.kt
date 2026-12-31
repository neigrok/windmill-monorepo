package works.windmill.app

import java.io.File
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.account.AccountDoors
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.app.syncing.Sessions
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.Heard
import works.windmill.core.LaneName
import works.windmill.design.over.ReportTrouble
import works.windmill.roadmap.kept.Block
import works.windmill.roadmap.kept.BlockEnd
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.ForkEnd
import works.windmill.roadmap.kept.NewRoadmap
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapLink
import works.windmill.roadmap.kept.RoadmapReport
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.Session
import works.windmill.system.SessionVault

class SharedRoadmapsKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private object ShutSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = throw IOException()
    }

    // Hears who asks for what, and says how far an owner is, which the played services do not know, or gives no answer to it.
    private class HeardNetwork(private val network: Network, var progress: String?) : Network by network {
        val speakers = mutableSetOf<String?>()
        var progressAsks = 0
            private set

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            speakers += request.credential?.token
            if (!request.path.endsWith("/progress")) return network.send(request)

            progressAsks += 1
            return progress?.let { ServiceAnswer(200, it.toByteArray()) }
        }
    }

    private fun vault() = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }

    private fun asks(network: Network, vault: SessionVault, tell: (AppEvent) -> Unit, account: () -> String?): SharedRoadmapsKeeper {
        val phone = phoneDevice(folder.root)

        return SharedRoadmapsKeeper(phone, StoredRoadmap(phone), network, AccountDoors(network, tell), vault, tell, account)
    }

    private suspend fun CoroutineScope.shares(phone: PhoneDevice, title: String): Pair<RoadmapKeeper, String> {
        val keeper = RoadmapKeeper(StoredRoadmap(phone), NobodyShares, this)
        keeper.look()
        withTimeout(30_000) {
            while (keeper.roadmap == null) delay(20)
        }

        val id = checkNotNull(keeper.newRoadmapId())
        keeper.create(NewRoadmap(id, title, plan = null))
        keeper.change(id, RoadmapChange.Share(isPublic = true))
        return keeper to id
    }

    @Test
    fun `what somebody shares is here with how far they are while it is looked at, and whoever is signed out asks with no credential`() = runBlocking {
        val johns = folder.newFolder("johns")
        ServicesOnLoopback(listOf(johns)).use { services ->
            val johnsPhone = phoneDevice(johns)
            val sessions = Sessions { account -> Holding.Kept(Credential("session of $account")) }
            val john = Driver(johnsPhone, PlainNetwork(services.origin, lostAnswers = 0), sessions, { }, this)
            john.start()
            john.hear(Heard.InFront)
            val (shared, id) = shares(johnsPhone, "Big roadmap")
            val step = shared.idOf(id, "Big roadmap")
            val phone = phoneDevice(folder.newFolder("nobodys"))
            val done = """{"marks":[{"node":"$step","status":"complete","at":"1000:0:sharer"}],"subtrees":[]}"""
            val network = HeardNetwork(PlainNetwork(services.origin, lostAnswers = 0), progress = done)
            val keeper = SharedRoadmapsKeeper(phone, StoredRoadmap(phone), network, AccountDoors(network) { }, vault(), { }, account = { null })
            val driver = Driver(phone, network, sessions, { if (it == LaneName.ROADMAP) keeper.readAgain() }, this)
            driver.start()
            driver.hear(Heard.InFront)

            assertEquals(RoadmapLink(id, "big"), keeper.addressed("https://windmill.works/t/$id#/app/$id?step=big"))
            val seen = mutableListOf<Opening>()
            val looking = launch { keeper.seenWithProgress(id).collect(seen::add) }
            // It asks once more each time that somebody comes back, as after a while in which it was not shared yet.
            suspend fun waitFor(title: String) = withTimeout(30_000) {
                while ((seen.lastOrNull() as? Opening.Read)?.roadmap?.title != title) {
                    driver.hear(Heard.InFront)
                    delay(200)
                }
            }
            waitFor("Big roadmap")
            shared.change(id, RoadmapChange.Rename("Small roadmap"))
            waitFor("Small roadmap")
            assertEquals(setOf(Counts(1, 1)), seen.filterIsInstance<Opening.Read>().map { it.roadmap.counts }.toSet())
            assertEquals(1, network.progressAsks)
            assertEquals(setOf<String?>(null), network.speakers)

            // Nobody looks any more.
            looking.cancelAndJoin()
            assertEquals(Opening.Gone, StoredRoadmap(phone).openShared(id, progress = null))

            // Where there is no answer it is not asked for again, and no change waits for it.
            network.progress = null
            seen.clear()
            val lookingAgain = launch { keeper.seenWithProgress(id).collect(seen::add) }
            waitFor("Small roadmap")
            shared.change(id, RoadmapChange.Rename("Original roadmap"))
            waitFor("Original roadmap")
            assertEquals(setOf(Counts(0, 1)), seen.filterIsInstance<Opening.Read>().map { it.roadmap.counts }.toSet())
            assertEquals(2, network.progressAsks)
            lookingAgain.cancelAndJoin()
        }
        coroutineContext.job.cancelChildren()
    }

    @Test
    fun `a copy is asked for under its own name by whoever is signed in, and one made under another name counts and is told of`() =
        runBlocking {
            val source = "t_0000000000000001"
            val copy = "t_0000000000000002"
            fun made(id: String) = ServiceAnswer(201, """{"data":{"id":"$id"}}""".toByteArray())
            val noSource = ServiceAnswer(404, """{"code":"no-source"}""".toByteArray())
            val moved = ServiceAnswer(409, """{"code":"source-moved"}""".toByteArray())
            val signedOut = ServiceAnswer(401, ByteArray(0))
            val network = PlayedAnswers(null, made(copy), made("t_0000000000000003"), noSource, moved, signedOut)
            val told = mutableListOf<AppEvent>()
            val vault = vault()
            vault.keep(Session("John Doe", Credential("John's session")))
            var account: String? = null
            val keeper = asks(network, vault, told::add) { account }

            assertEquals(ForkEnd.SignedOut, keeper.fork(source, copy))
            assertEquals(emptyList<String>(), network.asked)

            account = "John Doe"
            val ends = List(6) { keeper.fork(source, copy) }
            assertEquals(
                listOf(
                    ForkEnd.Unknown,
                    ForkEnd.Made(copy),
                    ForkEnd.Made("t_0000000000000003"),
                    ForkEnd.NoSource,
                    ForkEnd.Refused,
                    ForkEnd.SignedOut,
                ),
                ends,
            )

            // Whoever has a session that the phone cannot open just now is not told to sign in.
            val shut = SessionVault({ File(folder.root, "sessions") }, ShutSeal) { }
            assertEquals(ForkEnd.Unknown, asks(network, shut, told::add) { account }.fork(source, copy))

            val call = """POST /v1/trees/$source/fork John's session {"id":"$copy","requestId":"$copy"}"""
            assertEquals(List(6) { call }, network.asked)
            val failures = told.map { it as AppEvent.ApiRequestFailed }.map { Triple(it.operation, it.failure, it.status?.toInt()) }
            assertEquals(
                listOf(
                    Triple(ApiOperation.FORK_ROADMAP, ApiFailure.TRANSPORT, null),
                    Triple(ApiOperation.FORK_ROADMAP, ApiFailure.DECODE, 201),
                    Triple(ApiOperation.FORK_ROADMAP, ApiFailure.HTTP, 404),
                    Triple(ApiOperation.FORK_ROADMAP, ApiFailure.HTTP, 409),
                    Triple(ApiOperation.FORK_ROADMAP, ApiFailure.HTTP, 401),
                ),
                failures,
            )
        }

    // The service's answers as it was agreed that it gives them. Until it has these doors it says 404 and nothing more.
    @Test
    fun `somebody is blocked by a roadmap of theirs only where the service says that it is done`() = runBlocking {
        fun said(status: Int, body: String = "") = ServiceAnswer(status, body.toByteArray())
        val tree = "t_0000000000000001"
        val limit = said(409, """{"code":"block-limit","error":"too many blocks"}""")
        val network = PlayedAnswers(said(204), said(404), limit, said(401), null, said(204), said(404))
        val told = mutableListOf<AppEvent>()
        val vault = vault()
        vault.keep(Session("John Doe", Credential("John's session")))
        var account: String? = null
        val keeper = asks(network, vault, told::add) { account }

        assertEquals(BlockEnd.SignedOut, keeper.put(Block(tree, isBlocked = true)))
        assertEquals(emptyList<String>(), network.asked)

        account = "John Doe"
        val blocked = List(5) { keeper.put(Block(tree, isBlocked = true)) }
        val unblocked = List(2) { keeper.put(Block(tree, isBlocked = false)) }
        assertEquals(listOf(BlockEnd.Done, BlockEnd.NotDone, BlockEnd.NoRoom, BlockEnd.SignedOut, BlockEnd.NoConnection), blocked)
        assertEquals(listOf(BlockEnd.Done, BlockEnd.NotDone), unblocked)

        val put = "PUT /v1/trees/$tree/block John's session "
        val delete = "DELETE /v1/trees/$tree/block John's session null"
        assertEquals(List(5) { put } + List(2) { delete }, network.asked)
        val failures = told.map { it as AppEvent.ApiRequestFailed }.map { it.operation to it.status?.toInt() }
        val ofBlocks = listOf(404, 409, 401, null).map { ApiOperation.BLOCK_PERSON to it }
        assertEquals(ofBlocks + (ApiOperation.UNBLOCK_PERSON to 404), failures)
    }

    @Test
    fun `it is asked whether a roadmap was blocked by, and a report goes without saying whose it is`() = runBlocking {
        fun said(status: Int, body: String = "") = ServiceAnswer(status, body.toByteArray())
        val tree = "t_0000000000000001"
        val answers = arrayOf(said(200, """{"blocked": true}"""), said(200, """{"blocked": false}"""), said(404), said(202), said(429), null)
        val network = PlayedAnswers(*answers)
        val vault = vault()
        vault.keep(Session("John Doe", Credential("John's session")))
        var account: String? = null
        val keeper = asks(network, vault, tell = { }) { account }

        assertEquals(false, keeper.isBlocked(tree))
        account = "John Doe"
        assertEquals(listOf(true, false, false), List(3) { keeper.isBlocked(tree) })

        val report = RoadmapReport(tree, "It copies mine.")
        assertEquals(listOf(null, ReportTrouble.NotTaken, ReportTrouble.NoConnection), List(3) { keeper.report(report) })
        val tooLong = RoadmapReport(tree, "a".repeat(keeper.reportLetters + 1))
        assertEquals(ReportTrouble.NotTaken, keeper.report(tooLong))

        val question = "GET /v1/trees/$tree/block John's session null"
        val body = """{"context":"roadmap-report","message":"What is wrong:\nIt copies mine.\n\nRoadmap:\n$tree"}"""
        assertEquals(List(3) { question } + List(3) { "POST /v1/feedback null $body" }, network.asked)
    }
}
