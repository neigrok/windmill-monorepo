package works.windmill.app.syncing

import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.app.PhoneDevice
import works.windmill.app.StoredJournal
import works.windmill.app.WriteEnd
import works.windmill.app.phoneDevice
import works.windmill.core.Heard
import works.windmill.core.LaneName
import works.windmill.core.Order
import works.windmill.core.SyncRequest
import works.windmill.core.Turn
import works.windmill.system.Credential
import works.windmill.system.Network

class DriverTest {
    @get:Rule
    val folder = TemporaryFolder()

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
    fun `a request that is given up ends, and one that was replaced is not taken for it`() = driven {
        val network = SilentNetwork()
        val phone = phoneDevice(folder.root)
        Driver(phone, network, everybody, this).start()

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

        val driver = Driver(phoneDevice(folder.root), network, everybody, this)
        driver.start()
        driver.hear(Heard.InFront)

        val asked = List(3) { network.next().substringBefore(" by") }
        val hellos = listOf("/gym/v1/sync/hello", "/journal/v1/sync/hello", "/roadmap/v1/sync/hello")
        assertEquals(hellos, asked.sorted())
    }

    @Test
    fun `a store has one timer at most, and none once it rests`() = driven {
        val phone = phoneDevice(folder.root)
        Driver(phone, SilentNetwork(), everybody, this).start()
        suspend fun waiting(order: Order): Int {
            phone.tell(ordered(order))
            delay(100)
            return coroutineContext.job.children.count { it.isActive } - 1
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
        Driver(phone, network, { null }, this).start()

        phone.tell(ordered(Order.Send(LaneName.GYM, hello(ask = 1u))))
        delay(200)

        assertEquals(null, network.met.tryReceive().getOrNull())
    }

    // All of a driver's work ends with the test.
    private fun driven(test: suspend CoroutineScope.() -> Unit) = runBlocking {
        test()
        coroutineContext.job.cancelChildren()
    }

    private suspend fun CoroutineScope.writes(day: String, phone: PhoneDevice, network: Network) {
        val driver = Driver(phone, network, everybody, this)
        driver.start()
        driver.hear(Heard.InFront)

        val journal = checkNotNull(StoredJournal(phone).read())
        assertEquals(WriteEnd.Written, journal.save(LocalDate.parse(day), "Big task", over = ""))
    }

    private val everybody = Sessions { account -> Credential("session of $account") }

    private fun ordered(vararg orders: Order) =
        Turn(changed = emptyList(), more = emptyList(), orders = orders.toList(), reports = emptyList())

    private fun hello(ask: ULong) =
        SyncRequest(ask, "/gym/v1/sync/hello", "John Doe", schema = 17u, body = null, longestAnswer = 100u)
}
