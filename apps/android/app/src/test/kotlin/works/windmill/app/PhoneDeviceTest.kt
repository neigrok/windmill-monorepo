package works.windmill.app

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.core.Device
import works.windmill.core.DeviceStart
import works.windmill.core.LaneName

class PhoneDeviceTest {
    @get:Rule
    val folder = TemporaryFolder()

    @Test
    fun `a store's calls keep their order, and wait for no other store's`() = runBlocking {
        val place = folder.root.path
        val phone = PhoneDevice({ Device(DeviceStart(place, place, isPresent = true, boot = "1", appVersion = "1.0.0", "/usr/share/zoneinfo")) }) {}
        val journal = phone.Lane()
        val gym = phone.Lane()
        val done = mutableListOf<String>()
        val gymIsDone = CountDownLatch(1)

        val slow = async {
            journal.ask {
                val hasWaited = gymIsDone.await(10, TimeUnit.SECONDS)
                done += "slow page"
                hasWaited
            }
        }
        yield()
        val next = async { journal.ask { done += "next page" } }
        yield()
        gym.ask { done += "routine" }
        gymIsDone.countDown()

        assertTrue(slow.await())
        next.await()
        assertEquals(listOf("routine", "slow page", "next page"), done)
    }

    @Test
    fun `an answer that comes to a store which does not open is told of`() = runBlocking {
        val taken = folder.newFile("taken").path
        val told = mutableListOf<String>()
        val start = DeviceStart(taken, taken, isPresent = true, boot = "1", appVersion = "1.0.0", "/usr/share/zoneinfo")
        val phone = PhoneDevice({ Device(start) }) { told += it.call }

        val now = phone.moment()
        phone.receive(LaneName.JOURNAL, 1u, 200u, ByteArray(0), now, now)

        assertEquals(listOf("journal.open"), told)
    }
}
