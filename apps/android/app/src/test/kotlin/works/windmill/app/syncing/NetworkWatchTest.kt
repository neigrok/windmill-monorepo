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
        val told = mutableListOf<String>()
        val watch = NetworkWatch(phone, onBack = { told += "back" }, onGone = { told += "gone" })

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
        assertEquals(listOf("gone", "back", "gone"), told)
        watch.stop()
    }
}
