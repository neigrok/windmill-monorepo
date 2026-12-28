package works.windmill.app.outside

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import works.windmill.app.PhoneDevice
import works.windmill.core.HeldNotice

// What a person said of the workout's notification, in the phone's own file.
class NoticeKeeper(private val phone: PhoneDevice, private val lane: PhoneDevice.Lane) {
    private var held by mutableStateOf<HeldNotice?>(null)
    private val keeping = Mutex()

    // Until it is read nobody is asked, and nothing counts as swiped away.
    fun asksIn(workout: String) = held?.asksIn(workout) == true

    fun isOffIn(workout: String) = held?.isOffIn(workout) == true

    suspend fun read() {
        keeping.withLock { stored() }
    }

    suspend fun askedIn(workout: String) = keep { it.askingIn(workout) }

    suspend fun answered() = keep(HeldNotice::answered)

    suspend fun switchedOffIn(workout: String) = keep { it.switchedOffIn(workout) }

    suspend fun switchedOn() = keep(HeldNotice::switchedOn)

    private suspend fun keep(change: (HeldNotice) -> HeldNotice) = keeping.withLock {
        val changed = change(stored())
        held = changed
        // Whoever answers may leave the page at once.
        withContext(NonCancellable) { phone.tell(lane.ask { it.keepWorkoutNotice(changed) }) }
    }

    private suspend fun stored(): HeldNotice {
        held?.let { return it }

        val read = lane.ask { it.workoutNotice() }
        phone.tell(read.turn)
        held = read.notice

        return read.notice
    }
}
