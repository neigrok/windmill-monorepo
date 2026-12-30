package works.windmill.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.core.AppEvent
import works.windmill.core.Device
import works.windmill.core.UpdateStep
import works.windmill.core.UpdateTrigger

// A workout, from its start until its receipt is closed.
interface Training {
    val isUnderWay: Boolean

    // Before the first read nobody can say whether one is.
    suspend fun readOnce()
}

// The newer app that a service asks for. Its person is asked once while the app lives, and again by each sign-in that is
// refused for it. Everything on the phone works on without it.
class UpdateKeeper(
    private val phone: PhoneDevice,
    private val training: Training,
    private val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
) {
    private val lane = phone.Lane()
    private var wasAsked = false

    // What asked for it first, and none while this app is new enough.
    private var trigger by mutableStateOf<UpdateTrigger?>(null)
    private var isAsking by mutableStateOf(false)
    private var isShown by mutableStateOf(false)

    val isNeeded get() = trigger != null

    // Whether the question may stand now. It waits for the end of a workout.
    val isAsked get() = isAsking && !training.isUnderWay

    // Whether it has come before its person and has no answer yet. Any other question waits until it has one.
    val stands get() = isAsked && isShown

    var couldNotOpen by mutableStateOf(false)
        private set

    // The stores know what their services said. Where one does not open nothing is known, and it stays as it was.
    suspend fun look() {
        val looked = lane.ask(Device::needsUpdate)
        phone.tell(looked.turn)

        when (looked.needsUpdate) {
            true -> notice(UpdateTrigger.SYNC)
            false -> if (trigger == UpdateTrigger.SYNC) trigger = null
            null -> Unit
        }
    }

    // A sign-in that an earlier process began waits for the update.
    fun noticeAtSignIn() {
        scope.launch { notice(UpdateTrigger.SIGN_IN) }
    }

    // The answer to a sign-in of just now.
    fun refuseSignIn() {
        wasAsked = false
        noticeAtSignIn()
    }

    fun shown() {
        if (isShown) return

        isShown = true
        tell(UpdateStep.SHOWN)
    }

    fun keepWorking() {
        answered()
        tell(UpdateStep.KEEP)
    }

    // `open` says whether anything on the phone could show the newer app.
    fun getUpdate(open: () -> Boolean) {
        answered()
        tell(UpdateStep.UPDATE)
        if (open()) return

        couldNotOpen = true
        tell(UpdateStep.FAILED)
    }

    fun closeFailure() {
        couldNotOpen = false
    }

    private fun answered() {
        isAsking = false
        isShown = false
    }

    private suspend fun notice(by: UpdateTrigger) {
        if (trigger == null || by == UpdateTrigger.SIGN_IN) trigger = by
        if (wasAsked) return

        wasAsked = true
        training.readOnce()
        isAsking = true
    }

    private fun tell(step: UpdateStep) = tell(AppEvent.ClientUpdateRequired(trigger ?: UpdateTrigger.SYNC, step))
}
