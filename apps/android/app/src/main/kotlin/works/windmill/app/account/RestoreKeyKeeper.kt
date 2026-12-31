package works.windmill.app.account

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.app.PhoneDevice
import works.windmill.app.ServiceCalls
import works.windmill.core.ApiFailure
import works.windmill.core.AppEvent
import works.windmill.core.DoorCall
import works.windmill.core.KeyMaking
import works.windmill.core.KeyTask
import works.windmill.core.RestoreDoor
import works.windmill.core.RestoreNext
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.PhoneKeys
import works.windmill.system.Session
import works.windmill.system.SessionVault

// Does what the library says there is to do about the phone's key, beside everything else: nobody waits for it, and nobody is told of it. One thing goes on at a time and to its end. Google's services hold one key, so a letting go that ended after the next key was made would take that one away.
class RestoreKeyKeeper(
    private val phone: PhoneDevice,
    private val keys: PhoneKeys,
    private val vault: SessionVault,
    private val calls: ServiceCalls,
    private val tell: (AppEvent) -> Unit,
    // A door is over, which may have opened the account.
    private val comeIn: suspend (RestoreDoor) -> Unit,
    scope: CoroutineScope,
    longestHope: Duration = 4.seconds,
) {
    private val lane = phone.Lane()

    // Whoever looks meanwhile is heard once what goes on is over.
    private val looks = Channel<Unit>(Channel.CONFLATED)
    private var isUnreached = false

    // As the app starts, the key from the last phone may let its person in at any moment. So nothing says by itself that they are to sign in again, until the key has answered or has had its time. They can all the while.
    var mayOpen by mutableStateOf(true)
        private set

    init {
        scope.launch {
            for (look in looks) {
                goOn()
                mayOpen = false
            }
        }
        scope.launch {
            delay(longestHope)
            mayOpen = false
        }
    }

    // The account came to rest. What comes to nothing now is tried the next time that it does.
    fun look() {
        looks.trySend(Unit)
    }

    fun hearNetworkBack() {
        if (isUnreached) look()
    }

    private suspend fun goOn() {
        isUnreached = false
        val credentials = accounts() ?: return
        val found = lane.ask { it.keyTask(credentials) }
        phone.tell(found.turn)

        when (val task = found.task) {
            is KeyTask.Makes -> task.making.use { make(it) }
            is KeyTask.Opens -> task.door.use { open(it) }
            KeyTask.LetsGo -> letGo()
            null -> Unit
        }
    }

    // Whoever left while it was made has no session that it could be kept beside.
    private suspend fun make(making: KeyMaking) {
        val made = keys.make(making.request()) ?: return
        val holding = vault.holding(making.account()) as? Holding.Kept ?: return
        val call = making.call(made.answer) ?: return

        val failure = call.use {
            carry(it, holding.credential) { status, _ ->
                val heard = lane.ask { device -> device.hearKeyKept(making, status) }
                phone.tell(heard.turn)
                heard.failure
            }
        }
        if (failure == null) tell(AppEvent.RestoreKeyKept(made.isInCloud))
    }

    private suspend fun open(door: RestoreDoor) {
        while (true) {
            when (val next = door.next()) {
                is RestoreNext.Signs -> door.hearKey(keys.sign(next.request))
                is RestoreNext.Calls -> next.call.use { call -> carry(call, session = null, door::hearCall) }
                RestoreNext.Over -> return comeIn(door)
            }
        }
    }

    private suspend fun letGo() {
        if (!keys.forget()) return

        val credentials = accounts() ?: return
        phone.tell(lane.ask { it.keyLetGo(credentials) })
    }

    // None where the phone cannot read just now whose sessions it keeps.
    private suspend fun accounts(): List<String>? = vault.sessions()?.map(Session::account)

    private suspend fun carry(call: DoorCall, session: Credential?, hear: suspend (UShort?, ByteArray) -> ApiFailure?): ApiFailure? {
        val failure = calls.carry(call, session) { status, body -> hear(status, body).let { it to it } }
        if (failure == ApiFailure.TRANSPORT) isUnreached = true

        return failure
    }
}
