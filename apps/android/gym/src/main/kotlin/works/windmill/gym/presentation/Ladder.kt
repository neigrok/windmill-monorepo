package works.windmill.gym.presentation

import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.sign
import works.windmill.platform.i18n.Words
import works.windmill.sync.core.Quantum

// One of two copies of this rule (the other is web/.../logger/ladder.js), pinned by
// packages/api-contract/gym-ladder.json — every copy reads that file as a test. Bands are read off the
// MAGNITUDE, and the step buttons do not clamp.

object Ladder {
    data class Band(val under: Double?, val small: Double, val large: Double)

    data class Steps(val small: Double, val large: Double)

    val bands = listOf(
        Band(under = 20.0, small = 1.0, large = 2.5),
        Band(under = 50.0, small = 2.5, large = 5.0),
        Band(under = null, small = 2.5, large = 10.0),
    )

    // A move that lightens reads the band just below the magnitude (`<` tightens to `<=`).
    fun steps(magnitude: Double, lightening: Boolean): Steps {
        // The open top band (`under: null`) answers true without comparing, so NaN lands there.
        val band = bands.firstOrNull { band ->
            val under = band.under ?: return@firstOrNull true
            if (lightening) magnitude <= under else magnitude < under
        } ?: bands.last()
        return Steps(band.small, band.large)
    }

    // Half away from zero, so round(−x) == −round(x).
    fun round(weight: Double): Double = Quantum(0.01).rounded(weight)

    // The nearest load on the plate grid: the small step of the band the load stands in (`<`, as a
    // lift reads it), half away from zero — `21.25` in the 20–50 band lands on `22.5`, `19.9` under
    // 20 on `20`.
    fun onGrid(weight: Double): Double {
        val step = steps(abs(weight), lightening = false).small
        return round(floor(abs(weight) / step + 0.5) * step * sign(weight))
    }

    fun bump(weight: Double, direction: Int, big: Boolean): Double {
        val step = steps(abs(weight), lightening = direction * weight < 0)
        return round(weight + direction * (if (big) step.large else step.small))
    }

    // Steps print bare and signed: "−5" and "+2.5", never "−5.0". The minus is U+2212, the plus ASCII.
    fun labels(weight: Double): List<Words> {
        val down = steps(abs(weight), lightening = weight > 0)
        val up = steps(abs(weight), lightening = weight < 0)
        return listOf(Words.Number(-down.large, 1), Words.Number(-down.small, 1), Words.Number(up.small, 1, signed = true),
            Words.Number(up.large, 1, signed = true))
    }

    // Reps floor at 1: the backend refuses reps < 1, and the clamp is INTO the range.
    fun bumpReps(reps: Int, direction: Int): Int {
        if (direction < 0) return max(1, reps - 1)
        return reps + 1
    }
}
