package works.windmill.app

import works.windmill.system.OkHttpNetwork

// Whom the app speaks to, and where it tells what fails: the machine at the other end of the cable, which has no certificate.
internal object Services {
    const val ORIGIN = "http://127.0.0.1:8972"
    const val REPORTS = "http://probe@127.0.0.1:8971/1"

    fun network(): OkHttpNetwork = OkHttpNetwork.withoutTls(ORIGIN)
}
