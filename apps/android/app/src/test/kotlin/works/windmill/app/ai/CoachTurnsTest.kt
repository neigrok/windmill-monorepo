package works.windmill.app.ai

import java.io.File
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.measureTime
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.BrokenStores
import works.windmill.app.CoachCallsKeeper
import works.windmill.app.CoachQuestions
import works.windmill.app.CoachSeat
import works.windmill.app.PhoneDevice
import works.windmill.app.QuestionEnd
import works.windmill.app.QuestionMoment
import works.windmill.app.ServiceCalls
import works.windmill.app.StoredGymCoach
import works.windmill.app.account.AccountDoors
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.account.Person
import works.windmill.app.phoneDevice
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.coach.AnswerReport
import works.windmill.coach.AskedPicture
import works.windmill.coach.CoachCalls
import works.windmill.coach.CoachRefusal
import works.windmill.coach.CoachStands
import works.windmill.coach.FieldKey
import works.windmill.coach.Message
import works.windmill.coach.Standing
import works.windmill.core.AccountProgress
import works.windmill.core.AiFeature
import works.windmill.core.ApiFailure
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.Cause
import works.windmill.core.Device
import works.windmill.core.DoorCall
import works.windmill.core.Heard
import works.windmill.core.LaneName
import works.windmill.core.LeaveAnswer
import works.windmill.core.ProbeCoach
import works.windmill.core.Report
import works.windmill.core.TurnOver
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.SessionVault

class CoachTurnsTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(1, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    // One process of the app over the files of a phone, and all that it does ends as it is killed.
    private inner class Process(
        private val root: File,
        server: PlayedAiService,
        tests: CoroutineScope,
        private val phone: PhoneDevice = phoneDevice(root),
        life: Job = Job(tests.coroutineContext.job),
        third: ProductCoach = ProductCoach { _, _ -> null },
    ) : Staying {
        private val own = tests + life
        private val lane = phone.Lane()
        private val vault = SessionVault({ File(root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        private val answers = AiAnswersKeeper(phone, lane, server, vault, { }, own)
        private val passes = AiPasses(phone, lane, server, vault, { }, own)
        private val storedGymCoach = StoredGymCoach(phone)
        private val coaches = listOf(ProductCoach { device, whose -> coach(whose).takeUp(device, whose) }, ProductCoach(storedGymCoach::takeUp), third)
        private val calls = ServiceCalls(server, { told += it })
        val turns = CoachTurns(phone, lane, server, passes, calls, vault, { coaches }, this, { changes += 1 }, { _, _, _ -> overs += 1 }, own)
        private val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, own), { }, ::rests, own)
        private val doors = AccountDoors(server) { }
        private val allowances = AllowanceReader(server, passes) { told += it }
        val gym = CoachCallsKeeper(LaneName.GYM, storedGymCoach, turns, answers, allowances, doors, vault, own)
        val roadmap = CoachCallsKeeper(LaneName.ROADMAP, TypedInRoadmap(), turns, answers, allowances, doors, vault, own)
        val stays = mutableListOf<String>()

        // What we are told of the calls to our services.
        val told = mutableListOf<AppEvent>()

        // The turns that came to an end of their own.
        var overs = 0

        // How often the whole product was to be shown again.
        var changes = 0

        override fun begin() {
            stays += "begins"
        }

        override fun end() {
            stays += "ends"
        }

        // The account has come to rest.
        private fun rests() {
            gym.letGoOfOthers()
            roadmap.letGoOfOthers()
            turns.letGoOfOthers()
        }

        fun coach(whose: String?) = ProbeCoach(File(root, "chat of ${whose ?: "the phone"}").apply { mkdirs() }.path)

        fun chat(whose: String? = null) = coach(whose).chat().run { listOf(question, answer, state) }

        suspend fun turnsCoachOn() = answers.turn(AiFeature.COACH, isOn = true)

        fun types(question: String, whose: String? = null) = assertTrue(coach(whose).typeQuestion(question))

        suspend fun sends() = turns.ask(FieldKey()) { device, account -> coach(account).ask(device, account) } is AskedTurn.Runs

        suspend fun asks(question: String, whose: String? = null): Boolean {
            types(question, whose)
            return sends()
        }

        suspend fun losesSession(name: String) = assertTrue(vault.end(name))

        suspend fun asksGym(question: String): RunningTurn? {
            val gym = phone.lane(LaneName.GYM)
            val field = checkNotNull(gym.ask { it.gymQuestion(null) }.question)
            gym.ask { it.keepGymQuestion(field, question, null) }

            return (turns.ask(FieldKey()) { device, account -> device.askGymCoach(field, account).coach } as? AskedTurn.Runs)?.turn
        }

        suspend fun gymAnswer(conversation: String): Pair<String, Standing> {
            val answer = storedGymCoach.conversation(conversation)?.window(1, 1)?.single() as Message.Answer

            return answer.text to answer.standing
        }

        fun calls(keeper: CoachCallsKeeper, whose: String? = null, isOffline: Boolean = false): CoachCalls {
            val person = whose?.let { Person(it, name = "", email = "john@example.com", isPaused = false) }

            return keeper.calls(CoachSeat(person, isChanging = false, isOffline, onSignIn = { }, onUpdate = { }))
        }

        suspend fun sends(keeper: CoachCallsKeeper, whose: String? = null) = checkNotNull(calls(keeper, whose).onSend)(FieldKey(), null)

        suspend fun typesInGym(question: String) = checkNotNull(storedGymCoach.question(FieldKey())).keep(question, picture = null)

        // What `types` has kept, as the field of a chat in Roadmap.
        private inner class TypedInRoadmap : CoachQuestions {
            override suspend fun question(field: FieldKey) = object : QuestionMoment {
                override val text = coach(null).chat().draft.orEmpty()
                override val picture = null

                override suspend fun keep(text: String, picture: AskedPicture?) = QuestionEnd.NotWritten

                override fun begin(device: Device, conversation: String?, account: String?) = coach(account).ask(device, account)
            }

            override suspend fun report(report: AnswerReport): DoorCall? = null
        }

        // As a disk that is full: the chat is written under this name first, and here a folder has it.
        fun refusesWrites(isFull: Boolean) {
            val unfinished = File(root, "chat of the phone/probe_chat.new")
            assertTrue(if (isFull) unfinished.mkdir() else unfinished.delete())
        }

        suspend fun signsIn(name: String) {
            assertTrue(account.signIn(OpenedSession(name, Credential(name), name = "", email = "john@example.com")))
            until { account.progress is AccountProgress.Rests }
        }

        suspend fun signsOut(name: String) {
            val leaving = own.launch { account.askToLeave(name) }
            until { account.progress is AccountProgress.AsksToLeave }
            account.answer(LeaveAnswer.KEEP)
            leaving.join()
        }

        suspend fun dies() = own.coroutineContext.job.cancelAndJoin()
    }

    private suspend fun until(isSo: () -> Boolean) = withTimeout(30_000) {
        while (!isSo()) delay(10)
    }

    @Test
    fun `a question goes on without the page that asked it, and a second one waits for its turn`() = runBlocking {
        val rest = CompletableDeferred<String>()
        val server = PlayedAiService()
        server.says += events(later = listOf(rest)) { started(it) + text(2, "Big ") }
        val app = Process(folder.root, server, this)
        app.turnsCoachOn()

        val page = launch {
            app.asks("Big task")
            app.turns.finish()
        }
        until { app.chat() == listOf("Big task", "Big ", "running") }
        page.cancelAndJoin()
        assertEquals(listOf(false, listOf("begins")), listOf(app.asks("Small task"), app.stays))

        // The account came to rest, and it is the same person's.
        app.turns.letGoOfOthers()
        delay(200)
        assertEquals(1, server.openStreams)

        rest.complete(text(3, "answer") + ended(4))
        app.turns.finish()
        assertEquals("completed", app.chat().last())
        assertEquals(null, app.turns.running)
        assertEquals(listOf("begins", "ends") to 1, app.stays to app.overs)
        assertEquals(1, server.bodies.size)
        app.dies()
    }

    @Test
    fun `while Coach answers in one product a question in the other stays in its field and says where, until that has ended`() = runBlocking {
        val rest = CompletableDeferred<String>()
        val server = PlayedAiService()
        server.says += events(later = listOf(rest)) { started(it) + text(2, "Big ") }
        server.says += whole()
        server.says += events(isLeftOpen = true) { started(it) + text(2, "Small ") }
        val app = Process(folder.root, server, this)
        app.turnsCoachOn()
        app.typesInGym("Small task")
        app.asks("Big task")
        until { app.chat()[1] == "Big " }

        assertEquals(null, app.sends(app.gym))
        val heldUp = app.calls(app.gym)
        assertEquals(CoachRefusal(CoachRefusal.Why.AnsweringInRoadmap) to null, heldUp.refusal to heldUp.awaited)

        rest.complete(ended(3))
        until { app.turns.running == null }
        assertEquals(null, app.calls(app.gym).refusal)

        // The next answer there holds up nothing that was asked during this one.
        assertTrue(app.asks("Next task"))
        assertEquals(LaneName.ROADMAP to null, app.turns.running?.lane to app.calls(app.gym).refusal)
        app.turns.finish()

        assertTrue(app.sends(app.gym) != null)

        app.types("Last task")
        assertEquals(null, app.sends(app.roadmap))
        assertEquals(CoachRefusal(CoachRefusal.Why.AnsweringInGym), app.calls(app.roadmap).refusal)

        // Where the answer is its own, the room shows it on its way, and that says enough.
        assertEquals(null, app.sends(app.gym))
        assertEquals(null to true, app.calls(app.gym).let { it.refusal to (it.awaited != null) })
        app.dies()
    }

    @Test
    fun `why a question was not taken stands until the network is back or the next one goes, and an answer that failed leaves none`() = runBlocking {
        val rest = CompletableDeferred<String>()
        val server = PlayedAiService()
        val app = Process(folder.root, server, this, phoneDevice(folder.root) { })
        fun why() = app.calls(app.roadmap).refusal?.why
        app.turnsCoachOn()
        app.types("Big task")

        app.refusesWrites(true)
        assertEquals(null, withTimeout(30_000) { app.sends(app.roadmap) })
        until { why() == CoachRefusal.Why.DidNotAnswer }
        app.roadmap.hearNetworkBack()
        assertEquals(CoachRefusal.Why.DidNotAnswer, why())

        app.refusesWrites(false)
        server.isReached = false
        assertEquals(null, app.sends(app.roadmap))
        until { why() == CoachRefusal.Why.Offline }
        app.roadmap.hearNetworkBack()
        assertEquals(null, why())

        assertEquals(null, app.sends(app.roadmap))
        until { why() == CoachRefusal.Why.Offline }
        server.isReached = true
        server.says += events(later = listOf(rest)) { started(it) + text(2, "Big ") }
        app.sends(app.roadmap)
        assertEquals(null, why())

        rest.complete(failed(3))
        app.turns.finish()
        assertEquals(listOf("Big task", "failed", null), listOf(app.chat().first(), app.chat().last(), why()))
        app.dies()
    }

    @Test
    fun `what was said to one person, and what they were asked, is gone once they have left`() = runBlocking {
        val john = "John Doe"
        val server = PlayedAiService()
        val app = Process(folder.root, server, this)
        app.signsIn(john)
        app.types("Big task", john)

        val asked = async { app.sends(app.roadmap, john) }
        until { app.roadmap.consent != null }
        app.signsOut(john)
        assertEquals(null, withTimeout(30_000) { asked.await() })
        assertEquals(null, app.roadmap.consent)

        app.signsIn(john)
        app.turnsCoachOn()
        app.turns.finish()
        server.passRefused = PassRefused(404, "not_found")
        assertEquals(null, app.sends(app.roadmap, john))
        until { app.calls(app.roadmap, john).stands == CoachStands.Absent }

        app.signsOut(john)
        app.signsIn(john)
        val anew = app.calls(app.roadmap, john)
        assertEquals(CoachStands.Open to null, anew.stands to anew.refusal)
        assertEquals(emptyList<String>(), server.bodies)
        app.dies()
    }

    // Its words are written once a second at most, so each piece waits for that.
    @Test
    fun `while an answer in the gym grows its words alone are shown again, and the gym once it has ended`() = runBlocking {
        val pieces = List(3) { CompletableDeferred<String>() }
        val server = PlayedAiService()
        server.says += events(later = pieces) { started(it) }
        val app = Process(folder.root, server, this)
        app.turnsCoachOn()
        val running = checkNotNull(app.asksGym("Big task"))
        until { server.openStreams == 1 }
        val changesBefore = app.changes
        val writesBefore = running.textWrites

        for (place in 0..1) {
            delay(1_100)
            pieces[place].complete(text(place + 2, "Big "))
            until { running.textWrites == writesBefore + place + 1 }
        }
        assertEquals(changesBefore, app.changes)

        pieces.last().complete(text(4, "plan") + ended(5))
        app.turns.finish()
        assertTrue(app.changes > changesBefore)
        app.dies()
    }

    // What the model reads of the calls of its last answer.
    private fun PlayedAiService.results(): List<String> {
        val contents = Regex("\"content\":\"((?:[^\"\\\\]|\\\\.)*)\"").findAll(bodies.last())

        return contents.map { it.groupValues[1].replace("\\\"", "\"") }.toList()
    }

    @Test
    fun `a link that Coach asks for is asked of the gym's service for the person, and never without them`() = runBlocking {
        val john = "John Doe"
        val share = "{\"toolCall\":{\"id\":\"one\",\"name\":\"share_session\",\"input\":{\"sessionId\":\"big-workout\"}}}"
        val made = "{\"expiresAt\":1802592000000,\"token\":\"0123abcd\",\"url\":\"https://windmill.works/#/gym/shared/0123abcd\"}"
        val server = PlayedAiService()

        ServicesOnLoopback(listOf(folder.root)).use { services ->
            val phone = phoneDevice(folder.root)
            val app = Process(folder.root, server, this, phone)
            val synced = PlainNetwork(services.origin, lostAnswers = 0)
            val driver = Driver(phone, synced, { Holding.Kept(Credential("session of $it")) }, { }, this)
            driver.start()
            driver.hear(Heard.InFront)
            app.signsIn(john)
            app.turnsCoachOn()
            app.turns.finish()

            // Coach answers nobody whose log is still on its way.
            server.link = ServiceAnswer(200, made.toByteArray())
            server.says += events { started(it) + ended(2, "tool_calls", share) }
            server.says += whole()
            while (checkNotNull(app.asksGym("Big task")).ended.await() is TurnOver.Unrecorded) delay(50)
            assertEquals(listOf("POST /gym/v1/sessions/big-workout/share for John Doe"), server.linksAsked)
            assertEquals(listOf(made), server.results())

            // The service takes its time, and what Coach has said by then stands on the screen.
            val answers = CompletableDeferred<Unit>()
            server.link = ServiceAnswer(404, "{\"code\":\"unknown-record\"}".toByteArray())
            server.beforeLink = answers::await
            server.says += events { started(it) + text(2, "One moment.") + ended(3, "tool_calls", "{\"text\":\"One moment.\"},$share") }
            server.says += whole()
            val conversation = checkNotNull(checkNotNull(app.asksGym("Next task")).findConversation())
            until { server.linksAsked.size == 2 }
            withTimeout(30_000) { while (app.gymAnswer(conversation) != "One moment." to Standing.Working(latest = null)) delay(10) }
            answers.complete(Unit)
            app.turns.finish()
            assertEquals(listOf("{\"code\":\"refused\",\"message\":\"\"}"), server.results())
            val failures = app.told.map { (it as AppEvent.ApiRequestFailed).run { operation to failure } }
            assertEquals(listOf(ApiOperation.SHARE_WORKOUT to ApiFailure.HTTP), failures)

            // The session ends while the model answers.
            val calls = CompletableDeferred<String>()
            server.says += events(later = listOf(calls)) { started(it) }
            app.asksGym("Small task")
            until { server.openStreams == 1 }
            app.losesSession(john)
            calls.complete(ended(2, "tool_calls", share))
            app.turns.finish()
            assertEquals(2, server.linksAsked.size)
            app.dies()
            coroutineContext.job.cancelChildren()
        }
    }

    // As while the model prepares a change: it says nothing more for long, and the last words are what a person looks at.
    @Test
    fun `words that come right after others stand in the gym's conversation though nothing follows them, each time`() = runBlocking {
        val more = CompletableDeferred<String>()
        val rest = CompletableDeferred<String>()
        val server = PlayedAiService()
        server.says += events(later = listOf(CompletableDeferred(text(3, "plan")), more, rest)) { started(it) + text(2, "Big ") }
        val app = Process(folder.root, server, this)
        app.turnsCoachOn()

        val running = checkNotNull(app.asksGym("Big task"))
        val conversation = checkNotNull(running.findConversation())
        suspend fun untilItSays(words: String) =
            withTimeout(10_000) { while (app.gymAnswer(conversation) != words to Standing.Working(latest = null)) delay(10) }
        untilItSays("Big plan")
        more.complete(text(4, " for tonight"))
        untilItSays("Big plan for tonight")

        rest.complete(ended(5))
        app.turns.finish()
        assertEquals("Big plan for tonight" to Standing.Whole, app.gymAnswer(conversation))
        app.dies()
    }

    // Its last words would wait up to a second to be shown. Of several answers the quickest tells it from a machine that is busy.
    @Test
    fun `an answer is over as soon as the service has ended it, whatever words still wait to be shown`() = runBlocking {
        val server = PlayedAiService()
        val app = Process(folder.root, server, this)
        app.turnsCoachOn()

        val took = List(5) {
            val pieces = listOf(text(3, "plan "), text(4, "for tonight"), ended(5))
            server.says += events(later = pieces.map(::CompletableDeferred)) { started(it) + text(2, "Big ") }
            val conversation = checkNotNull(checkNotNull(app.asksGym("Big task")).findConversation())

            val left = measureTime { app.turns.finish() }
            assertEquals("Big plan for tonight" to Standing.Whole, app.gymAnswer(conversation))
            left
        }
        assertTrue("$took", took.min() < 500.milliseconds)
        app.dies()
    }

    @Test
    fun `Stop is shown at once, and what the service has begun is read to its end`() = runBlocking {
        val rest = CompletableDeferred<String>()
        val server = PlayedAiService()
        server.says += events(later = listOf(rest)) { started(it) + text(2, "Big ") }
        val app = Process(folder.root, server, this)
        app.turnsCoachOn()
        app.turns.finish()

        app.asks("Big task")
        until { app.chat()[1] == "Big " }
        app.turns.stop()
        assertEquals(true, app.turns.running?.isStopping)
        delay(200)
        assertEquals(1, server.openStreams)

        rest.complete(ended(3))
        app.turns.finish()
        assertEquals(listOf("Big task", "completed"), app.chat().let { listOf(it.first(), it.last()) })
        assertEquals(0, server.openStreams)
        app.dies()
    }

    @Test
    fun `an answer that breaks off is asked for again, and Stop cuts the wait for that short`() = runBlocking {
        val server = PlayedAiService()
        server.says += events { started(it) + text(2, "Big ") }
        server.says += List(20) { refusal(503, "overloaded") }
        val app = Process(folder.root, server, this)
        app.turnsCoachOn()
        app.turns.finish()

        app.asks("Big task")
        until { server.asked.lastOrNull().orEmpty().startsWith("result?after=2") }
        until { app.turns.running?.isReconnecting == true }
        app.turns.stop()
        withTimeout(30_000) { app.turns.finish() }
        assertEquals("stopped", app.chat().last())
        assertEquals(1, server.bodies.size)
        app.dies()
    }

    // It costs a call of its own, so nobody is asked about before they have turned Coach on.
    @Test
    fun `whoever comes to a conversation hears what holds their question up, and that it no longer does`() = runBlocking {
        val server = PlayedAiService()
        val app = Process(folder.root, server, this)
        fun why() = app.calls(app.roadmap).refusal?.why
        suspend fun opens(isOffline: Boolean = false) = checkNotNull(app.calls(app.roadmap, isOffline = isOffline).onOpen)()

        server.allowance = allowance(used = "0.15", held = "0.1")
        opens()
        assertEquals(emptyList<String>() to null, server.asked to why())

        app.turnsCoachOn()
        app.turns.finish()
        opens(isOffline = true)
        assertEquals(null, why())
        opens()
        assertEquals(CoachRefusal.Why.AllowanceHeld, why())

        server.allowance = null
        opens()
        assertEquals(CoachRefusal.Why.AllowanceHeld, why())

        server.allowance = allowance(used = "0.15", remaining = "0.1")
        opens()
        assertEquals(null, why())
        app.dies()
    }

    @Test
    fun `what an allowance says nothing of stands though something is left, and nothing is asked while an answer comes`() = runBlocking {
        val server = PlayedAiService()
        server.allowance = allowance(used = "0", remaining = "0.25")
        server.says += refusal(403, "device_bound")
        server.says += events(isLeftOpen = true) { started(it) + text(2, "Big ") }
        val app = Process(folder.root, server, this)
        fun why() = app.calls(app.roadmap).refusal?.why
        suspend fun opens() = checkNotNull(app.calls(app.roadmap).onOpen)()
        app.turnsCoachOn()
        app.types("Big task")

        app.sends(app.roadmap)
        until { why() == CoachRefusal.Why.SignIn }
        opens()
        assertEquals(CoachRefusal.Why.SignIn, why())

        server.allowance = allowance(used = "0.25")
        app.sends(app.roadmap)
        until { app.chat()[1] == "Big " }
        opens()
        assertEquals(null, why())
        app.dies()
    }

    @Test
    fun `whoever leaves has their turn ended and its connection closed, and the next person asks their own`() = runBlocking {
        val server = PlayedAiService()
        server.says += events(isLeftOpen = true) { started(it) + text(2, "Big ") }
        server.says += whole()
        val app = Process(folder.root, server, this)
        app.signsIn("John Doe")
        app.turnsCoachOn()
        app.turns.finish()

        app.asks("Big task", "John Doe")
        until { app.chat("John Doe")[1] == "Big " }
        app.signsOut("John Doe")
        until { app.turns.running == null }
        assertEquals(0, server.openStreams)
        assertEquals("interrupted" to 0, app.chat("John Doe").last() to app.overs)

        app.turnsCoachOn()
        app.turns.finish()
        assertTrue(app.asks("Small task"))
        app.turns.finish()
        assertEquals(listOf("Small task", "completed"), app.chat().let { listOf(it.first(), it.last()) })
        app.dies()
    }

    @Test
    fun `what a killed process left is read to its end by the job or by the person, and once`() = runBlocking {
        val server = PlayedAiService()
        server.says += events(isLeftOpen = true) { started(it) + text(2, "Big ") }
        val killed = Process(folder.root, server, this)
        killed.turnsCoachOn()
        killed.turns.finish()
        killed.asks("Big task")
        until { killed.chat()[1] == "Big " }
        killed.dies()

        server.says += whole()
        val next = Process(folder.root, server, this)
        List(2) { async { next.turns.finish() } }.awaitAll()
        assertEquals(listOf("Big task", "Done", "completed"), next.chat())
        assertEquals(1, server.bodies.size)
        assertEquals(1, server.asked.count { it.startsWith("result") })

        next.turns.finish()
        assertEquals(listOf("begins", "ends"), next.stays)
        next.dies()
    }

    @Test
    fun `a question sent while an older answer is read waits for it, and a second tap makes no second one`() = runBlocking {
        val server = PlayedAiService()
        server.says += events(isLeftOpen = true) { started(it) + text(2, "Big ") }
        val killed = Process(folder.root, server, this)
        killed.turnsCoachOn()
        killed.asks("Big task")
        until { killed.chat()[1] == "Big " }
        killed.dies()

        val rest = CompletableDeferred<String>()
        server.says += events(later = listOf(rest)) { started(it) + text(2, "Big ") }
        server.says += whole()
        val next = Process(folder.root, server, this)
        val sent = async { next.asks("Small task") }
        until { next.turns.running != null && server.openStreams == 1 }
        assertEquals(listOf("Big task", "Big ", "running"), next.chat())
        assertEquals(false, next.sends())
        assertEquals(true, sent.isActive)

        rest.complete(ended(3))
        assertEquals(true, sent.await())
        next.turns.finish()
        assertEquals(listOf("Small task", "Done", "completed"), next.chat())
        assertEquals(2, server.bodies.size)
        next.dies()
    }

    @Test
    fun `a question asked as the app looks for what was left waits for that, and is taken`() = runBlocking {
        val server = PlayedAiService()
        server.says += whole()
        val app = Process(folder.root, server, this)
        app.turnsCoachOn()
        app.types("Big task")

        val looks = launch { app.turns.finish() }
        val sent = async { app.sends() }
        assertEquals(true, sent.await())
        looks.join()

        app.turns.finish()
        assertEquals(listOf("Big task", "Done", "completed"), app.chat())
        app.dies()
    }

    @Test
    fun `a question sent between what two products had left waits for the second one too`() = runBlocking {
        val server = PlayedAiService()
        server.says += events(isLeftOpen = true) { started(it) + text(2, "Big ") }
        val killed = Process(folder.root, server, this)
        killed.turnsCoachOn()
        killed.asks("Big task")
        until { killed.chat()[1] == "Big " }
        killed.dies()

        server.says += List(2) { whole() }
        val isLooking = CompletableDeferred<Unit>()
        val mayGoOn = CountDownLatch(1)
        val next = Process(
            folder.root,
            server,
            this,
            third = { _, _ ->
                isLooking.complete(Unit)
                mayGoOn.await()
                null
            },
        )
        val looks = launch { next.turns.finish() }
        isLooking.await()
        next.types("Small task")
        val sent = async { next.sends() }
        delay(200)
        assertEquals(true, sent.isActive)

        mayGoOn.countDown()
        assertEquals(true, sent.await())
        looks.join()
        next.turns.finish()
        assertEquals(listOf("Small task", "Done", "completed"), next.chat())
        next.dies()
    }

    @Test
    fun `a question that fails as it begins leaves the way free for the next one`() = runBlocking {
        val server = PlayedAiService()
        server.says += whole()
        val app = Process(folder.root, server, this, life = SupervisorJob(coroutineContext.job))
        app.turnsCoachOn()

        val failed = runCatching { app.turns.ask(FieldKey()) { _, _ -> throw IOException("The disk is full.") } }
        assertEquals("The disk is full.", failed.exceptionOrNull()?.message)

        assertEquals(true, app.asks("Big task"))
        app.turns.finish()
        assertEquals(listOf("Big task", "Done", "completed"), app.chat())
        app.dies()
    }

    @Test
    fun `a question that never waits for the service holds up none that is sent beside it`() = runBlocking {
        val app = Process(folder.root, PlayedAiService(), this, phoneDevice(folder.root) { })
        app.turnsCoachOn()
        app.types("Big task")
        app.refusesWrites(true)

        val sent = List(2) { async { app.sends() } }.awaitAll()
        app.turns.finish()
        assertEquals(listOf(true, true) to emptyList<String>(), sent to app.stays)
        app.dies()
    }

    @Test
    fun `while the store refuses the end of an answer, we are told and the next question stays in its field`() = runBlocking {
        val rest = CompletableDeferred<String>()
        val server = PlayedAiService()
        server.says += events(later = listOf(rest)) { started(it) + text(2, "Big ") }
        val reports = mutableListOf<Report>()
        val app = Process(folder.root, server, this, phoneDevice(folder.root, reports::add))
        app.turnsCoachOn()
        app.asks("Big task")
        until { app.chat()[1] == "Big " }

        app.types("Small task")
        app.refusesWrites(true)
        rest.complete(ended(3))
        until { app.turns.running == null }
        server.says += List(2) { events { started(it) + ended(2) } }
        repeat(2) { assertEquals(false, app.sends()) }
        assertEquals(listOf("Big task", "running", "Small task"), app.chat().let { listOf(it.first(), it.last(), app.coach(null).chat().draft) })
        assertEquals(2, server.asked.count { it.startsWith("result") })

        // Each end that was refused is told once, and by our own words alone.
        val refused = List(3) { Report("coach.step", Cause.Failure("agent-host", code = null)) }
        assertEquals(refused, reports)

        app.refusesWrites(false)
        server.says += List(2) { whole() }
        assertEquals(true, app.sends())
        app.turns.finish()
        assertEquals(listOf("Small task", "Done", "completed"), app.chat())
        assertEquals(2, server.bodies.size)
        app.dies()
    }

    @Test
    fun `what an account left stays as it is while nobody is signed in, and is taken up as they come back`() = runBlocking {
        val server = PlayedAiService()
        server.says += events(isLeftOpen = true) { started(it) + text(2, "Big ") }
        val killed = Process(folder.root, server, this)
        killed.signsIn("John Doe")
        killed.turnsCoachOn()
        killed.turns.finish()
        killed.asks("Big task", "John Doe")
        until { killed.chat("John Doe")[1] == "Big " }
        killed.dies()

        val next = Process(folder.root, server, this)
        next.signsOut("John Doe")
        val asked = server.asked.toList()
        next.turns.finish()
        assertEquals(asked, server.asked)
        assertEquals("running", next.chat("John Doe").last())
        assertEquals(emptyList<String>(), next.stays)

        next.signsIn("John Doe")
        next.turnsCoachOn()
        server.says += whole()
        next.turns.finish()
        assertEquals("completed", next.chat("John Doe").last())
        next.dies()
    }
}
