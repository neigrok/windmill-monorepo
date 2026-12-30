package works.windmill.journal

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.setValue
import java.time.LocalDate

// The way that a person takes from the echoes of a page to the days they came from. It goes on until they are back at
// tonight, over a turn of the phone too, and after Android has ended the app.
class Walk(from: LocalDate? = null, stops: List<LocalDate> = emptyList()) {
    // The page whose echoes are followed, also once the walk is over: the bar still says it as it goes down.
    var from by mutableStateOf(from)
        private set

    // The pages on the way from tonight. The person stands on the last one.
    var stops by mutableStateOf(stops)
        private set

    var isOn by mutableStateOf(stops.isNotEmpty())
        private set

    // The page that the person has come to, once it is in sight.
    var arrivedAt by mutableStateOf<LocalDate?>(null)
        private set

    // The echo whose words are lit on that page for a while.
    var lit by mutableStateOf<Echo?>(null)
        private set

    fun follow(echo: Echo, from: LocalDate, tonight: LocalDate) {
        this.from = from
        stops = if (from == tonight) listOf(echo.day) else listOf(from, echo.day)
        isOn = true
        leavePage()
    }

    fun goBackTo(stop: LocalDate) {
        stops = stops.take(stops.indexOf(stop) + 1)
        leavePage()
    }

    // The person may have gone elsewhere while the list was on its way.
    fun arrive(at: LocalDate, by: Echo? = null) {
        if (!isOn || at != stops.last()) return

        arrivedAt = at
        lit = by
    }

    fun dim() {
        lit = null
    }

    // A page can be deleted while a person stands on it.
    fun keepTo(isThere: (LocalDate) -> Boolean) {
        val left = stops.filter(isThere)
        if (left.isEmpty()) end() else stops = left
    }

    fun end() {
        isOn = false
        leavePage()
    }

    private fun leavePage() {
        arrivedAt = null
        lit = null
    }

    companion object {
        val Saver: Saver<Walk, Any> = listSaver(
            save = { walk -> if (walk.isOn) listOfNotNull(walk.from).plus(walk.stops).map(LocalDate::toString) else emptyList() },
            restore = { days -> days.map(LocalDate::parse).let { Walk(it.firstOrNull(), it.drop(1)) } },
        )
    }
}
