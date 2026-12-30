package works.windmill.app.syncing

import java.time.LocalDate
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.PhoneDevice
import works.windmill.app.StoredJournal
import works.windmill.app.WriteEnd
import works.windmill.app.phoneDevice
import works.windmill.core.Heard
import works.windmill.core.LaneName
import works.windmill.core.Order
import works.windmill.core.Speaker
import works.windmill.core.SyncRequest
import works.windmill.core.SyncSocket
import works.windmill.core.Turn
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network

class DriverTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    @Test
    fun `two phones send what was written, and what broke off on the way goes again`() = driven {
        val folders = listOf(folder.newFolder("first"), folder.newFolder("second"))
        ServicesOnLoopback(folders).use { services ->
            writes("2026-01-01", phoneDevice(folders[0]), PlainNetwork(services.origin, lostAnswers = 2))
            writes("2026-01-02", phoneDevice(folders[1]), PlainNetwork(services.origin, lostAnswers = 0))

            val pages = listOf("""acct:John Doe/journal page "2026-01-01"""", """acct:John Doe/journal page "2026-01-02"""")
            withTimeout(30_000) {
                while (withContext(Dispatchers.IO) { services.records("journal") }.filter { " page " in it } != pages) {
                    delay(100)
                }
            }
        }
    }

    @Test
    fun `what one phone wrote is told of on the other, which shows it`() = driven {
        val folders = listOf(folder.newFolder("first"), folder.newFolder("second"))
        ServicesOnLoopback(folders).use { services ->
            val first = phoneDevice(folders[0])
            writes("2026-01-01", first, PlainNetwork(services.origin, lostAnswers = 0))
            withTimeout(30_000) {
                while (withContext(Dispatchers.IO) { services.records("journal") }.none { " page " in it }) delay(100)
            }

            val second = phoneDevice(folders[1])
            val told = Channel<LaneName>(Channel.UNLIMITED)
            val driver = Driver(second, PlainNetwork(services.origin, lostAnswers = 1), everybody, told::send, this)
            driver.start()
            driver.hear(Heard.InFront)

            // The answer that was lost is told of as well, before a page has come.
            var words: String? = null
            withTimeout(30_000) {
                while (words != "Big task") {
                    if (told.receive() == LaneName.JOURNAL) words = StoredJournal(second).read()?.words(LocalDate.parse("2026-01-01"))
                }
            }
        }
    }

    @Test
    fun `what comes while the room is being read is shown by one more reading`() = driven {
        val folders = listOf(folder.newFolder("first"), folder.newFolder("second"))
        ServicesOnLoopback(folders).use { services ->
            val first = phoneDevice(folders[0])
            writes("2026-01-01", first, PlainNetwork(services.origin, lostAnswers = 0))
            val journal = checkNotNull(StoredJournal(first).read())
            val days = List(200) { LocalDate.parse("2026-01-02").plusDays(it.toLong()) }
            for (day in days) assertEquals(WriteEnd.Written, journal.save(day, "Small task", over = ""))
            withTimeout(30_000) {
                while (withContext(Dispatchers.IO) { services.records("journal") }.count { " page " in it } != 201) delay(100)
            }

            val second = phoneDevice(folders[1])
            val held = CompletableDeferred<Unit>()
            var readings = 0
            val shown = Shown { lane ->
                if (lane == LaneName.JOURNAL) {
                    readings += 1
                    held.await()
                }
            }
            val driver = Driver(second, PlainNetwork(services.origin, lostAnswers = 0), everybody, shown, this)
            driver.start()
            driver.hear(Heard.InFront)

            withTimeout(30_000) {
                while (checkNotNull(StoredJournal(second).read()).words(days.last()) != "Small task") delay(100)
            }
            delay(200)
            assertEquals(1, readings)
            held.complete(Unit)
            delay(1_500)
            assertEquals(2, readings)
        }
    }

    @Test
    fun `a page of one phone stands on the other as it is written`() = driven {
        val folders = listOf(folder.newFolder("first"), folder.newFolder("second"))
        ServicesOnLoopback(folders).use { services ->
            val phones = folders.map(::phoneDevice)
            for (phone in phones) {
                val driver = Driver(phone, PlainNetwork(services.origin, lostAnswers = 0), everybody, nobody, this)
                driver.start()
                driver.hear(Heard.InFront)
            }
            // Each has its first reading by then and its socket open, and neither looks around again for five minutes.
            delay(3_000)

            val journal = checkNotNull(StoredJournal(phones[0]).read())
            assertEquals(WriteEnd.Written, journal.save(LocalDate.parse("2026-01-01"), "Big task", over = ""))
            withTimeout(20_000) {
                while (checkNotNull(StoredJournal(phones[1]).read()).words(LocalDate.parse("2026-01-01")) != "Big task") delay(100)
            }
        }
    }

    @Test
    fun `a socket that is closed ends, whether it had opened or not`() = driven {
        val network = SilentNetwork()
        val phone = phoneDevice(folder.root)
        Driver(phone, network, everybody, nobody, this).start()

        phone.tell(ordered(Order.OpenLive(LaneName.GYM, SyncSocket(1u, "/gym/v1/sync/live?schema=17", "John Doe"))))
        assertEquals("opens /gym/v1/sync/live?schema=17, session of John Doe", network.next())
        phone.tell(ordered(Order.CloseLive(LaneName.JOURNAL, 1u), Order.CloseLive(LaneName.GYM, 2u)))
        delay(200)
        assertEquals(null, network.met.tryReceive().getOrNull())

        phone.tell(ordered(Order.CloseLive(LaneName.GYM, 1u)))
        assertEquals("closed", network.next())
    }

    @Test
    fun `a store that asks for two things at once waits for both answers`() = driven {
        val network = SilentNetwork()
        val phone = phoneDevice(folder.root)
        Driver(phone, network, everybody, nobody, this).start()

        phone.tell(ordered(Order.Send(LaneName.GYM, hello(ask = 1u)), Order.Send(LaneName.GYM, hello(ask = 2u))))
        repeat(2) { assertEquals("/gym/v1/sync/hello by {Sync-Schema=17}, up to 100 bytes", network.next()) }
        phone.tell(ordered(Order.GiveUp(LaneName.GYM, 1u)))

        assertEquals("ended", network.next())
        delay(200)
        assertEquals(null, network.met.tryReceive().getOrNull())
    }

    @Test
    fun `a request that is given up ends, and one that was replaced is not taken for it`() = driven {
        val network = SilentNetwork()
        val phone = phoneDevice(folder.root)
        Driver(phone, network, everybody, nobody, this).start()

        phone.tell(ordered(Order.Send(LaneName.GYM, hello(ask = 1u))))
        assertEquals("/gym/v1/sync/hello by {Sync-Schema=17}, up to 100 bytes", network.next())
        phone.tell(ordered(Order.GiveUp(LaneName.GYM, 2u)))
        phone.tell(ordered(Order.GiveUp(LaneName.JOURNAL, 1u)))
        delay(200)
        assertEquals(null, network.met.tryReceive().getOrNull())

        phone.tell(ordered(Order.GiveUp(LaneName.GYM, 1u), Order.Send(LaneName.GYM, hello(ask = 2u))))
        assertEquals("ended", network.next())
        assertEquals("/gym/v1/sync/hello by {Sync-Schema=17}, up to 100 bytes", network.next())
    }

    @Test
    fun `an app that comes to the front speaks for each of its stores`() = driven {
        val network = SilentNetwork()
        ServicesOnLoopback(listOf(folder.root)).close()

        val driver = Driver(phoneDevice(folder.root), network, everybody, nobody, this)
        driver.start()
        driver.hear(Heard.InFront)

        val asked = List(3) { network.next().substringBefore(" by") }
        val hellos = listOf("/gym/v1/sync/hello", "/journal/v1/sync/hello", "/roadmap/v1/sync/hello")
        assertEquals(hellos, asked.sorted())
    }

    @Test
    fun `a store has one timer at most, and none once it rests`() = driven {
        val phone = phoneDevice(folder.root)
        Driver(phone, SilentNetwork(), everybody, nobody, this).start()
        val working = coroutineContext.job.children.count()
        suspend fun waiting(order: Order): Int {
            phone.tell(ordered(order))
            delay(100)
            return coroutineContext.job.children.count { it.isActive } - working
        }

        assertEquals(1, waiting(Order.WakeAfter(LaneName.GYM, 60_000u)))
        assertEquals(2, waiting(Order.WakeAfter(LaneName.JOURNAL, 60_000u)))
        assertEquals(2, waiting(Order.WakeAfter(LaneName.GYM, 90_000u)))
        assertEquals(1, waiting(Order.Rest(LaneName.GYM)))
    }

    @Test
    fun `nothing leaves for an account without a session`() = driven {
        val network = SilentNetwork()
        val phone = phoneDevice(folder.root)
        val holdings = ArrayDeque(listOf(Holding.Nothing, Holding.Unknown, Holding.Nothing, Holding.Unknown))
        Driver(phone, network, { holdings.removeFirst() }, nobody, this).start()

        for (ask in listOf(1uL, 2uL)) phone.tell(ordered(Order.Send(LaneName.GYM, hello(ask))))
        for (socket in listOf(1uL, 2uL)) {
            phone.tell(ordered(Order.OpenLive(LaneName.GYM, SyncSocket(socket, "/gym/v1/sync/live?schema=17", "John Doe"))))
        }
        delay(200)

        assertEquals(emptyList<Holding>(), holdings.toList())
        assertEquals(null, network.met.tryReceive().getOrNull())
    }

    // A store may still speak for the account that is leaving while another speaks for the next one.
    @Test
    fun `a socket opens as the account that asked for it, whoever was asked for last`() = driven {
        val network = SilentNetwork()
        val phone = phoneDevice(folder.root)
        Driver(phone, network, everybody, nobody, this).start()
        fun opens(ask: ULong, account: String) =
            ordered(Order.OpenLive(LaneName.GYM, SyncSocket(ask, "/gym/v1/sync/live?schema=17", account)))

        phone.tell(opens(1u, "John Doe"))
        assertEquals("opens /gym/v1/sync/live?schema=17, session of John Doe", network.next())
        phone.tell(opens(2u, "Jane Doe"))
        assertEquals("opens /gym/v1/sync/live?schema=17, session of Jane Doe", network.next())
        phone.tell(opens(3u, "John Doe"))
        assertEquals("opens /gym/v1/sync/live?schema=17, session of John Doe", network.next())
    }

    @Test
    fun `a session that cannot be read just now is looked for again, and the stores ask once it can`() = driven {
        ServicesOnLoopback(listOf(folder.root)).close()
        val network = SilentNetwork()
        var isInReach = false
        val sessions = Sessions { account -> if (isInReach) everybody.holding(account) else Holding.Unknown }
        val driver = Driver(phoneDevice(folder.root), network, sessions, nobody, this)
        driver.start()
        driver.hear(Heard.InFront)

        delay(1_000)
        assertEquals(null, network.met.tryReceive().getOrNull())
        isInReach = true
        withTimeout(60_000) { network.met.receive() }
    }

    @Test
    fun `an account without a session asks for nothing once it has paused`() = driven {
        ServicesOnLoopback(listOf(folder.root)).close()
        val network = SilentNetwork()
        var lookedFor = 0
        val nobodys = Sessions {
            lookedFor += 1
            Holding.Nothing
        }
        val driver = Driver(phoneDevice(folder.root), network, nobodys, nobody, this)
        driver.start()
        driver.hear(Heard.InFront)

        delay(3_000)
        val soon = lookedFor
        assertTrue("$soon", soon in 3..9)
        delay(3_000)
        assertEquals(soon, lookedFor)
        assertEquals(null, network.met.tryReceive().getOrNull())
    }

    // All of a driver's work ends with the test.
    private fun driven(test: suspend CoroutineScope.() -> Unit) = runBlocking {
        test()
        coroutineContext.job.cancelChildren()
    }

    private suspend fun CoroutineScope.writes(day: String, phone: PhoneDevice, network: Network) {
        val driver = Driver(phone, network, everybody, nobody, this)
        driver.start()
        driver.hear(Heard.InFront)

        val journal = checkNotNull(StoredJournal(phone).read())
        assertEquals(WriteEnd.Written, journal.save(LocalDate.parse(day), "Big task", over = ""))
    }

    // Shows nothing of any store.
    private val nobody = Shown { }

    private val everybody = Sessions { account -> Holding.Kept(Credential("session of $account")) }

    private fun ordered(vararg orders: Order) =
        Turn(changed = emptyList(), more = emptyList(), orders = orders.toList(), reports = emptyList())

    private fun hello(ask: ULong) =
        SyncRequest(ask, "/gym/v1/sync/hello", Speaker.Account("John Doe"), schema = 17u, body = null, longestAnswer = 100u)
}
