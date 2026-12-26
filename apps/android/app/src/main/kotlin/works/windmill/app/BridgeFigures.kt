package works.windmill.app

import android.content.pm.ApplicationInfo
import android.os.Process
import android.os.SystemClock
import java.util.zip.ZipFile
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import works.windmill.core.Device
import works.windmill.core.uniffiEnsureInitialized

// What the library weighs and costs on this phone.
data class BridgeFigures(
    val libraryBytes: Long,
    val loading: Duration,
    val firstAnswer: Duration,
    val emptyCall: CallCost,
) {
    fun lines(): List<String> = listOf(
        "The library: $libraryBytes bytes",
        "Loading it: $loading",
        "From the process's start to its first answer: $firstAnswer",
        "A call that does nothing: $emptyCall",
    )

    companion object {
        fun measure(app: ApplicationInfo): BridgeFigures {
            val loading = timed(::uniffiEnsureInitialized)
            val device = Device()
            val firstAnswer = SystemClock.elapsedRealtime() - Process.getStartElapsedRealtime()

            return device.use {
                BridgeFigures(
                    libraryBytes = libraryBytes(app),
                    loading = loading,
                    firstAnswer = firstAnswer.milliseconds,
                    emptyCall = CallCost.measure { device.step() },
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
