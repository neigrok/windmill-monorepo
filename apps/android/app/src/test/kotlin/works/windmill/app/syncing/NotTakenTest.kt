package works.windmill.app.syncing

import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.BrokenStores
import works.windmill.app.GymEnd
import works.windmill.app.GymMoment
import works.windmill.app.NewestGym
import works.windmill.app.NotTakenKeeper
import works.windmill.app.NothingOutside
import works.windmill.app.StoredGym
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.OpenedSession
import works.windmill.app.phoneDevice
import works.windmill.core.AccountProgress
import works.windmill.core.Heard
import works.windmill.core.LeaveAnswer
import works.windmill.gym.log.LogEnd
import works.windmill.gym.log.LogRow
import works.windmill.gym.log.PastWorkout
import works.windmill.gym.nottaken.NotTakenAct
import works.windmill.gym.nottaken.NotTakenWorkout
import works.windmill.gym.nottaken.Remedy
import works.windmill.gym.nottaken.WhyNotTaken
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.NewSet
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.SessionVault

// A set of John's that this phone logged while it had no network, and that came after another phone had finished the workout.
class NotTakenTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    // The products' services, beside a server that ends every session.
    private class Server(private val services: Network) : Network by services {
        override suspend fun send(request: ServiceRequest): ServiceAnswer? =
            if (request.path == "/v1/auth/logout") ServiceAnswer(204, ByteArray(0)) else services.send(request)
    }

    // This phone, with the account it was signed in to by hand.
    private inner class App(network: Network, private val scope: CoroutineScope) {
        val phone = phoneDevice(folder.newFolder("mine"))
        val gym = StoredGym(phone)
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        private val account = AccountKeeper(phone, network, vault, { }, { }, BrokenStores(phone, { }, scope), { }, { }, scope)
        val driver = Driver(phone, network, vault::holding, { }, scope)

        suspend fun signsIn(name: String) {
            assertTrue(account.signIn(OpenedSession(name, Credential("session of $name"), name = "John", email = "john@example.com")))
            assertEquals(AccountProgress.Rests, rests())
        }

        suspend fun leaves(name: String): AccountProgress {
            scope.launch(start = CoroutineStart.UNDISPATCHED) { account.askToLeave(name) }
            val asked = rests()
            account.answer(LeaveAnswer.KEEP)
            assertEquals(AccountProgress.Rests, rests())
            return asked
        }

        private suspend fun rests(): AccountProgress = withTimeout(30_000) {
            while (account.progress == null) delay(20)
            checkNotNull(account.progress)
        }
    }

    private suspend fun StoredGym.now(): GymMoment = checkNotNull(read())

    private suspend fun StoredGym.logs(lift: Lift) {
        val now = now().workout
        val workout = checkNotNull(now.open)
        val number = workout.movements.sumOf { it.logged.size } + 1
        assertEquals(GymEnd.Done, now.log(workout.id, NewSet("back-squat", number, lift), movesOn = false))
    }

    private suspend fun StoredGym.trained(): List<PastWorkout> {
        val history = checkNotNull(now().log.read())

        return history.page(1).days.flatMap { it.rows }.filterIsInstance<LogRow.Trained>().map { it.workout }
    }

    // The sets of each workout in the log.
    private suspend fun StoredGym.logged(): List<List<Lift>> {
        val history = checkNotNull(now().log.read())

        return trained().map { past -> checkNotNull(history.workout(past.id)).movements.flatMap { it.sets }.map { it.set.lift } }
    }

    private suspend fun until(holds: suspend () -> Boolean) = withTimeout(30_000) {
        while (!holds()) delay(50)
    }

    private fun missed(test: suspend (App, StoredGym) -> Unit) = runBlocking {
        val others = folder.newFolder("others")
        ServicesOnLoopback(listOf(others)).use { services ->
            val network = Server(PlainNetwork(services.origin, lostAnswers = 0))
            val app = App(network, this)
            app.driver.start()
            app.driver.hear(Heard.InFront)
            app.signsIn("John Doe")
            until { app.gym.now().program.isWhole }

            val other = phoneDevice(others)
            val sessions = Sessions { account -> Holding.Kept(Credential("session of $account")) }
            val driver = Driver(other, network, sessions, { }, this)
            driver.start()
            driver.hear(Heard.InFront)
            until { StoredGym(other).now().program.isWhole }

            assertEquals(GymEnd.Done, app.gym.now().workout.start(routine = null))
            until { StoredGym(other).now().workout.open != null }
            app.driver.hear(Heard.NetworkGone)
            StoredGym(other).now().workout.run { assertEquals(GymEnd.Done, finish(checkNotNull(open).id)) }
            until { StoredGym(other).trained().map { it.isUnsent } == listOf(false) }
            app.gym.logs(Lift(100.0, 5))
            val atTheRack = checkNotNull(app.gym.now().workout.open).movements.flatMap { it.logged }
            assertEquals(listOf(false), atTheRack.map { it.isSent })

            app.driver.hear(Heard.NetworkBack)
            until { app.gym.now().notTaken.workouts.isNotEmpty() }
            test(app, StoredGym(other))
        }
        coroutineContext.job.cancelChildren()
    }

    private fun NotTakenWorkout.told() = listOf(why, remedy, isOnlySets, sets.map { it.set.lift })

    private val told = listOf(WhyNotTaken.SetsMissed, Remedy.Retry, true, listOf(Lift(100.0, 5)))

    @Test
    fun `a set that missed its workout is put right, goes back into it by its time, and is there on the other phone`() = missed { app, other ->
        val newest = NewestGym(app.gym, NothingOutside)
        assertTrue(newest.read())
        val now = app.gym.now().notTaken
        val waiting = now.workouts.single()
        assertEquals(told, waiting.told())

        val draft = waiting.draft()
        val set = draft.sets.single()
        val unknown = draft.with(set.copy(movement = "nobody-knows-it"))
        val under = draft.with(set.copy(lift = Lift(-10.0, 5)))
        val mended = draft.with(set.copy(lift = Lift(102.5, 6), note = "Belt on", doneMs = draft.startedMs))
        assertEquals(listOf(WhyNotTaken.MovementGone, WhyNotTaken.LoadUnderZero, null), listOf(unknown, under, mended).map(now::trouble))

        assertEquals(LogEnd.Done, NotTakenKeeper(newest).perform(waiting.id, NotTakenAct.Fix(mended)))
        assertEquals(emptyList<NotTakenWorkout>(), app.gym.now().notTaken.workouts)
        until { other.logged() == listOf(listOf(Lift(102.5, 6))) }
        until { app.gym.logged() == listOf(listOf(Lift(102.5, 6))) }

        val history = checkNotNull(other.now().log.read())
        val sets = checkNotNull(history.workout(other.trained().single().id)).movements.flatMap { it.sets }
        assertEquals(listOf("Belt on"), sets.map { it.set.note })
    }

    @Test
    fun `what one account did not take is not told to the next one on this phone, and is there when its own comes back`() = missed { app, _ ->
        val asked = app.leaves("John Doe") as AccountProgress.AsksToLeave
        assertEquals(listOf(0uL, 0uL, 1uL), asked.unsent.map { it.refused })
        assertEquals(emptyList<NotTakenWorkout>(), app.gym.now().notTaken.workouts)

        app.signsIn("Jane Doe")
        until { app.gym.now().program.isWhole }
        assertEquals(emptyList<NotTakenWorkout>(), app.gym.now().notTaken.workouts)
        assertEquals(emptyList<List<Lift>>(), app.gym.logged())
        app.leaves("Jane Doe")

        // Until the whole log is here again nobody can say what mends it.
        app.driver.hear(Heard.NetworkGone)
        app.signsIn("John Doe")
        assertEquals(listOf(null), app.gym.now().notTaken.workouts.map { it.remedy })
        app.driver.hear(Heard.NetworkBack)
        until { app.gym.now().program.isWhole }
        assertEquals(listOf(told), app.gym.now().notTaken.workouts.map { it.told() })

        val newest = NewestGym(app.gym, NothingOutside)
        assertTrue(newest.read())
        val waiting = app.gym.now().notTaken.workouts.single()
        assertEquals(LogEnd.Done, NotTakenKeeper(newest).perform(waiting.id, NotTakenAct.Discard))
        assertEquals(emptyList<NotTakenWorkout>(), app.gym.now().notTaken.workouts)
        assertEquals(listOf(emptyList<Lift>()), app.gym.logged())
    }
}
