package works.windmill.app

import works.windmill.system.OkHttpNetwork

// Whom the app speaks to, and where it tells what fails.
internal object Services {
    const val ORIGIN = "https://windmill.works"
    const val REPORTS = BuildConfig.SENTRY_DSN

    fun network(): OkHttpNetwork = OkHttpNetwork(ORIGIN)
}
