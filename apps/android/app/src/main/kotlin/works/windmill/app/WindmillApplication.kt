package works.windmill.app

import android.app.Application

class WindmillApplication : Application() {
    val failures = FailureReports()

    override fun onCreate() {
        super.onCreate()
        failures.start(this, BuildConfig.SENTRY_DSN)
    }
}
