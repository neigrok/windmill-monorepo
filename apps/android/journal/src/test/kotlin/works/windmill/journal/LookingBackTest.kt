package works.windmill.journal

import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import works.windmill.design.over.SheetHeight

@OptIn(ExperimentalCoroutinesApi::class)
class LookingBackTest {
    private val tonight = LocalDate.of(2026, 10, 4)
    private val yesterday = LocalDate.of(2026, 10, 3)
    private val big = Echo(LocalDate.of(2026, 3, 14), "Big task", 0..7, EchoOrigin.Typed, isUseful = false)
    private val small = Echo(LocalDate.of(2025, 8, 22), "Small task", 0..9, EchoOrigin.Spoken, isUseful = true)
    private val service = PlayedEchoes(tonight to listOf(big, small), yesterday to listOf(small))

    private fun TestScope.open(day: LocalDate = tonight): LookingBack {
        val lookingBack = LookingBack(service, backgroundScope)
        lookingBack.pressCount(day, tonight)
        runCurrent()

        return lookingBack
    }

    private fun TestScope.serviceTakes(isTaken: Boolean) {
        service.isTaken.complete(isTaken)
        runCurrent()
        service.isTaken = CompletableDeferred()
    }

    @Test
    fun `a page is useful at once and said to be so once, and is not where the service did not take it`() = runTest {
        val lookingBack = open()

        lookingBack.answer(Verdict.Useful)
        lookingBack.answer(Verdict.NotUseful)
        runCurrent()
        assertEquals(listOf(true, true), lookingBack.on(tonight).map(Echo::isUseful))
        assertEquals(listOf(Verdict.Useful), service.answers)

        serviceTakes(false)
        assertEquals(listOf(false, true), lookingBack.on(tonight).map(Echo::isUseful))
        assertEquals(SheetHeight.Half to false, lookingBack.height to lookingBack.hasFailed)

        lookingBack.answer(Verdict.Useful)
        runCurrent()
        serviceTakes(true)
        lookingBack.answer(Verdict.Useful)
        runCurrent()
        assertEquals(listOf(true, true), lookingBack.on(tonight).map(Echo::isUseful))
        assertEquals(listOf(Verdict.Useful, Verdict.Useful), service.answers)
    }

    @Test
    fun `what is not useful is gone at once, and is back with a word where the service did not take it`() = runTest {
        val lookingBack = open()

        lookingBack.answer(Verdict.NotUseful)
        runCurrent()
        assertEquals(emptyList<Echo>(), lookingBack.on(tonight))
        assertEquals(SheetHeight.Down to false, lookingBack.height to lookingBack.hasFailed)

        serviceTakes(false)
        assertEquals(listOf(big, small), lookingBack.on(tonight))
        assertEquals(SheetHeight.Down to true, lookingBack.height to lookingBack.hasFailed)

        lookingBack.pressCount(tonight, tonight)
        runCurrent()
        lookingBack.answer(Verdict.NotUseful)
        assertEquals(false, lookingBack.hasFailed)

        serviceTakes(true)
        assertEquals(emptyList<Echo>(), lookingBack.on(tonight))
        assertEquals(listOf(small), lookingBack.on(yesterday))
        assertEquals(false, lookingBack.hasFailed)
    }

    @Test
    fun `whoever comes after a person who signed out finds no sheet, and hears nothing of an answer that failed`() = runTest {
        val lookingBack = open()
        lookingBack.answer(Verdict.NotUseful)
        lookingBack.pressCount(yesterday, tonight)
        runCurrent()

        lookingBack.letGo()
        serviceTakes(false)
        assertEquals(null to SheetHeight.Down, lookingBack.day to lookingBack.height)
        assertEquals(false, lookingBack.hasFailed)
    }

    @Test
    fun `the first echoes of a phone are introduced, on the page of today alone`() = runTest {
        service.areFirst = true

        val onYesterday = open(yesterday)
        assertEquals(false, onYesterday.introduces)

        onYesterday.pressCount(tonight, tonight)
        runCurrent()
        assertEquals(tonight to true, onYesterday.day to onYesterday.introduces)

        onYesterday.close()
        onYesterday.pressCount(tonight, tonight)
        runCurrent()
        assertEquals(false, onYesterday.introduces)
    }

    @Test
    fun `an echo is told of once until the journal comes to the front again, and a sheet that a person closed is told of`() = runTest {
        val lookingBack = open()
        lookingBack.show(big)
        lookingBack.rest(SheetHeight.Full)
        lookingBack.show(big)
        lookingBack.rest(SheetHeight.Half)
        lookingBack.pressCount(tonight, tonight)
        assertEquals(listOf(EchoStep.Opened, EchoStep.Shown, EchoStep.OpenedInFull, EchoStep.Closed), service.steps)

        service.steps.clear()
        lookingBack.watch()
        lookingBack.pressCount(tonight, tonight)
        runCurrent()
        lookingBack.show(big)
        lookingBack.answer(Verdict.NotUseful)
        lookingBack.close()
        assertEquals(listOf(EchoStep.Opened, EchoStep.Shown), service.steps)
    }
}
