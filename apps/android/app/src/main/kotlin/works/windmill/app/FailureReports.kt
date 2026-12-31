package works.windmill.app

import android.content.Context
import io.sentry.Sentry
import io.sentry.SentryEvent
import io.sentry.SentryLevel
import io.sentry.android.core.SentryAndroid
import io.sentry.android.core.SentryAndroidOptions
import io.sentry.protocol.Mechanism
import io.sentry.protocol.SentryException
import io.sentry.protocol.SentryStackFrame
import io.sentry.protocol.SentryStackTrace
import works.windmill.core.Cause
import works.windmill.core.Report

// Sentry writes a crash down only after the report that is being sent, and waits 15 seconds for its turn. By then the net has
// to have failed: Sentry's door has two addresses, and on a net that does not answer each takes as long as this.
private const val LONGEST_SILENCE_MS = 7_000

// What failed, told to us: a crash of the app or of its library, and a call that failed. SentReport says how much.
class FailureReports {
    fun start(context: Context, dsn: String) {
        if (dsn.isEmpty()) return

        SentryAndroid.init(context) { options -> configure(options, dsn) }
    }

    fun configure(options: SentryAndroidOptions, dsn: String) {
        options.dsn = dsn
        options.isMemoryLimiterEnabled = true
        options.connectionTimeoutMillis = LONGEST_SILENCE_MS
        options.readTimeoutMillis = LONGEST_SILENCE_MS
        options.setTransportFactory(::KeptReports)

        options.isCollectAdditionalContext = false
        options.isEnableAutoSessionTracking = false
        options.enableAllAutoBreadcrumbs(false)
        options.isAttachScreenshot = false
        options.isAttachViewHierarchy = false
        options.isAttachAnrThreadDump = false
        options.tracesSampleRate = null
        options.sessionReplay.sessionSampleRate = null
        options.sessionReplay.onErrorSampleRate = null
        options.logs.isEnabled = false
        options.metrics.isEnabled = false

        options.setBeforeBreadcrumb { _, _ -> null }
        options.setBeforeSend { event, hint ->
            hint.clearAttachments()
            SentReport.from(event)
        }
    }

    // A message does not leave, so a failed call is told as an exception whose stack is the call, and the place of a panic in it.
    fun send(report: Report) {
        val call = SentryStackFrame()
        call.function = report.call
        call.setInApp(true)

        val failed = SentryException()
        val caught = Mechanism()
        caught.setHandled(true)
        failed.mechanism = caught

        when (val cause = report.cause) {
            is Cause.Panic -> {
                failed.type = "RustPanic"
                caught.type = "panic"
                failed.stacktrace = SentryStackTrace(listOfNotNull(call, place(cause)))
            }

            is Cause.Failure -> {
                failed.type = listOfNotNull(cause.word, cause.code).joinToString(" ")
                caught.type = "failure"
                failed.stacktrace = SentryStackTrace(listOf(call))
            }
        }

        val event = SentryEvent()
        event.level = SentryLevel.ERROR
        event.exceptions = listOf(failed)
        Sentry.captureEvent(event)
    }

    private fun place(panic: Cause.Panic): SentryStackFrame? = panic.file?.let { file ->
        val frame = SentryStackFrame()
        frame.filename = file
        frame.lineno = panic.line?.toInt()
        frame.setInApp(true)
        frame
    }
}
