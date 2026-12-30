package works.windmill.journal.talk

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

// The finger on Talk. It taps until it has been down for a while, and holds from then on until it has risen far enough to
// lock. Only the way up counts, and what is locked stays so.
class TalkFinger {
    var stand by mutableStateOf(Stand.Away)
        private set

    // How far it has risen towards the lock, of the whole way.
    var risen by mutableFloatStateOf(0f)
        private set

    fun touch() {
        stand = Stand.Taps
        risen = 0f
    }

    fun hold() {
        if (stand == Stand.Taps) stand = Stand.Holds
    }

    fun rise(share: Float) {
        if (stand != Stand.Holds) return

        risen = share.coerceIn(0f, 1f)
        if (risen == 1f) stand = Stand.Locked
    }

    // Whether the take ends with it.
    fun lift(): Boolean {
        val held = stand == Stand.Holds
        stand = Stand.Away

        return held
    }

    enum class Stand { Away, Taps, Holds, Locked }
}
