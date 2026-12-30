package works.windmill.journal

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred

// A service that has found what a test gives it. An answer waits until the test says whether it was taken.
class PlayedEchoes(vararg found: Pair<LocalDate, List<Echo>>) : Echoes {
    var found by mutableStateOf(found.toMap())
    var areFirst = false
    var isTaken = CompletableDeferred<Boolean>()
    val answers = mutableListOf<Verdict>()
    val steps = mutableListOf<EchoStep>()
    val followed = mutableListOf<Pair<LocalDate, LocalDate>>()

    override var arrivedOn by mutableStateOf<LocalDate?>(null)

    override fun on(day: LocalDate) = found[day].orEmpty()

    override fun arrivalSeen() {
        arrivedOn = null
    }

    override suspend fun watch() = Unit

    override suspend fun areFirst() = areFirst.also { areFirst = false }

    override suspend fun answer(day: LocalDate, verdict: Verdict): Boolean {
        answers += verdict
        if (!isTaken.await()) return false

        found = when (verdict) {
            Verdict.Useful -> found + (day to on(day).map { it.copy(isUseful = true) })
            Verdict.NotUseful -> found - day
        }
        return true
    }

    override suspend fun followed(echo: Echo, from: LocalDate) {
        followed += from to echo.day
    }

    override fun tell(step: EchoStep) {
        steps += step
    }
}
