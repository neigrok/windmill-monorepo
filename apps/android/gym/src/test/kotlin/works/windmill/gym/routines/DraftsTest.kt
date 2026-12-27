package works.windmill.gym.routines

import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DraftsTest {
    private val squat = Movement("squat", "Squat", Equipment.Barbell)
    private val press = Movement("press", "Press", Equipment.Dumbbell)
    private val squatLine = PlanLine("squat", List(3) { SetTarget(5, 100.0) }, restSeconds = 120)
    private val pressLine = PlanLine("press")
    private val routine = Routine("legs", "Big routine", position = 2, listOf(squatLine, pressLine))

    @Test
    fun `a draft is changed until it is as it was opened again`() {
        val draft = RoutineDraft("legs", routine)
        val moved = draft.withLineMoved(0, 1)

        assertFalse(draft.isChanged)
        assertTrue(moved.isChanged)
        assertEquals(listOf("press", "squat"), moved.lines.map { it.movement })
        assertFalse(moved.withLineMoved(1, 0).isChanged)
    }

    @Test
    fun `a movement that was changed goes with the last line that names it`() {
        val renamed = MovementDraft(squat, squat, line = 0, squatLine, name = "Deep squat")
        val twice = RoutineDraft("legs", routine).with(renamed).with(MovementDraft(squat, squat, line = null, PlanLine("squat")))
        val renaming = MovementChange(squat, squat.copy(name = "Deep squat"))

        val draft = RoutineDraft("legs", routine).with(renamed)

        assertEquals(listOf(renaming), draft.save.movements)
        assertEquals(emptyList<MovementChange>(), draft.withoutLine(0).save.movements)
        assertEquals(3, twice.lines.size)
    }

    @Test
    fun `a form over a line replaces that line, and one that adds comes last`() {
        val edited = MovementDraft(squat, squat, line = 0, squatLine, restSeconds = 60)
        val added = MovementDraft(press, press, line = null, PlanLine("press"), restSeconds = 90)
        val draft = RoutineDraft("legs", routine).with(edited).with(added)

        assertEquals(listOf(squatLine.copy(restSeconds = 60), pressLine, pressLine.copy(restSeconds = 90)), draft.lines)
        assertEquals(emptyList<MovementChange>(), draft.save.movements)
    }

    @Test
    fun `a count that grows again finds its rows, and new ones are like the last`() {
        val targets = TargetsDraft(listOf(SetTarget(10, 16.0), SetTarget(8, 18.0)))
        val fewer = targets.withCount(1, most = 4)

        assertEquals(listOf(SetTarget(10, 16.0)), fewer.sets)
        assertEquals(targets, fewer.withCount(2, most = 4))
        assertEquals(listOf(10, 8, 8), fewer.withCount(3, most = 4).sets.map { it.reps })
        assertEquals(4, targets.withCount(99, most = 4).rows.size)
        assertEquals(99, targets.withCount(99, most = 4).count)
    }

    @Test
    fun `sets that vary no more have the first one's target`() {
        val targets = TargetsDraft(listOf(SetTarget(10, 16.0), SetTarget(8, 18.0)))

        assertTrue(targets.areVaried)
        assertEquals(List(2) { SetTarget(10, 16.0) }, targets.varied(false).sets)
        assertEquals(targets.sets, targets.varied(true).sets)
    }

    @Test
    fun `a load is read and written with the mark of the language`() {
        val german = Numbers(Locale.GERMANY, decimals = 2)
        val english = Numbers(Locale.US, decimals = 2)

        assertEquals("22,5", german.load(22.5))
        assertEquals("−22.25", english.load(-22.25))
        assertEquals("100", english.load(100.0))
        assertEquals(22.5, german.typedLoad("22,5"))
        assertEquals(72.0, german.typedLoad("72,"))
        assertEquals(-20.0, english.typedLoad("−20"))
        assertEquals("0", english.load(checkNotNull(english.typedLoad("−0"))))
        assertNull(english.typedLoad(""))
        assertNull(english.typedLoad("−"))
    }

    @Test
    fun `digits are Latin where the language has its own`() {
        val bengali = Numbers(Locale.forLanguageTag("bn-BD"), decimals = 2)

        assertEquals("22.5", bengali.load(22.5))
    }
}
