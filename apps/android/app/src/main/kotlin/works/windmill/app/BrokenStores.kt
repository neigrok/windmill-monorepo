package works.windmill.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.app.syncing.Shown
import works.windmill.core.Device
import works.windmill.core.StoreOnPhone
import works.windmill.core.StoreTried
import works.windmill.core.StoreTurn

// The way out of a store that does not open. A person tries again first, and only where the library then says that the file is broken are they asked whether it is set aside. Whoever was held up by it goes on after that: a change of account, or a room.
class BrokenStores(private val phone: PhoneDevice, private val shown: Shown, private val scope: CoroutineScope) {
    private val lane = phone.Lane()
    private var held: Held? = null

    // The one its person is asked about.
    var asked by mutableStateOf<StoreOnPhone?>(null)
        private set

    fun tryAgain(stores: List<StoreOnPhone>, onward: () -> Unit) {
        scope.launch {
            val broken = stores.firstOrNull { use(it, Device::tryStore) == StoreTried.DAMAGED }
            held = broken?.let { Held(stores, onward) }
            asked = broken

            if (broken == null) onward()
        }
    }

    // The others may be broken too, so each is tried once more. A second tap finds nobody asked.
    fun setAside() {
        val store = asked ?: return
        val held = held ?: return
        asked = null

        scope.launch {
            use(store, Device::setStoreAside)
            tryAgain(held.stores, held.onward)
        }
    }

    // It stays where it is, and whatever it holds up stays as it stood.
    fun leave() {
        asked = null
    }

    private suspend fun use(store: StoreOnPhone, call: (Device, StoreOnPhone) -> StoreTurn): StoreTried {
        val used = lane.ask { device -> call(device, store) }
        phone.tell(used.turn)
        used.turn.changed.forEach { shown.readAgain(it) }

        return used.tried
    }

    private class Held(val stores: List<StoreOnPhone>, val onward: () -> Unit)
}
