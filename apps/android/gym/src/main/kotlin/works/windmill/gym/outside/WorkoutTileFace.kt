package works.windmill.gym.outside

import android.content.res.Resources
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.words

// What the Quick Settings tile says, and what a tap on it does.
data class WorkoutTileFace(val label: String, val subtitle: String?, val act: Act) {
    sealed interface Act {
        data class LogSet(val card: WorkoutCard) : Act

        data class Open(val workout: String) : Act

        // It leads to the routines and starts nothing.
        data object Start : Act
    }
}

// Where `hidesSets` the tile names the routine alone.
fun workoutTileFace(open: Workout?, hidesSets: Boolean, words: Resources, loadDecimals: Int): WorkoutTileFace {
    if (open == null) {
        val whole = words.getString(R.string.start_workout)
        if (whole.length <= FULL_LABEL) return WorkoutTileFace(whole, subtitle = null, WorkoutTileFace.Act.Start)

        return WorkoutTileFace(words.getString(R.string.start), words.getString(R.string.workout), WorkoutTileFace.Act.Start)
    }

    val card = open.card(words, loadDecimals)
    val set = card.set
    if (set == null) {
        val whole = words.getString(R.string.open_workout)
        val label = if (whole.length <= FULL_LABEL) whole else words.getString(R.string.open_from_outside)

        return WorkoutTileFace(label, card.routine, WorkoutTileFace.Act.Open(open.id))
    }

    val numbers = Numbers(words.configuration.locales[0], loadDecimals)
    val subtitle = if (hidesSets) card.routine else set.lift.words(numbers)

    return WorkoutTileFace(words.getString(R.string.log_set), subtitle, WorkoutTileFace.Act.LogSet(card))
}

// A tile has one line of about as many letters. A longer label gives way to its verb, and the line under it says of what.
private const val FULL_LABEL = 14
