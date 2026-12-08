package works.windmill.app

import android.app.Application
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.SharedPreferences
import android.net.Uri
import java.io.File
import java.io.IOException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import works.windmill.gym.coach.LocalCoach
import works.windmill.gym.store.WorkoutControls
import works.windmill.platform.telemetry.Telemetry

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class OnboardingLaunchTests {
    private lateinit var context: Context
    private val failures = mutableListOf<String>()
    private val telemetry = object : Telemetry {
        override fun event(name: String, properties: Map<String, String>) = Unit
        override fun failure(operation: String, error: Throwable, properties: Map<String, String>) {
            assertEquals(emptyMap<String, String>(), properties)
            assertTrue(error is IOException)
            failures += operation
        }
    }

    private fun plain() = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)

    private fun mark() = context.getSharedPreferences(OnboardingLaunch.preferencesName, Context.MODE_PRIVATE).all

    @Before
    fun unmarkedInstall() {
        context = RuntimeEnvironment.getApplication()
        context.filesDir.listFiles()?.forEach { it.deleteRecursively() }
        File(context.applicationInfo.dataDir, "shared_prefs").deleteRecursively()
        context.deleteSharedPreferences(OnboardingLaunch.preferencesName)
    }

    @Test
    fun aPlainLaunchPresentsItOnceAndCommitsTheMarkBeforeItAnswers() {
        assertTrue(OnboardingLaunch(context, telemetry).presents(plain()))
        assertEquals(mapOf("presented" to true), mark())
        assertFalse(OnboardingLaunch(context, telemetry).presents(plain()))
        assertEquals(mapOf("presented" to true), mark())
        assertEquals(emptyList<String>(), failures)
    }

    @Test
    fun aMarkedInstallIsNeverPresentedItAtLaunch() {
        context.getSharedPreferences(OnboardingLaunch.preferencesName, Context.MODE_PRIVATE).edit().putBoolean("presented", true).commit()
        val launch = OnboardingLaunch(context, telemetry)
        assertEquals(listOf(false, false), listOf(launch.presents(plain()), launch.presents(plain())))
        assertEquals(mapOf("presented" to true), mark())
        assertEquals(emptyList<String>(), failures)
    }

    @Test
    fun aPhoneAnEarlierVersionExaminedIsPresentedTheIntroduction() {
        context.getSharedPreferences(OnboardingLaunch.preferencesName, Context.MODE_PRIVATE).edit().putBoolean("examined", true).commit()
        assertTrue(OnboardingLaunch(context, telemetry).presents(plain()))
        assertEquals(mapOf("examined" to true, "presented" to true), mark())
        assertFalse(OnboardingLaunch(context, telemetry).presents(plain()))
        assertEquals(emptyList<String>(), failures)
    }

    @Test
    fun aPhoneWithAnAccountIsPresentedTheIntroduction() {
        context.getSharedPreferences("works.windmill.session", Context.MODE_PRIVATE).edit().putString("user", "u.owner").commit()
        assertTrue(OnboardingLaunch(context, telemetry).presents(plain()))
        assertEquals(mapOf("presented" to true), mark())
        assertEquals(emptyList<String>(), failures)
    }

    @Test
    fun aPhoneWithStoredGymDataIsPresentedTheIntroduction() {
        File(context.filesDir, WorkoutControls.fileName).writeText("{\"shelves\":{\"u.other\":{}}}")
        File(context.filesDir, LocalCoach.fileName).writeText("{}")
        File(context.filesDir, "coach-photos/anon").mkdirs()
        context.getSharedPreferences("workout-notifications", Context.MODE_PRIVATE).edit().putBoolean("asked", true).commit()
        assertTrue(OnboardingLaunch(context, telemetry).presents(plain()))
        assertEquals(mapOf("presented" to true), mark())
        assertEquals(emptyList<String>(), failures)
    }

    @Test
    fun anUpdatedInstallIsPresentedTheIntroduction() {
        val install = context.packageManager.getPackageInfo(context.packageName, 0)
        install.firstInstallTime = 100L
        install.lastUpdateTime = 200L
        shadowOf(context.packageManager).installPackage(install)
        assertTrue(OnboardingLaunch(context, telemetry).presents(plain()))
        assertEquals(mapOf("presented" to true), mark())
        assertEquals(emptyList<String>(), failures)
    }

    @Test
    fun aDoorOpensWithoutItAndLeavesTheNextPlainLaunchToPresentIt() {
        val doors = listOf(
            Intent(Intent.ACTION_VIEW, Uri.parse("windmill://workout")),
            Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setData(Uri.parse("windmill://workout")),
            Intent("works.windmill.workout.OPEN"),
            Intent(Intent.ACTION_MAIN),
        )
        assertEquals(listOf(true, true, true, true, false), (doors + plain()).map { it.opensADoor })
        val launch = OnboardingLaunch(context, telemetry)
        assertEquals(listOf(false, false, false, false), doors.map { launch.presents(it) })
        assertEquals(emptyMap<String, Any>(), mark())
        assertTrue(launch.presents(plain()))
        assertEquals(mapOf("presented" to true), mark())
        assertEquals(listOf(false, false, false, false), doors.map { launch.presents(it) })
        assertEquals(emptyList<String>(), failures)
    }

    @Test
    fun aDoorReadsNothing() {
        val unavailable = object : ContextWrapper(context) {
            override fun getSharedPreferences(name: String, mode: Int): SharedPreferences = throw IOException()
        }
        assertFalse(OnboardingLaunch(unavailable, telemetry).presents(Intent(Intent.ACTION_VIEW, Uri.parse("windmill://workout"))))
        assertEquals(emptyList<String>(), failures)
    }

    @Test
    fun aDamagedMarkReadsAsUnset() {
        val file = File(context.applicationInfo.dataDir, "shared_prefs/${OnboardingLaunch.preferencesName}.xml")
        file.parentFile!!.mkdirs()
        file.writeText("corrupt")
        assertTrue(OnboardingLaunch(context, telemetry).presents(plain()))
        assertEquals(mapOf("presented" to true), mark())
        assertFalse(OnboardingLaunch(context, telemetry).presents(plain()))
        assertEquals(emptyList<String>(), failures)
    }

    @Test
    fun aMarkThatCannotBeReadPresentsNothingAndReportsTheStorageBoundary() {
        val unavailable = object : ContextWrapper(context) {
            override fun getSharedPreferences(name: String, mode: Int): SharedPreferences = throw IOException()
        }
        assertFalse(OnboardingLaunch(unavailable, telemetry).presents(plain()))
        assertEquals(listOf("onboarding_storage"), failures)
    }

    @Test
    fun aMarkThatCannotBeCommittedPresentsNothingAndReportsTheStorageBoundary() {
        val prefs = context.getSharedPreferences(OnboardingLaunch.preferencesName, Context.MODE_PRIVATE)
        val unavailable = object : ContextWrapper(context) {
            override fun getSharedPreferences(name: String, mode: Int): SharedPreferences = object : SharedPreferences by prefs {
                override fun edit(): SharedPreferences.Editor {
                    val editor = prefs.edit()
                    return object : SharedPreferences.Editor by editor {
                        override fun putBoolean(key: String?, value: Boolean): SharedPreferences.Editor = this
                        override fun commit(): Boolean = false
                    }
                }
            }
        }
        assertFalse(OnboardingLaunch(unavailable, telemetry).presents(plain()))
        assertEquals(listOf("onboarding_storage"), failures)
        assertEquals(emptyMap<String, Any>(), mark())
    }
}
