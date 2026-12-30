package works.windmill.journal

import kotlinx.coroutines.flow.Flow

// The keyboard under a page: whether it is to be there, whether it is still on its way, and whether the page's window is
// the one in front.
data class Keyboard(val isUp: Boolean, val isGliding: Boolean, val isInFront: Boolean) {
    companion object {
        // A keyboard that a person lowers glides away. Android takes it at one stroke while a phone is turned, and gives it
        // back some time later: the writing goes on until then.
        suspend fun watch(keyboards: Flow<Keyboard>, onLowered: () -> Unit) {
            var hasStood = false

            keyboards.collect { keyboard ->
                val isLowered = hasStood && keyboard.isInFront && !keyboard.isUp && keyboard.isGliding
                hasStood = keyboard.isInFront && keyboard.isUp && (hasStood || !keyboard.isGliding)

                if (isLowered) onLowered()
            }
        }
    }
}
