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
import works.windmill.core.Report

// What failed, told to us: a crash of the app or of its library, and a call that panicked. SentReport says how much.
class FailureReports {
    fun start(context: Context, dsn: String) {
        if (dsn.isEmpty()) return

        SentryAndroid.init(context) { options -> configure(options, dsn) }
    }

    fun configure(options: SentryAndroidOptions, dsn: String) {
        options.dsn = dsn
        options.isMemoryLimiterEnabled = true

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

    // A message does not leave, so a panic is told as an exception whose stack is the call and the place in it.
    fun send(report: Report) {
        val call = SentryStackFrame()
        call.function = report.call
        call.setInApp(true)

        val place = report.file?.let { file ->
            val frame = SentryStackFrame()
            frame.filename = file
            frame.lineno = report.line?.toInt()
            frame.setInApp(true)
            frame
        }

        val caught = Mechanism()
        caught.type = "panic"
        caught.setHandled(true)

        val panic = SentryException()
        panic.type = "RustPanic"
        panic.stacktrace = SentryStackTrace(listOfNotNull(call, place))
        panic.mechanism = caught

        val event = SentryEvent()
        event.level = SentryLevel.ERROR
        event.exceptions = listOf(panic)
        Sentry.captureEvent(event)
    }
}
