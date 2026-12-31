package works.windmill.app

import io.sentry.Hint
import io.sentry.RequestDetails
import io.sentry.SentryEnvelope
import io.sentry.SentryOptions
import io.sentry.cache.IEnvelopeCache
import io.sentry.hints.Cached
import io.sentry.hints.Enqueable
import io.sentry.hints.Retryable
import io.sentry.hints.SubmissionResult
import io.sentry.transport.AsyncHttpTransport
import io.sentry.transport.ITransport
import io.sentry.transport.RateLimiter
import io.sentry.util.HintUtils

// The way of a report to Sentry. Its file on the phone goes when an answer came for it, whether it was taken or refused.
// Sentry's own library holds to that for a report of this start alone. One that an earlier start left it deletes once it was
// sent, though the connection broke off or stayed silent. So here an earlier report travels as one of this start does.
class KeptReports private constructor(private val door: ITransport) : ITransport by door {
    constructor(options: SentryOptions, request: RequestDetails) : this(
        AsyncHttpTransport(
            options,
            ReportFiles(options.envelopeDiskCache),
            RateLimiter(options),
            options.transportGate,
            request,
        ),
    )

    override fun send(envelope: SentryEnvelope, hint: Hint) {
        val waiting = HintUtils.getSentrySdkHint(hint)
        if (waiting !is Cached) {
            door.send(envelope, hint)
            return
        }

        door.send(envelope, HintUtils.createWithTypeCheckHint(EarlierReport(envelope, waiting)))
    }

    override fun isHealthy(): Boolean = door.isHealthy
}

// A report that an earlier start left, and what waits in the library to hear how it went. That one deletes the file as soon as
// it hears anything, unless it is told to keep it.
private class EarlierReport(val envelope: SentryEnvelope, private val waiting: Any) : SubmissionResult, Enqueable {
    init {
        (waiting as? Retryable)?.isRetry = true
    }

    fun letGo() {
        (waiting as? Retryable)?.isRetry = false
    }

    override fun markEnqueued() {
        (waiting as? Enqueable)?.markEnqueued()
    }

    override fun setResult(success: Boolean) {
        (waiting as? SubmissionResult)?.setResult(success)
    }

    override fun isSuccess(): Boolean = (waiting as? SubmissionResult)?.isSuccess == true
}

// The library asks for a file before it sends a report, and lets go of it at an answer. An earlier report has its file already.
private class ReportFiles(private val files: IEnvelopeCache) : IEnvelopeCache by files {
    @Volatile
    private var sending: EarlierReport? = null

    override fun storeEnvelope(envelope: SentryEnvelope, hint: Hint): Boolean {
        sending = HintUtils.getSentrySdkHint(hint) as? EarlierReport

        return sending != null || files.storeEnvelope(envelope, hint)
    }

    override fun discard(envelope: SentryEnvelope) {
        val earlier = sending
        if (earlier?.envelope === envelope) {
            earlier.letGo()
            return
        }

        files.discard(envelope)
    }
}
