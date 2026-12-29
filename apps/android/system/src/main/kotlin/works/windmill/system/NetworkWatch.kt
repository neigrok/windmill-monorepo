package works.windmill.system

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network as AndroidNetwork

// Tells when the phone has a network again and when it has none any more, while somebody asks. Those who ask at once are told as one.
class NetworkWatch(context: Context, private val onBack: () -> Unit, private val onGone: () -> Unit) {
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)

    private var askers = 0

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: AndroidNetwork) = onBack()

        override fun onLost(network: AndroidNetwork) = onGone()
    }

    // The system tells at once of a network that is there, and nothing of one that is not. That is asked first, so that a
    // network which comes meanwhile is told of last.
    fun start() {
        askers += 1
        if (askers > 1) return

        if (connectivity.activeNetwork == null) onGone()
        connectivity.registerDefaultNetworkCallback(callback)
    }

    fun stop() {
        askers -= 1
        if (askers == 0) connectivity.unregisterNetworkCallback(callback)
    }
}
