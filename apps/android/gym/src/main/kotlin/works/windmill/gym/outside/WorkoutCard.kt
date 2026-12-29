package works.windmill.gym.outside

import android.content.res.Resources
import kotlinx.serialization.Serializable
import works.windmill.gym.R
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.clock
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Workout

// The workout under way as its notification tells it. It can be written down, so a card that is tapped says by itself what
// it showed, also where the store cannot be read.
@Serializable
data class WorkoutCard(
    val workout: String,

    // The one thing beside the clock that a phone which hides what is sensitive may show.
    val routine: String,
    val title: String,
    val text: String,
    val rest: String?,

    // What Log set logs. None where there is nothing to log.
    val set: NewSet?,

    // The clock runs from the last set, or from the start before there is one.
    val sinceMs: Long,
    val closesAtMs: Long,
) {
    val details get() = listOfNotNull(text, rest).joinToString("\n")

    // The numbers do not stand any more, so there is nothing to log until they are seen in the app.
    fun changedMeanwhile(words: Resources) = copy(
        title = words.getString(R.string.nothing_logged),
        text = words.getString(R.string.check_current_set),
        rest = null,
        set = null,
    )

    // The set waits still, and may be tried again.
    fun notWritten(words: Resources) = copy(
        title = words.getString(R.string.nothing_logged),
        text = words.getString(R.string.gym_not_saved),
        rest = null,
    )
}

fun Workout.card(words: Resources, loadDecimals: Int): WorkoutCard {
    val routine = routine ?: words.getString(R.string.free_workout)
    val since = (lastSetAt ?: startedAt).toEpochMilli()
    val waiting = movement(place.movement) ?: return WorkoutCard(
        id,
        routine,
        title = routine,
        text = words.getString(R.string.pick_movement_in_app),
        rest = null,
        set = null,
        since,
        closesAt.toEpochMilli(),
    )

    val number = waiting.current.number
    val planned = waiting.plannedSets
    val place = when {
        planned != null && number <= planned -> words.getString(R.string.set_of_all, "$number", "$planned")
        else -> words.getString(R.string.set_number, "$number")
    }
    val numbers = Numbers(words.configuration.locales[0], loadDecimals)

    return WorkoutCard(
        id,
        routine,
        title = "${words.getString(R.string.kg_in_all, numbers.load(waiting.offer.loadKg))} × ${waiting.offer.reps}",
        text = "${waiting.movement.name} · $place",
        rest = waiting.restSeconds?.takeIf { lastSetAt != null }?.let { words.getString(R.string.rest_target, clock(it)) },
        set = NewSet(waiting.id, number, waiting.offer),
        since,
        closesAt.toEpochMilli(),
    )
}
