package works.windmill.app

import android.app.Application
import kotlinx.coroutines.MainScope
import works.windmill.core.maxPageBytes

class WindmillApplication : Application() {
    val failures = FailureReports()

    private val phone = PhoneDevice({ PhoneDevice.start(this, filesDir, noBackupFilesDir) }, failures::send)
    private val scope = MainScope()
    val remembered = Remembered(PhoneMemory(phone), scope)
    val journal = JournalKeeper(StoredJournal(phone), scope) { maxPageBytes().toInt() }
    val gym = GymKeeper(StoredGym(phone), LibraryRules, LibraryWorkoutRules(phone), ::libraryWeights, scope)
    val roadmap = RoadmapKeeper(StoredRoadmap(phone), scope)

    override fun onCreate() {
        super.onCreate()
        failures.start(this, BuildConfig.SENTRY_DSN)
        remembered.read()
    }
}
