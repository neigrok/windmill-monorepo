package works.windmill.roadmap.kept

import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import works.windmill.roadmap.kept.RoadmapWork.Answer

@OptIn(ExperimentalCoroutinesApi::class)
class RoadmapWorkTest {
    private val store = RoadmapFake(
        listOf(FakeRoadmap("big", "Big roadmap", listOf(FakeStep("one"), FakeStep("two"), FakeStep("three", after = setOf("one"))))),
    )

    private fun TestScope.work() = RoadmapWork(store, backgroundScope)

    private fun done() = store.steps("big").filter { it.doneAt != null }.map { it.id }

    @Test
    fun `steps ticked one after another settle together, and what they unlocked is lit for a moment`() = runTest {
        val work = work()

        work.complete("big", "one")
        advanceTimeBy(1.seconds)
        work.complete("big", "two")
        advanceTimeBy(1_900.milliseconds)
        assertEquals(listOf(true, true, null), listOf("one", "two", "three").map(work::mark))
        assertEquals(listOf("one", "two"), done())

        advanceTimeBy(200.milliseconds)
        assertFalse(work.isSettling)
        assertEquals(setOf("three"), work.lit)

        advanceTimeBy(1.seconds)
        assertEquals(emptySet<String>(), work.lit)
    }

    @Test
    fun `a second tap at once is the first one's, and a later one takes the tick back`() = runTest {
        val work = work()

        assertTrue(work.complete("big", "one"))
        assertFalse(work.complete("big", "one"))
        advanceTimeBy(300.milliseconds)
        assertFalse(work.takeBack("big", "one"))
        runCurrent()
        assertEquals(listOf("one"), done())

        advanceTimeBy(300.milliseconds)
        assertTrue(work.takeBack("big", "one"))
        assertFalse(work.takeBack("big", "one"))
        runCurrent()
        assertEquals(emptyList<String>(), done())
        assertFalse(work.isSettling)

        advanceTimeBy(3.seconds)
        assertEquals(emptySet<String>(), work.lit)
    }

    @Test
    fun `a tick the store could not write is taken off again, and said`() = runTest {
        val work = work()
        store.writes = false

        work.complete("big", "one")
        runCurrent()

        assertEquals(null, work.mark("one"))
        assertEquals(Answer.Refused(Refusal.Other), work.answer)
    }

    @Test
    fun `a step stands until the store has answered, however long that takes`() = runTest {
        val work = work()
        store.held = CompletableDeferred()

        work.complete("big", "one")
        advanceTimeBy(10.seconds)
        assertTrue(work.isSettling)

        store.held?.complete(Unit)
        runCurrent()
        assertFalse(work.isSettling)
        assertEquals(setOf("three"), work.lit)
    }

    @Test
    fun `a second tap on Create while the first is under way makes nothing twice`() = runTest {
        val work = work()
        store.held = CompletableDeferred()

        repeat(2) { at -> work.create(NewStep("new $at", "big", "New step")) }
        runCurrent()
        assertTrue(work.isBusy)

        store.held?.complete(Unit)
        runCurrent()
        assertEquals(listOf("one", "two", "three", "new 0"), store.steps("big").map { it.id })
        assertEquals(Answer.StepsMade(listOf("new 0")), work.answer)
    }

    @Test
    fun `a plan whose text went with an ended app is read no more, and one the work still holds is`() = runTest {
        val plan = FakePlan("Big plan", listOf(PlannedStep("One", Hue.Olive, StepState.UpNext)))
        store.plans["# Big plan"] = plan
        val work = work()

        assertEquals(null, work.read(HELD_BY_WORK, into = null))
        assertEquals(plan, work.read("# Big plan", into = null))
        assertEquals(plan, work.read(HELD_BY_WORK, into = null))
        assertEquals(null, work.read(HELD_BY_WORK, into = "big"))
    }

    @Test
    fun `words on a step are not kept any more once its folder has taken the roadmap along`() = runTest {
        store.changeFolders { listOf(FakeFolder("work", "Work")) }
        store.change { roadmaps -> roadmaps.map { it.copy(folder = "work") } }
        val opened = store.moment.open("big") as Opening.Read
        val work = work()
        val edit = work.edit("big", "one")
        edit.follow(opened.roadmap)

        work.askAboutFolder(Folder("work", "Work"))
        runCurrent()
        work.confirm(checkNotNull(work.asked))
        runCurrent()
        assertEquals(emptyList<FakeRoadmap>(), store.moment.roadmaps)

        edit.note.write(Typed("Small words", over = ""))
        edit.keep()
        runCurrent()
        assertEquals(emptyMap<String, StepWords>(), store.drafts)
    }
}
