package works.windmill.gym

import org.junit.Assert.assertEquals
import org.junit.Test
import works.windmill.gym.log.LogPages
import works.windmill.gym.log.OpenLog
import works.windmill.gym.log.WeighInDraft
import works.windmill.gym.nottaken.DraftSet
import works.windmill.gym.nottaken.NotTakenPages
import works.windmill.gym.nottaken.OpenFix
import works.windmill.gym.nottaken.OpenNotTaken
import works.windmill.gym.nottaken.OpenSet
import works.windmill.gym.nottaken.WorkoutDraft
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementDraft
import works.windmill.gym.routines.OpenPages
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.RoutineDraft
import works.windmill.gym.routines.RoutinePages
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.SetDraft

class OpenPagesTest {
    private val squat = Movement("squat", "Squat", Equipment.Barbell)
    private val set = SetDraft("squat", LoggedSet("first", 1, Lift(100.0, 5)))
    private val movement = MovementDraft(squat, squat, line = 0, PlanLine("squat"))

    @Test
    fun `the routines close for what is asked for from outside, but not over words that are typed`() {
        val untouched = OpenPages(routine = "legs", draft = RoutineDraft("legs", opened = null), isPicking = true, form = movement)
        val renamed = untouched.copy(draft = RoutineDraft("legs", opened = null, name = "Big day"))
        val inForm = untouched.copy(form = movement.copy(name = "Deep squat"))

        val left = listOf(untouched, renamed, inForm).map { RoutinePages(it).apply(RoutinePages::closePages).open }

        assertEquals(listOf(OpenPages(), renamed, inForm), left)
    }

    @Test
    fun `the log closes likewise, shows as much of itself as before, and says nothing again that was closed`() {
        val log = OpenLog(pages = 3, isWaitKnown = true)
        val untouched = log.copy(workout = "big", set = set, form = movement, weighIn = WeighInDraft("2026-10-23", 80.0, "80"))
        val noted = untouched.copy(set = set.copy(note = "Easy"))
        val renamed = untouched.copy(form = movement.copy(name = "Deep squat"))
        val weighed = untouched.copy(weighIn = untouched.weighIn?.copy(typed = "80.4"))

        val left = listOf(untouched, noted, renamed, weighed).map { LogPages(it).apply(LogPages::closePages).open }

        assertEquals(listOf(log, noted, renamed, weighed), left)
    }

    @Test
    fun `a workout that is put right stays with a set that is half typed`() {
        val first = DraftSet("first", "squat", Lift(100.0, 5), "", doneMs = 1_000)
        val fix = OpenFix(WorkoutDraft("big", routine = null, isOnlySets = false, startedMs = 0, finishedMs = 2_000, listOf(first)))
        val untouched = OpenNotTaken(isList = true, workout = "big", fix = fix.copy(set = OpenSet(first, number = 1)))
        val halfTyped = untouched.copy(fix = fix.copy(set = OpenSet(first, number = 1, typed = set.copy(reps = null))))
        val changed = untouched.copy(fix = fix.copy(draft = fix.opened.without("first")))

        val left = listOf(untouched, halfTyped, changed).map { NotTakenPages(it).apply(NotTakenPages::closePages).open }

        assertEquals(listOf(OpenNotTaken(), halfTyped, changed), left)
    }
}
