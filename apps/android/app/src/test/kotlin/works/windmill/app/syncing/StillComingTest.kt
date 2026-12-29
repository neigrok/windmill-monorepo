package works.windmill.app.syncing

import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.PhoneDevice
import works.windmill.app.RoadmapKeeper
import works.windmill.app.StoredGym
import works.windmill.app.StoredRoadmap
import works.windmill.app.phoneDevice
import works.windmill.core.Heard
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.Opening
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.ServiceRequest

// A phone that is signed in, and has yet to hear from its services.
class StillComingTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // What the rooms are given of a phone where nothing was written.
    private data class Told(val isGymWhole: Boolean, val isLogWhole: Boolean, val list: Awaits?, val unknown: Opening)

    private suspend fun CoroutineScope.told(phone: PhoneDevice): Told {
        val gym = checkNotNull(StoredGym(phone).read())
        val roadmaps = RoadmapKeeper(StoredRoadmap(phone), this)
        roadmaps.look()
        val list = withTimeout(10_000) {
            while (roadmaps.roadmap == null) delay(10)
            checkNotNull(roadmaps.roadmap).roadmaps
        }

        return Told(gym.program.isWhole, checkNotNull(gym.log.read()).isWhole, list.awaits, list.open("t_0000000000000001"))
    }

    @Test
    fun `no part is taken for the whole, and it is told what the rest waits for, until all has come`() = runBlocking {
        ServicesOnLoopback(listOf(folder.root)).use { services ->
            val phone = phoneDevice(folder.root)
            assertEquals(Told(false, false, Awaits.Answers, Opening.OnItsWay(Awaits.Answers)), told(phone))

            val sessions = Sessions { account -> Holding.Kept(Credential("session of $account")) }
            val plain = PlainNetwork(services.origin, lostAnswers = 0)
            var isThere = false
            val network = object : Network by plain {
                override suspend fun send(request: ServiceRequest) = if (isThere) plain.send(request) else null
            }
            val driver = Driver(phone, network, sessions, { }, this)
            driver.start()
            driver.hear(Heard.NetworkGone)
            withTimeout(30_000) {
                while (told(phone).list != Awaits.Network) delay(100)
            }
            assertEquals(Told(false, false, Awaits.Network, Opening.OnItsWay(Awaits.Network)), told(phone))

            isThere = true
            driver.hear(Heard.NetworkBack)
            driver.hear(Heard.InFront)
            withTimeout(30_000) {
                while (told(phone) != Told(true, true, null, Opening.Gone)) delay(100)
            }
        }
        coroutineContext.job.cancelChildren()
    }
}
