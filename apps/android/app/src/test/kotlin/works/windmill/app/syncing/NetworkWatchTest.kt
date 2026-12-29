package works.windmill.app.syncing

import android.net.ConnectivityManager
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowNetwork
import works.windmill.system.NetworkWatch

@RunWith(RobolectricTestRunner::class)
class NetworkWatchTest {
    @Test
    fun `a network is told of as it goes and comes back, and one that is missing at the start too`() {
        val phone = RuntimeEnvironment.getApplication()
        val connectivity = shadowOf(phone.getSystemService(ConnectivityManager::class.java))
        val others = connectivity.networkCallbacks.toSet()
        // Whatever is said before the system is listened to cannot come after what it says.
        fun listens() = (connectivity.networkCallbacks - others).isNotEmpty()
        val told = mutableListOf<String>()
        val watch = NetworkWatch(phone, onBack = { told += "back" }, onGone = { told += if (listens()) "gone" else "gone at first" })

        connectivity.setDefaultNetworkActive(true)
        watch.start()
        assertEquals(emptyList<String>(), told)

        val callback = (connectivity.networkCallbacks - others).single()
        val network = ShadowNetwork.newInstance(1)
        callback.onLost(network)
        callback.onAvailable(network)
        assertEquals(listOf("gone", "back"), told)

        watch.stop()
        connectivity.setDefaultNetworkActive(false)
        watch.start()
        assertEquals(listOf("gone", "back", "gone at first"), told)

        // A turn of Coach asks beside the page in front, and goes on asking without it.
        watch.start()
        watch.stop()
        assertEquals(true, listens())
        assertEquals(listOf("gone", "back", "gone at first"), told)
        watch.stop()
        assertEquals(false, listens())
    }
}
