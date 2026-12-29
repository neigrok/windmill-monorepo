package works.windmill.gym.nottaken

import java.time.LocalDateTime
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Test
import works.windmill.gym.workout.Lift

class WorkoutDraftTest {
    private val zone = ZoneOffset.UTC

    private fun ms(hour: Int, minute: Int, second: Int = 0) = noon(hour, minute).toEpochSecond(ZoneOffset.UTC) * 1000 + second * 1000L

    private fun noon(hour: Int, minute: Int) = LocalDateTime.of(2026, 10, 22, hour, minute)

    private fun set(id: String, doneMs: Long) = DraftSet(id, "back-squat", Lift(100.0, 5), "", doneMs)

    private fun draft(startedMs: Long, finishedMs: Long, vararg sets: DraftSet, isOnlySets: Boolean = false) =
        WorkoutDraft("legs", "Legs", isOnlySets, startedMs, finishedMs, sets.toList())

    private fun WorkoutDraft.times() = listOf(startedMs, *sets.map { it.doneMs }.toTypedArray(), finishedMs)

    @Test
    fun `a workout moves whole with its start, to the second, and over a day`() {
        val opened = draft(ms(12, 0, 7), ms(12, 45, 9), set("first", ms(12, 5, 30)))

        val moved = opened.startingAt(noon(9, 30), zone)
        assertEquals(listOf(ms(9, 30, 7), ms(9, 35, 30), ms(10, 15, 9)), moved.times())

        val dayBefore = opened.startingAt(noon(12, 0).minusDays(1), zone)
        val day = 86_400_000L
        assertEquals(listOf(ms(12, 0, 7) - day, ms(12, 5, 30) - day, ms(12, 45, 9) - day), dayBefore.times())
    }

    @Test
    fun `a set after the end is held by moving the end into its minute, and nothing else moves`() {
        val opened = draft(ms(12, 0), ms(12, 45, 5), set("first", ms(12, 5)), set("late", ms(13, 10, 40)))

        val longer = opened.finishingAt(noon(13, 10), zone)
        assertEquals(listOf(ms(12, 0), ms(12, 5), ms(13, 10, 40), ms(13, 10, 40)), longer.times())

        val shorter = longer.finishingAt(noon(12, 50), zone)
        assertEquals(listOf(ms(12, 0), ms(12, 5), ms(13, 10, 40), ms(12, 50, 40)), shorter.times())
    }

    @Test
    fun `a set outside on either side comes within by its own time, and one in the first or last minute holds to the edge`() {
        val opened = draft(ms(12, 0, 30), ms(12, 45, 5), set("early", ms(11, 50, 10)), set("late", ms(13, 10, 40)))
        val early = opened.sets[0]
        val late = opened.sets[1]

        val moved = listOf(
            opened.doingAt(early, noon(12, 0), zone),
            opened.doingAt(early, noon(12, 1), zone),
            opened.doingAt(late, noon(12, 45), zone),
            opened.doingAt(late, noon(12, 44), zone),
            opened.doingAt(late, noon(12, 46), zone),
        )
        assertEquals(listOf(ms(12, 0, 30), ms(12, 1, 10), ms(12, 45, 5), ms(12, 44, 40), ms(12, 46, 40)), moved.map { it.doneMs })

        val alone = draft(ms(12, 0, 30), ms(12, 45, 5), early, isOnlySets = true)
        assertEquals(ms(12, 0, 10), alone.doingAt(early, noon(12, 0), zone).doneMs)
    }
}
