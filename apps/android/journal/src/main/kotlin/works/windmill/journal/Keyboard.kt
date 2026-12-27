package works.windmill.journal

import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.collectLatest

// The keyboard under a page, and whether the page's window is the one in front.
data class Keyboard(val isUp: Boolean, val isInFront: Boolean) {
    companion object {
        // Android moves the keyboard by itself while a phone is turned or a person comes back to the app.
        private val SETTLES = 1.seconds

        // A person has lowered it when it leaves from under a page in front, after it had settled there.
        suspend fun watch(keyboards: Flow<Keyboard>, onLowered: () -> Unit) {
            var isSettled = false

            keyboards.collectLatest { keyboard ->
                val isLowered = isSettled && keyboard.isInFront && !keyboard.isUp
                isSettled = isSettled && keyboard.isInFront && keyboard.isUp

                if (isLowered) onLowered()
                if (keyboard.isInFront && keyboard.isUp) {
                    delay(SETTLES)
                    isSettled = true
                }
            }
        }
    }
}
