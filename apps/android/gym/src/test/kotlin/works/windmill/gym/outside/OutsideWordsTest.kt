package works.windmill.gym.outside

import android.content.res.Resources
import java.time.Duration
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Place
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutFake

// What stands outside the app, without the app.
@RunWith(RobolectricTestRunner::class)
class OutsideWordsTest {
    private val squats = PlanLine("back-squat", List(2) { SetTarget(5, 102.5) }, restSeconds = 90)
    private val program = ProgramFake(listOf(Routine("legs", "Legs", listOf(squats))))
    private val store = WorkoutFake(program)
    private val open: Workout get() = store.open!!

    private fun words(language: String = "en"): Resources {
        RuntimeEnvironment.setQualifiers(language)

        return RuntimeEnvironment.getApplication().resources
    }

    private fun begin(routine: String?) = runBlocking {
        store.start(routine)
        store.open = open.copy(place = Place(open.movements.firstOrNull()?.id, isHidden = false))
    }

    private fun logNext() = runBlocking {
        store.time = store.time.plusSeconds(60)
        val next = open.movements.first()
        store.log(open.id, NewSet(next.id, next.current.number, next.offer), movesOn = true)
    }

    private fun told(card: WorkoutCard) = listOf(card.routine, card.title, card.details, card.set?.number)

    @Test
    fun `a card tells the set that waits, and the rest once there is one`() {
        begin("legs")
        val start = open.startedAt.toEpochMilli()

        val first = open.card(words(), loadDecimals = 2)
        assertEquals(listOf("Legs", "102.5\u00A0kg × 5", "Back Squat · Set 1 of 2", 1), told(first))
        assertEquals(NewSet("back-squat", 1, Lift(102.5, 5)), first.set)
        assertEquals(listOf(start, start + Duration.ofHours(4).toMillis()), listOf(first.sinceMs, first.closesAtMs))

        logNext()
        val second = open.card(words("de"), loadDecimals = 2)
        assertEquals(listOf("Legs", "102,5\u00A0kg × 5", "Back Squat · Satz 2 von 2\nPausenvorgabe 1:30", 2), told(second))
        assertEquals(start + 60_000, second.sinceMs)

        logNext()
        val pastPlan = open.card(words(), loadDecimals = 2)
        assertEquals("Back Squat · Set 3\nRest target 1:30", pastPlan.details)
    }

    @Test
    fun `a card without a set to log says what to do in the app`() {
        begin(routine = null)
        val bare = open.card(words(), loadDecimals = 2)
        assertEquals(listOf("Free workout", "Free workout", "Pick a movement in the app.", null), told(bare))

        store.open = null
        begin("legs")
        logNext()
        val card = open.card(words(), loadDecimals = 2)
        val changed = listOf("Legs", "Nothing logged", "The workout changed. Check the current set.", null)
        assertEquals(changed, told(card.changedMeanwhile(words())))

        val again = listOf("Legs", "Nothing logged", "Gym could not save this change. Try again.", 2)
        assertEquals(again, told(card.notWritten(words())))
    }

    @Test
    fun `the tile says what a tap does, and a phone that hides sets names the routine alone`() {
        fun said(open: Workout?, language: String, hidesSets: Boolean = false) =
            workoutTileFace(open, hidesSets, words(language), loadDecimals = 2).run { listOf(label, subtitle) }

        assertEquals(listOf("Start workout", null), said(open = null, "en"))
        assertEquals(listOf("Starten", "Training"), said(open = null, "de"))

        begin(routine = null)
        assertEquals(listOf("Open workout", "Free workout"), said(open, "en"))
        assertEquals(listOf("Öffnen", "Freies Training"), said(open, "de"))

        store.open = null
        begin("legs")
        assertEquals(listOf("Log set", "102.5 × 5"), said(open, "en"))
        assertEquals(listOf("Satz eintragen", "102,5 × 5"), said(open, "de"))
        assertEquals(listOf("Log set", "Legs"), said(open, "en", hidesSets = true))
    }
}
