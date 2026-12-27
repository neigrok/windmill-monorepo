package works.windmill.app

import android.app.Application
import kotlinx.coroutines.MainScope
import works.windmill.core.maxPageBytes

class WindmillApplication : Application() {
    val failures = FailureReports()

    private val phone = PhoneDevice({ PhoneDevice.start(this, filesDir, noBackupFilesDir) }, failures::send)
    val journal = JournalKeeper(StoredJournal(phone), MainScope()) { maxPageBytes().toInt() }

    override fun onCreate() {
        super.onCreate()
        failures.start(this, BuildConfig.SENTRY_DSN)
    }
}
