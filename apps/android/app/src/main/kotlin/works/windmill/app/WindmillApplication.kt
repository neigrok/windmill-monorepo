package works.windmill.app

import android.app.Application
import android.content.res.Configuration
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import works.windmill.app.outside.NoticeKeeper
import works.windmill.app.outside.Outside
import works.windmill.app.outside.OutsideActs
import works.windmill.core.maxPageBytes

class WindmillApplication : Application() {
    val failures = FailureReports()

    val scope = MainScope()
    private val phone = PhoneDevice({ PhoneDevice.start(this, filesDir, noBackupFilesDir) }, failures::send)
    private val phoneFile = phone.Lane()
    val remembered = Remembered(PhoneMemory(phone, phoneFile), scope)
    val journal = JournalKeeper(StoredJournal(phone), scope) { maxPageBytes().toInt() }
    val notice = NoticeKeeper(phone, phoneFile)
    val outside = Outside(this, LibraryRules, notice, phone::now)
    val gym = GymKeeper(StoredGym(phone), LibraryRules, LibraryWorkoutRules(phone), ::libraryWeights, outside, scope)
    val outsideActs = OutsideActs(gym, outside, notice)
    val roadmap = RoadmapKeeper(StoredRoadmap(phone), scope)

    override fun onCreate() {
        super.onCreate()
        failures.start(this, BuildConfig.SENTRY_DSN)
        remembered.read()
    }

    // Its words and its colours are the phone's, which may change while a workout is under way.
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        scope.launch { outside.redraw() }
    }
}
