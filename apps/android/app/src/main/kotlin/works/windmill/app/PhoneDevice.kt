package works.windmill.app

import android.content.Context
import android.provider.Settings
import java.io.File
import java.util.TimeZone
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import works.windmill.core.Device
import works.windmill.core.DeviceStart
import works.windmill.core.FailedCall
import works.windmill.core.Report
import works.windmill.core.Turn

// The library over this phone's stores. The first call opens them, and where that fails the next one tries again. One
// call runs at a time, in the order they were asked for, and never on the main thread.
class PhoneDevice(private val start: () -> DeviceStart, private val tell: (Report) -> Unit) {
    private val lane = Dispatchers.IO.limitedParallelism(1)
    private var opened: Device? = null

    // None where the stores do not open.
    suspend fun <Answer> ask(call: (Device) -> Answer): Answer? = withContext(lane) { open()?.let(call) }

    // The day where the phone is, or none where its tables do not say.
    suspend fun today(): String? {
        val today = ask { it.today(TimeZone.getDefault().id) } ?: return null
        tell(today.turn)

        return today.day
    }

    fun tell(turn: Turn) = turn.reports.forEach(tell)

    private fun open(): Device? = opened ?: try {
        Device(start()).also { opened = it }
    } catch (failed: FailedCall.NotOpened) {
        tell(failed.report)
        null
    }

    companion object {
        // The part of Android that is updated on its own, and not the copy in the system's folder.
        private const val ZONE_TABLES = "/apex/com.android.tzdata/etc/tz/tzdata"

        fun start(context: Context, backedUp: File, leftOut: File) = DeviceStart(
            backedUp = backedUp.path,
            leftOut = leftOut.path,
            isPresent = true,
            boot = Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, 0).toString(),
            zoneTables = ZONE_TABLES,
        )
    }
}
