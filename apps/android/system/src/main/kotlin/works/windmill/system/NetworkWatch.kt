package works.windmill.system

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network as AndroidNetwork

// Tells when the phone has a network again, while somebody asks.
class NetworkWatch(context: Context, private val onBack: () -> Unit) {
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: AndroidNetwork) = onBack()
    }

    fun start() = connectivity.registerDefaultNetworkCallback(callback)

    fun stop() = connectivity.unregisterNetworkCallback(callback)
}
