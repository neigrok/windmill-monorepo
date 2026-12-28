package works.windmill.app

import android.app.Application
import android.content.res.Configuration
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import works.windmill.app.outside.NoticeKeeper
import works.windmill.app.outside.Outside
import works.windmill.app.outside.OutsideActs
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.FrontWatch
import works.windmill.app.syncing.Sessions
import works.windmill.core.Heard
import works.windmill.core.LaneName
import works.windmill.core.maxPageBytes
import works.windmill.system.NetworkWatch
import works.windmill.system.OkHttpNetwork

class WindmillApplication : Application() {
    val failures = FailureReports()

    val scope = MainScope()
    private val phone = PhoneDevice({ PhoneDevice.start(this, filesDir, noBackupFilesDir) }, failures::send)
    private val phoneFile = phone.Lane()
    val remembered = Remembered(PhoneMemory(phone, phoneFile), scope)
    val journal = JournalKeeper(StoredJournal(phone), scope) { maxPageBytes().toInt() }
    val notice = NoticeKeeper(phone, phoneFile)
    val outside = Outside(this, LibraryRules, notice, phone::now)
    val gym = GymKeeper(StoredGym(phone), StoredCoach(phone), LibraryRules, LibraryWorkoutRules(phone), ::libraryWeights, outside, scope)
    val outsideActs = OutsideActs(gym, outside, notice)
    val roadmap = RoadmapKeeper(StoredRoadmap(phone), scope)

    // Nobody can sign in yet, so there is no session and no store asks for one.
    private val driver = Driver(phone, OkHttpNetwork(BuildConfig.SERVICES), Sessions { null }, ::readAgain, scope)

    override fun onCreate() {
        super.onCreate()
        failures.start(this, BuildConfig.SENTRY_DSN)
        remembered.read()
        driver.start()

        val network = NetworkWatch(
            this,
            onBack = { driver.hear(Heard.NetworkBack) },
            onGone = { driver.hear(Heard.NetworkGone) },
        )
        registerActivityLifecycleCallbacks(
            FrontWatch(
                onFront = {
                    driver.hear(Heard.InFront)
                    network.start()
                },
                onBehind = {
                    network.stop()
                    driver.hear(Heard.Behind)
                },
            ),
        )
    }

    private suspend fun readAgain(lane: LaneName) = when (lane) {
        LaneName.JOURNAL -> journal.readAgain()
        LaneName.GYM -> gym.readAgain()
        LaneName.ROADMAP -> roadmap.readAgain()
    }

    // Its words and its colours are the phone's, which may change while a workout is under way.
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        scope.launch { outside.redraw() }
    }
}
