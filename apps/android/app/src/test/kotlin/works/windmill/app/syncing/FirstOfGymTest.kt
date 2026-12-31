package works.windmill.app.syncing

import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.GymEnd
import works.windmill.app.GymKeeper
import works.windmill.app.LibraryRules
import works.windmill.app.LibraryWorkoutRules
import works.windmill.app.NothingOutside
import works.windmill.app.StoredGym
import works.windmill.app.StoredGymCoach
import works.windmill.app.UnsteadyGym
import works.windmill.app.libraryWeights
import works.windmill.app.phoneDevice
import works.windmill.app.sharesNothing
import works.windmill.core.Heard
import works.windmill.gym.log.LogRow
import works.windmill.gym.routines.LogReach
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Outcome
import works.windmill.system.Credential
import works.windmill.system.Holding

// A phone that is signed in and has all of its gym, of which a person sees the first before the rest is read.
class FirstOfGymTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // The app as it starts over what the last one has left.
    private inner class App(scope: CoroutineScope) {
        private val phone = phoneDevice(folder.root)
        val store = UnsteadyGym(StoredGym(phone))
        val keeper = GymKeeper(
            store,
            StoredGymCoach(phone),
            LibraryRules,
            LibraryWorkoutRules(phone),
            ::libraryWeights,
            NothingOutside,
            { sharesNothing(scope) },
            scope,
        )

        val gym get() = checkNotNull(keeper.gym)
        val workouts get() = checkNotNull(gym.workouts)
        val log get() = checkNotNull(gym.logs).log

        suspend fun trained(): List<Int> {
            val rows = checkNotNull(log.read()).page(1).days.flatMap { it.rows }

            return rows.filterIsInstance<LogRow.Trained>().map { it.workout.countOfSets }
        }

        suspend fun until(reach: LogReach) = withTimeout(30_000) {
            while (keeper.gym?.program?.logReach != reach) delay(10)
        }
    }

    private suspend fun StoredGym.now() = checkNotNull(read())

    // Leaves one workout that is over, with two sets of a movement, and one that is open, with one.
    private fun signedIn(test: suspend CoroutineScope.() -> Unit) = runBlocking {
        ServicesOnLoopback(listOf(folder.root)).use { services ->
            val phone = phoneDevice(folder.root)
            val gym = StoredGym(phone)
            val sessions = Sessions { account -> Holding.Kept(Credential("session of $account")) }
            val driver = Driver(phone, PlainNetwork(services.origin, lostAnswers = 0), sessions, { }, this)
            driver.start()
            driver.hear(Heard.InFront)
            withTimeout(30_000) {
                while (!gym.now().program.isWhole) delay(50)
            }

            suspend fun start(): String {
                assertEquals(GymEnd.Done, gym.now().workout.start(routine = null))

                return checkNotNull(gym.now().workout.open).id
            }

            suspend fun log(workout: String, number: Int, loadKg: Double) {
                val set = NewSet("back-squat", number, Lift(loadKg, 5))
                assertEquals(GymEnd.Done, gym.now().workout.log(workout, set, movesOn = false))
            }

            val over = start()
            log(over, 1, 100.0)
            log(over, 2, 102.5)
            assertEquals(GymEnd.Done, gym.now().workout.finish(over))
            log(start(), 1, 80.0)
            withTimeout(30_000) {
                while (checkNotNull(gym.now().workout.open).movements.any { shown -> shown.logged.any { !it.isSent } }) delay(50)
            }

            test()
        }
        coroutineContext.job.cancelChildren()
    }

    @Test
    fun `the open workout stands with its last time before the log is read, which is awaited and not called empty`() = signedIn {
        val app = App(this)
        val rest = CompletableDeferred<Unit>()
        app.store.held = rest

        app.keeper.look()
        app.until(LogReach.NotReadYet)
        val first = checkNotNull(app.workouts.open)
        assertEquals(1, first.countOfSets)
        assertEquals(102.5, app.gym.program.lastSet("back-squat")?.loadKg)
        assertTrue(app.gym.program.isWhole)
        assertNull(withTimeoutOrNull(300) { app.log.read() ?: "called unread" })

        rest.complete(Unit)
        app.until(LogReach.Whole)
        assertEquals(first, app.workouts.open)
        assertEquals(listOf(2), app.trained())
    }

    @Test
    fun `a set that is logged before the rest is read lands once, and stands before the person with it`() = signedIn {
        val app = App(this)
        val rest = CompletableDeferred<Unit>()
        app.store.held = rest

        app.keeper.look()
        app.until(LogReach.NotReadYet)
        val open = checkNotNull(app.workouts.open)
        val tapped = async { app.workouts.work.store.log(open.id, NewSet("back-squat", 2, Lift(82.5, 5)), movesOn = false) }
        delay(200)
        rest.complete(Unit)

        assertEquals(Outcome.Made(open.id), tapped.await())
        val logged = checkNotNull(checkNotNull(app.workouts.open).movement("back-squat")).logged
        assertEquals(listOf(Lift(80.0, 5), Lift(82.5, 5)), logged.map { it.lift })
        assertEquals(LogReach.Whole, app.gym.program.logReach)
        assertEquals(listOf(2), app.trained())
    }

    @Test
    fun `a rest that cannot be read is told as a log that cannot, and comes when a person asks again`() = signedIn {
        val app = App(this)
        val rest = CompletableDeferred<Unit>()
        app.store.held = rest

        app.keeper.look()
        app.until(LogReach.NotReadYet)
        app.store.opens = false
        rest.complete(Unit)
        app.until(LogReach.NotWhole)
        assertNull(app.log.read())
        assertEquals(1, app.workouts.open?.countOfSets)
        assertEquals(102.5, app.gym.program.lastSet("back-squat")?.loadKg)

        app.store.opens = true
        checkNotNull(app.gym.logs).work.store.readAgain()
        assertEquals(LogReach.Whole, app.gym.program.logReach)
        assertEquals(listOf(2), app.trained())
    }
}
