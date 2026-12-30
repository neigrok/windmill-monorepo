package works.windmill.app.probe

import android.content.Context
import android.content.pm.ApplicationInfo
import android.os.Process
import android.os.SystemClock
import java.util.zip.ZipFile
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import works.windmill.app.PhoneDevice
import works.windmill.core.Device
import works.windmill.core.maxPageBytes

// What the library weighs and costs on this phone.
data class BridgeFigures(
    val libraryBytes: Long,
    val loading: Duration,
    val firstAnswer: Duration,
    val emptyCall: CallCost,
) {
    companion object {
        fun measure(context: Context): BridgeFigures {
            // The first call brings the library in.
            val loading = timed(::maxPageBytes)
            val device = Device(PhoneDevice.start(context, context.filesDir, context.noBackupFilesDir))
            device.journal()
            val firstAnswer = SystemClock.elapsedRealtime() - Process.getStartElapsedRealtime()

            return device.use {
                BridgeFigures(
                    libraryBytes = libraryBytes(context.applicationInfo),
                    loading = loading,
                    firstAnswer = firstAnswer.milliseconds,
                    emptyCall = CallCost.measure { device.nowMs() },
                )
            }
        }

        // The store hands out an app in parts, and the library lies in one of them.
        private fun libraryBytes(app: ApplicationInfo): Long {
            val parts = listOf(app.sourceDir) + app.splitSourceDirs.orEmpty()
            return parts.sumOf { part ->
                ZipFile(part).use { zip ->
                    zip.entries().asSequence().filter { it.name.endsWith("/libdevice_android.so") }.sumOf { it.size }
                }
            }
        }
    }
}
