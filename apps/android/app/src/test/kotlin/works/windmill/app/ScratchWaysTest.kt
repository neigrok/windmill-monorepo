package works.windmill.app

import android.os.Looper
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.time.Duration
import kotlin.concurrent.thread
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import works.windmill.app.account.Whose
import works.windmill.app.outside.Way
import works.windmill.core.AccountProgress
import works.windmill.gym.GymWay
import works.windmill.gym.workout.Outcome

@RunWith(RobolectricTestRunner::class)
@Config(application = PlayedApplication::class)
@OptIn(ExperimentalTestApi::class, ExperimentalCoroutinesApi::class)
abstract class ScratchPhone {
    protected val app = RuntimeEnvironment.getApplication() as PlayedApplication

    protected fun wayOf(phone: MainActivity): Any? {
        val held = MainActivity::class.java.getDeclaredField("way\$delegate").apply { isAccessible = true }.get(phone)
        return (held as androidx.compose.runtime.State<*>).value
    }

    protected fun stands(phone: MainActivity) = listOf(
        "way" to wayOf(phone),
        "page" to app.remembered.firstPage,
        "gym" to (app.gym.gym != null),
        "read" to app.gym.gym?.workouts?.isRead,
        "open" to (app.gym.gym?.workouts?.open != null),
        "front" to app.gym.isWorkoutInFront,
        "needed" to app.signIn.update.isNeeded,
        "asked" to app.signIn.update.isAsked,
        "whose" to app.account.whose,
        "progress" to app.account.progress,
    )

    protected fun step(test: ComposeUiTest) {
        test.mainClock.advanceTimeByFrame()
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(20))
        Snapshot.sendApplyNotifications()
        Thread.sleep(10)
    }
}

abstract class ScratchCold : ScratchPhone() {
    @Test
    fun `as it is`() = runEmptyComposeUiTest {
        val name = this@ScratchCold.javaClass.simpleName
        val burners = List(System.getenv("SCRATCH_BUSY").toInt()) { thread(isDaemon = true) { while (!Thread.interrupted()) Unit } }
        val phone = Robolectric.buildActivity(MainActivity::class.java, Way.InGym(GymWay.Routines).intent(app)).setup()
        var steps = 0
        fun until(what: String, isSo: () -> Boolean): Boolean {
            val began = System.nanoTime()
            while (!isSo()) {
                if (System.nanoTime() - began > 30_000_000_000) {
                    println("SCRATCH $name STUCK at $what after $steps steps: ${stands(phone.get())}")
                    return false
                }
                step(this)
                steps += 1
            }
            println("SCRATCH $name $what in ${(System.nanoTime() - began) / 1_000_000} ms, step $steps, way ${wayOf(phone.get())}")
            return true
        }

        var goesOn = until("page") { app.remembered.firstPage != null }
        app.signIn.typeCode("john@example.com", "123456")
        goesOn = goesOn && until("signed in") { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }
        goesOn = goesOn && until("asked") { app.signIn.update.isAsked }
        val started = app.scope.async {
            app.gym.readOnce()
            (checkNotNull(app.gym.gym?.workouts).work.store.start(routine = null) as Outcome.Made).workout
        }
        goesOn = goesOn && until("started") { started.isCompleted }
        if (goesOn) phone.newIntent(Way.InGym(GymWay.OpenWorkout(checkNotNull(app.gym.gym?.workouts?.open).id)).intent(app))
        goesOn = goesOn && until("front") { app.gym.isWorkoutInFront }
        println("SCRATCH $name then ${stands(phone.get())}")
        if (goesOn && !(app.signIn.update.isNeeded && !app.signIn.update.isAsked)) println("SCRATCH $name WRONG at the assertion: ${stands(phone.get())}")
        if (goesOn) phone.newIntent(Way.WriteTonight.intent(app))
        goesOn = goesOn && until("left") { !app.gym.isWorkoutInFront }
        println("SCRATCH $name ends well: $goesOn")
        burners.forEach { it.interrupt() }
        phone.close()
    }
}

class ScratchCold1Test : ScratchCold()
class ScratchCold2Test : ScratchCold()
class ScratchCold3Test : ScratchCold()
class ScratchCold4Test : ScratchCold()
class ScratchCold5Test : ScratchCold()
class ScratchCold6Test : ScratchCold()
class ScratchCold7Test : ScratchCold()
class ScratchCold8Test : ScratchCold()
class ScratchCold9Test : ScratchCold()
class ScratchCold10Test : ScratchCold()
class ScratchCold11Test : ScratchCold()
class ScratchCold12Test : ScratchCold()
class ScratchCold13Test : ScratchCold()
class ScratchCold14Test : ScratchCold()
class ScratchCold15Test : ScratchCold()
class ScratchCold16Test : ScratchCold()
class ScratchCold17Test : ScratchCold()
class ScratchCold18Test : ScratchCold()
class ScratchCold19Test : ScratchCold()
class ScratchCold20Test : ScratchCold()
