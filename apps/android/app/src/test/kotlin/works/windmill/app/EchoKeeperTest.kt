package works.windmill.app

import androidx.compose.runtime.snapshots.Snapshot
import java.io.File
import java.time.LocalDate
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.time.Duration
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.testTimeSource
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.account.Whose
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.syncing.Driver
import works.windmill.core.AccountProgress
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.EchoStep
import works.windmill.core.LaneName
import works.windmill.core.LeaveAnswer
import works.windmill.journal.LookingBack
import works.windmill.journal.Verdict
import works.windmill.system.Credential
import works.windmill.system.Method
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.SessionVault

// The keeper over the library's own stores, and a journal's service that a test speaks for. The time is the test's, and
// stands still while anything else is waited for.
@OptIn(ExperimentalCoroutinesApi::class)
class EchoKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    private val tonight = LocalDate.now()
    private val march = tonight.minusDays(200)
    private val may = tonight.minusDays(100)
    private val service = Service()
    private val told = mutableListOf<AppEvent>()

    // It finds words of these days in tonight's page. Of the other services only the one that keeps what a person said
    // about AI services gives an answer.
    private inner class Service : Network {
        val asked = mutableListOf<String>()
        var found = emptyList<LocalDate>()
        var echoes = "on"
        var status: Int? = null
        var before: suspend () -> Unit = { }

        // The account is new, so whoever signs in to it keeps the pages they wrote before.
        var greets = false
        private val useful = mutableSetOf<String>()

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (request.path == "/v1/me/ai-services") {
                val unasked = """{"answer":"unasked","answeredAt":null}"""
                val answer = if (echoes == "unasked") unasked else """{"answer":"$echoes","answeredAt":1000}"""
                return ServiceAnswer(200, """{"coach":$unasked,"talk":$unasked,"echoes":$answer}""".toByteArray())
            }
            if (greets && request.path.endsWith("/sync/hello")) return hello(request)
            if (!request.path.startsWith("/journal/v1/echoes")) return null

            asked += "${checkNotNull(request.credential).token} ${request.method} ${request.path.removePrefix("/journal/v1/")}"
            val list = list()
            before()
            status?.let { return ServiceAnswer(it, ByteArray(0)) }
            if (request.method == Method.GET) return ServiceAnswer(200, list.toByteArray())

            val words = request.path.split('/')
            if (words.last() == "useful") useful += words[words.size - 2]
            if (words.last() == "dismiss") found = emptyList()
            return ServiceAnswer(204, ByteArray(0))
        }

        private fun list(): String {
            val matches = found.map { day ->
                val isUseful = day.toString() in useful
                """{"day":"$day","text":"Task of $day","isSelf":true,"source":"typed","useful":$isUseful,"occurrenceHint":0}"""
            }
            val pages = if (matches.isEmpty()) "" else """{"day":"$tonight","matches":$matches}"""

            return """{"pages":[$pages],"pagesWritten":20,"floorWaived":false}"""
        }

        private fun hello(request: ServiceRequest): ServiceAnswer {
            val product = request.path.split('/')[1]
            val schema = request.headers.getValue("Sync-Schema")
            val nothing = """"holdsRecords":{"$product":false},"holdings":{"$product":{"count":0,"lastWrittenAt":null}}"""
            val service = """"serverTime":${System.currentTimeMillis()},"epoch":"Big epoch","schema":$schema,"minSchema":$schema"""
            val told = """{$service,"registry":"$product","as":"John Doe",$nothing}"""

            return ServiceAnswer(200, told.toByteArray())
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class App(private val test: TestScope) {
        private val scope = test.backgroundScope
        private val phone = phoneDevice(folder.root)
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        private val aiLane = phone.Lane()
        private val ai = AiAnswersKeeper(phone, aiLane, service, vault, { }, scope)
        private val journal: JournalKeeper = JournalKeeper(StoredJournal(phone), scope, { echoes.hearWords(it) }) { 1_000 }
        val echoes: EchoKeeper = EchoKeeper(phone, phone.Lane(), journal, ai, service, vault, told::add, test.testTimeSource)
        val lookingBack = LookingBack(echoes, scope)
        private val account = AccountKeeper(phone, service, vault, { }, { journal.readAgain() }, BrokenStores(phone, { }, scope), { }, ::rests, scope)
        private val driver = Driver(phone, service, vault::holding, { if (it == LaneName.JOURNAL) journal.readAgain() }, scope)
        private var watching: Job? = null

        val found get() = lookingBack.on(tonight).map { "${it.words}${if (it.isUseful) ", useful" else ""}" }

        private fun rests() {
            ai.readAgain()
            scope.launch { if (echoes.letGoOfOthers()) lookingBack.letGo() }
        }

        // Somebody is signed in, and the pages that the service quotes are here before they come to the journal.
        fun start() = apply {
            driver.start()
            signIn()
            hasPages(march to "Task of $march", may to "Task of $may")
            look()
        }

        // They come from another device, so nothing is looked for in them.
        fun hasPages(vararg pages: Pair<LocalDate, String>) = test.done {
            val here = checkNotNull(StoredJournal(phone).read())
            for ((day, words) in pages) here.save(day, words, over = "")
        }

        fun look() {
            journal.look()
            test.until { journal.open != null }
            test.done { journal.readAgain() }
        }

        fun signIn(name: String = "John Doe") {
            takesSeat(name)
            hearsAnswer()
        }

        private fun takesSeat(name: String) {
            test.done { account.signIn(OpenedSession(name, Credential(name), name = "", email = "somebody@example.com")) }
            test.until { account.progress == AccountProgress.Rests && account.whose is Whose.Persons }
        }

        // The journal is theirs while the answers are still those of the one before, for as long as a call would need to go
        // out on them. Nobody looks again until theirs are read whole.
        fun signInBeforeTheirAnswers(name: String) {
            val isJournalTheirs = CountDownLatch(1)
            scope.launch { aiLane.ask { isJournalTheirs.await() } }
            takesSeat(name)
            test.until { journal.noEchoes()?.account() == name }
            asksVault()

            isJournalTheirs.countDown()
            while (ai.isReading) {
                test.runCurrent()
                Thread.sleep(1)
            }
        }

        // What the person has said on another device.
        fun hearsAnswer() {
            ai.readAgain()
            test.until { !ai.isReading }
        }

        fun signOut() {
            scope.launch { account.askToLeave("John Doe") }
            // First the phone tries for a while to send what is left. The test's time goes no faster than that while, so
            // a call on its way is still waited for.
            test.until {
                test.advanceTimeBy(1.milliseconds)
                account.progress is AccountProgress.AsksToLeave
            }
            account.answer(LeaveAnswer.KEEP)
            test.until { account.progress == AccountProgress.Rests && account.whose == Whose.Phones }
        }

        fun comesToFront() {
            watching = scope.launch { lookingBack.watch() }
        }

        fun goesBehind() {
            watching?.cancel()
        }

        fun writes(words: String) {
            val writing = checkNotNull(journal.open).writing
            writing.typed(words, composing = false)
            writing.save()
            test.until { writing.given.words == words }
        }

        // It answers one after another.
        fun asksVault() = test.done { vault.sessions() }

        // So many calls have been made in all, and the last answer was heard.
        fun hasAsked(calls: Int) {
            test.until { service.asked.size == calls }
            test.done { echoes.letGoOfOthers() }
            assertEquals(calls, service.asked.size)
        }

        // Each time after the pause between two looks.
        fun looks(times: Int = 1) = repeat(times) {
            val calls = service.asked.size
            test.advanceTimeBy(15.seconds)
            hasAsked(calls + 1)
        }

        fun isStill() {
            val calls = service.asked.size
            test.advanceTimeBy(2.hours)
            hasAsked(calls)
        }
    }

    private fun TestScope.until(isSo: () -> Boolean) {
        val began = TimeSource.Monotonic.markNow()
        while (!isSo()) {
            check(began.elapsedNow() < 30.seconds) { "it is not so after 30 seconds: ${service.asked}, $told" }
            Snapshot.sendApplyNotifications()
            runCurrent()
            Thread.sleep(1)
        }
    }

    private fun TestScope.done(act: suspend () -> Unit) {
        val acting = backgroundScope.launch { act() }
        until { acting.isCompleted }
    }

    private val readsAll = "John Doe GET echoes?to=$tonight"
    private val readsTonight = "John Doe GET echoes?from=$tonight&to=$tonight"

    @Test
    fun `new echoes come by themselves while something may come of what was written last, and then the phone is still`() = runTest {
        val app = App(this).start()
        app.comesToFront()
        app.hasAsked(1)
        app.isStill()

        app.writes("Big task")
        service.found = listOf(may)
        app.looks()
        until { app.found == listOf("Task of $may") }
        assertEquals(tonight, app.lookingBack.arrivedOn)

        app.looks(times = 279)
        app.isStill()
        app.writes("Big task, done")
        app.looks()
        assertEquals(listOf(readsAll) + List(281) { readsTonight }, service.asked)
        assertEquals(emptyList<AppEvent>(), told)
    }

    @Test
    fun `what somebody dismissed does not come back from a reading that was asked before, not for a moment`() = runTest {
        val app = App(this).start()
        app.writes("Big task")
        service.found = listOf(may, march)
        app.comesToFront()
        until { app.found == listOf("Task of $may", "Task of $march") }

        val reading = CompletableDeferred<Unit>()
        service.before = { reading.await() }
        advanceTimeBy(15.seconds)
        until { service.asked.size == 2 }
        service.before = { }
        app.lookingBack.pressCount(tonight, tonight)
        until { app.lookingBack.day == tonight }
        app.lookingBack.answer(Verdict.NotUseful)

        // An answer that went out beside the reading would have been at the service before the vault is asked once more.
        val seen = mutableSetOf(app.found)
        runCurrent()
        app.asksVault()
        assertEquals(2, service.asked.size)
        reading.complete(Unit)
        until {
            seen += app.found
            service.asked.size == 3 && !app.lookingBack.isAnswering(tonight)
        }
        assertEquals(setOf(emptyList<String>()), seen)
        assertEquals("John Doe POST echoes/$tonight/dismiss", service.asked.last())
        assertEquals(listOf(AppEvent.JournalEcho(EchoStep.SHEET_OPENED), AppEvent.JournalEcho(EchoStep.DISMISSED)), told)
    }

    @Test
    fun `an answer that has to wait never goes to the pages of whoever signs in meanwhile`() = runTest {
        val app = App(this).start()
        app.writes("Big task")
        service.found = listOf(may, march)
        app.comesToFront()
        until { app.found.size == 2 }

        val marking = CompletableDeferred<Unit>()
        service.before = { marking.await() }
        app.lookingBack.pressCount(tonight, tonight)
        until { app.lookingBack.day == tonight }
        app.lookingBack.answer(Verdict.Useful)
        until { service.asked.size == 2 }
        app.goesBehind()

        app.signOut()
        app.signIn("Jane Doe")
        marking.complete(Unit)
        until { app.lookingBack.day == null }
        app.hasAsked(2)
        assertEquals(listOf(readsAll, "John Doe POST echoes/$tonight/$may/useful"), service.asked)
        assertEquals(listOf(AppEvent.JournalEcho(EchoStep.SHEET_OPENED), AppEvent.JournalEcho(EchoStep.USEFUL)), told)
    }

    @Test
    fun `whoever signs in next finds nothing of the echoes of the one before, whatever of them was under way`() = runTest {
        val app = App(this).start()
        app.writes("Big task")
        service.found = listOf(may, march)
        app.comesToFront()
        until { app.found.size == 2 }

        service.status = 503
        app.lookingBack.pressCount(tonight, tonight)
        until { app.lookingBack.day == tonight }
        app.lookingBack.answer(Verdict.NotUseful)
        until { app.lookingBack.hasFailed }

        // The look for the words of today waits behind the answer.
        val answering = CompletableDeferred<Unit>()
        service.status = null
        service.before = { answering.await() }
        app.writes("Big task, done")
        advanceTimeBy(14.seconds)
        app.lookingBack.answer(Verdict.Useful)
        until { service.asked.last() == "John Doe POST echoes/$tonight/$may/useful" }
        advanceTimeBy(1.seconds)

        app.signOut()
        app.signIn("Jane Doe")
        service.found = emptyList()
        service.before = { }
        answering.complete(Unit)
        until { service.asked.last() == "Jane Doe GET echoes?to=$tonight" }
        app.isStill()
        assertEquals(1, service.asked.count { it.startsWith("Jane Doe") })
        assertEquals(null to false, app.lookingBack.day to app.lookingBack.hasFailed)
        assertEquals(emptyList<String>(), app.found)
    }

    @Test
    fun `the first echoes of whoever signs in next are not told as new, though the one before still waited for an answer`() = runTest {
        val app = App(this).start()
        app.writes("Big task")
        service.found = listOf(may)
        app.comesToFront()
        until { app.found == listOf("Task of $may") }

        val answering = CompletableDeferred<Unit>()
        service.before = { answering.await() }
        app.lookingBack.pressCount(tonight, tonight)
        until { app.lookingBack.day == tonight }
        app.lookingBack.answer(Verdict.Useful)
        until { service.asked.size == 2 }

        app.signOut()
        app.signIn("Jane Doe")
        app.hasPages(march to "Task of $march", tonight to "Small task")
        app.look()
        service.found = listOf(march)
        service.before = { }
        answering.complete(Unit)
        until { app.found == listOf("Task of $march") }
        assertEquals(null, app.lookingBack.arrivedOn)
    }

    @Test
    fun `the day somebody wrote on is not looked up for whoever signs in next, though the service never answered before`() = runTest {
        val app = App(this).start()
        service.status = 503
        app.comesToFront()
        app.hasAsked(1)
        app.writes("Big task")

        app.signOut()
        service.status = null
        app.signIn("Jane Doe")
        until { service.asked.last() == "Jane Doe GET echoes?to=$tonight" }
        app.isStill()
        assertEquals(listOf(readsAll, "Jane Doe GET echoes?to=$tonight"), service.asked)
    }

    @Test
    fun `the echoes of whoever signs in next are read, though the answers of the one before stood until theirs had come`() = runTest {
        val app = App(this).start()
        app.comesToFront()
        app.hasAsked(1)

        app.signOut()
        app.signInBeforeTheirAnswers("Jane Doe")
        app.hasAsked(2)
        assertEquals(listOf(readsAll, "Jane Doe GET echoes?to=$tonight"), service.asked)
    }

    @Test
    fun `nothing is asked for whoever signs in next until they have answered themselves, though the one before had said yes`() = runTest {
        val app = App(this).start()
        app.comesToFront()
        app.hasAsked(1)

        app.signOut()
        service.echoes = "unasked"
        app.signInBeforeTheirAnswers("Jane Doe")
        app.isStill()
        assertEquals(listOf(readsAll), service.asked)
    }

    @Test
    fun `what somebody wrote before they signed in is not looked up for whoever comes after them`() = runTest {
        val app = App(this)
        app.look()
        app.writes("Big task")
        service.greets = true
        app.signIn()
        app.signOut()

        service.greets = false
        app.signIn("Jane Doe")
        app.comesToFront()
        app.hasAsked(1)
        app.isStill()
        assertEquals(listOf("Jane Doe GET echoes?to=$tonight"), service.asked)
    }

    @Test
    fun `an answer that the service did not take leaves the echoes as they were, and is told`() = runTest {
        val app = App(this).start()
        app.writes("Big task")
        service.found = listOf(may, march)
        app.comesToFront()
        until { app.found.size == 2 }

        service.status = 503
        done { assertFalse(app.echoes.answer(tonight, Verdict.NotUseful)) }
        assertEquals(listOf("Task of $may", "Task of $march"), app.found)
        val failure = told.filterIsInstance<AppEvent.ApiRequestFailed>().single()
        assertEquals(ApiOperation.MARK_ECHOES to 503.toUShort(), failure.operation to failure.status)

        // Of two marks the service takes the first alone, so the second one alone is made again.
        service.status = null
        service.before = { if ("$march" in service.asked.last()) service.status = 503 }
        done { assertFalse(app.echoes.answer(tonight, Verdict.Useful)) }
        assertEquals(listOf("Task of $may, useful", "Task of $march"), app.found)

        service.status = null
        service.before = { }
        done { assertTrue(app.echoes.answer(tonight, Verdict.Useful)) }
        assertEquals(listOf("Task of $may, useful", "Task of $march, useful"), app.found)
        val marks = listOf(may, march, march).map { "John Doe POST echoes/$tonight/$it/useful" }
        assertEquals(marks, service.asked.takeLast(3))
    }

    @Test
    fun `an echo that is followed leads to its words and no further, and the service hears of it`() = runTest {
        val app = App(this).start()
        app.writes("Big task")
        service.found = listOf(may)
        app.comesToFront()
        until { app.found == listOf("Task of $may") }

        app.lookingBack.pressCount(tonight, tonight)
        until { app.lookingBack.day == tonight }
        val echo = app.echoes.on(tonight).single()
        assertEquals("Task of $may".indices, echo.place)
        app.lookingBack.follow(echo)
        app.hasAsked(2)
        assertEquals(listOf(readsAll, "John Doe POST echoes/$tonight/$may/opened"), service.asked)
        assertEquals(listOf(AppEvent.JournalEcho(EchoStep.SHEET_OPENED), AppEvent.JournalEcho(EchoStep.FOLLOWED)), told)
    }

    @Test
    fun `a service that does not answer is asked less and less often`() = runTest {
        val app = App(this).start()
        app.writes("Big task")
        service.status = 503
        app.comesToFront()
        until { told.size == 1 }

        val began = testTimeSource.markNow()
        val asked = mutableListOf<Duration>()
        service.before = { asked += began.elapsedNow() }
        for ((calls, pause) in listOf(15, 30, 60, 120, 240, 240).withIndex()) {
            advanceTimeBy(pause.seconds)
            until { told.size == calls + 2 }
        }
        assertEquals(listOf(15, 45, 105, 225, 465, 705).map { it.seconds }, asked)
    }

    @Test
    fun `without a network nothing is asked, and what was written then is waited for from when it is back`() = runTest {
        val app = App(this).start()
        app.echoes.hearNetwork(isThere = false)
        app.comesToFront()
        app.writes("Big task")
        app.isStill()

        app.echoes.hearNetwork(isThere = true)
        app.hasAsked(1)
        app.looks(times = 280)
        app.isStill()
        assertEquals(listOf(readsAll) + List(280) { readsTonight }, service.asked)
    }

    @Test
    fun `who has turned Echoes off reads those found before, which are not new, and no others are looked for`() = runTest {
        service.echoes = "off"
        service.found = listOf(may)
        val app = App(this).start()
        app.writes("Big task")
        app.comesToFront()
        until { app.found == listOf("Task of $may") }
        assertEquals(null, app.lookingBack.arrivedOn)
        app.writes("Big task, done")
        app.isStill()

        app.goesBehind()
        app.comesToFront()
        app.hasAsked(2)
        assertEquals(listOf(readsAll, readsAll), service.asked)
    }

    @Test
    fun `nothing is asked before the person has said whether it may be, and then it is at once`() = runTest {
        service.echoes = "unasked"
        service.found = listOf(may)
        val app = App(this).start()
        app.writes("Big task")
        app.comesToFront()
        app.isStill()

        service.echoes = "on"
        app.hearsAnswer()
        until { app.found == listOf("Task of $may") }
    }

    @Test
    fun `the echoes found before are read as soon as the person has said that no others are to be looked for`() = runTest {
        service.echoes = "unasked"
        service.found = listOf(may)
        val app = App(this).start()
        app.writes("Big task")
        app.comesToFront()
        app.isStill()

        service.echoes = "off"
        app.hearsAnswer()
        until { app.found == listOf("Task of $may") }
        app.isStill()
        assertEquals(listOf(readsAll), service.asked)
    }

    @Test
    fun `the echoes are read once somebody has signed in, and looked for in what was written before that`() = runTest {
        val app = App(this)
        app.look()
        app.comesToFront()
        app.isStill()

        app.writes("Big task")
        service.greets = true
        app.signIn()
        app.hasAsked(1)
        app.looks()
        assertEquals(listOf(readsAll, readsTonight), service.asked)
    }

    @Test
    fun `whoever comes back after a sign-out finds no echoes until the service has told of them again`() = runTest {
        val app = App(this).start()
        app.writes("Big task")
        service.found = listOf(may)
        app.comesToFront()
        until { app.found == listOf("Task of $may") }

        app.signOut()
        service.status = 503
        app.signIn()
        app.hasAsked(2)
        assertEquals(emptyList<String>(), app.found)

        service.status = null
        app.goesBehind()
        app.comesToFront()
        until { app.found == listOf("Task of $may") }
    }

    @Test
    fun `whoever signs out leaves no echoes on the phone, and nothing more is asked for them`() = runTest {
        val app = App(this).start()
        app.writes("Big task")
        app.comesToFront()
        app.hasAsked(1)
        service.found = listOf(may)
        app.looks()
        until { app.found == listOf("Task of $may") && app.lookingBack.arrivedOn == tonight }

        app.signOut()
        until { app.lookingBack.arrivedOn == null }
        assertEquals(emptyList<String>(), app.found)
        val asked = service.asked.toList()
        app.writes("Big task, done")
        app.isStill()
        assertEquals(asked, service.asked)
    }
}
