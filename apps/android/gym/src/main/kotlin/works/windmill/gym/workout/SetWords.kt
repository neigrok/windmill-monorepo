package works.windmill.gym.workout

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.repsWords

private const val NO_LOAD = "—"

// 16 × 8
internal fun Lift.words(numbers: Numbers): String = "${numbers.load(loadKg)} × $reps"

// What a set aims at as its row shows it, apart from a load that is not read yet, which has no words.
internal class AimWords(val load: String?, val reps: String)

@Composable
internal fun Aim.words(numbers: Numbers) = AimWords(
    load = when (load) {
        is AimedLoad.Known -> numbers.load(load.kg)
        AimedLoad.FirstTime -> NO_LOAD
        AimedLoad.Unread -> null
    },
    reps = reps?.toString() ?: stringResource(R.string.max_in_a_row),
)

@Composable
private fun Aim?.spoken(numbers: Numbers): String {
    if (this == null) return stringResource(R.string.open_target)

    val spokenLoad = when (load) {
        is AimedLoad.Known -> stringResource(R.string.kilograms, numbers.load(load.kg))
        AimedLoad.FirstTime, AimedLoad.Unread -> stringResource(R.string.no_load_yet)
    }
    return "$spokenLoad, ${repsWords(reps)}"
}

// With what its page tells `beside` the lift, and with its note after everything.
@Composable
internal fun LoggedSet.spoken(numbers: Numbers, beside: String? = null): String {
    val logged = pluralStringResource(R.plurals.set_logged, lift.reps, "$number", numbers.load(lift.loadKg), "${lift.reps}")
    val onlyHere = if (isSent) null else stringResource(Design.string.only_here)

    return listOfNotNull(logged, onlyHere, beside, note.ifEmpty { null }).joinToString(", ")
}

@Composable
internal fun SetAhead.spoken(isCurrent: Boolean, numbers: Numbers): String =
    stringResource(if (isCurrent) R.string.set_current else R.string.set_planned, "$number", aim.spoken(numbers))
