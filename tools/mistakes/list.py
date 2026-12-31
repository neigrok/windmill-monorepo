# The mistakes of a report that stays on the phone until an answer came for it.
from mistakes import Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=3.5)
KEPT = "apps/android/app/src/main/kotlin/works/windmill/app/KeptReports.kt"
FAILURES = "apps/android/app/src/main/kotlin/works/windmill/app/FailureReports.kt"

EARLIER = APP.only("KeptReportsTest.a report that an earlier start left stays on the phone until an answer came for it")
SIGNAL = APP.only("KeptReportsTest.a crash of the library stays on the phone too until an answer came for it")
RUNNING = APP.only("KeptReportsTest.a report of the running start stays without an answer too, and leaves at one")
ONCE = APP.only("KeptReportsTest.a report that an earlier start left goes out once in a start, though the net changes")

MISTAKES = [
    Mistake(
        "the library is not told to keep the file",
        ((KEPT, "(waiting as? Retryable)?.isRetry = true", "(waiting as? Retryable)?.isRetry = false"),),
        EARLIER,
        (APP,),
    ),
    Mistake(
        "the library is not told to keep the file, for a crash by a signal",
        ((KEPT, "(waiting as? Retryable)?.isRetry = true", "(waiting as? Retryable)?.isRetry = false"),),
        SIGNAL,
        (APP,),
    ),
    Mistake(
        "an answer does not let the file go",
        ((KEPT, "            earlier.letGo()\n", ""),),
        EARLIER,
        (APP,),
    ),
    Mistake(
        "an answer lets every report go as an earlier one, also one of the running start",
        ((KEPT, "        files.discard(envelope)\n", ""),),
        RUNNING,
        (APP,),
    ),
    Mistake(
        "an answer lets the earlier report go that was asked for last, whichever it is for",
        ((KEPT, "if (earlier?.envelope === envelope) {", "if (earlier != null) {"),),
        EARLIER,
        (APP,),
        harmless="the library sends one report at a time, so they differ only while thirty wait and one more finds no place; "
        "then a file stays and its report goes out once more",
    ),
    Mistake(
        "an earlier report is written down again",
        ((KEPT, "return sending != null || files.storeEnvelope(envelope, hint)", "return files.storeEnvelope(envelope, hint)"),),
        EARLIER,
        (APP,),
    ),
    Mistake(
        "a report of the running start is not written down",
        ((KEPT, "return sending != null || files.storeEnvelope(envelope, hint)", "return true"),),
        RUNNING,
        (APP,),
    ),
    Mistake(
        "the library keeps its own way of sending",
        ((FAILURES, "        options.setTransportFactory(::KeptReports)\n", ""),),
        EARLIER,
        (APP,),
    ),
    Mistake(
        "an earlier report goes on as the library sends it",
        ((KEPT, "if (waiting !is Cached) {", "if (waiting !is Cached || waiting is Enqueable) {"),),
        EARLIER,
        (APP,),
    ),
    Mistake(
        "the library does not hear that a report is on its way",
        ((KEPT, "(waiting as? Enqueable)?.markEnqueued()", "waiting.hashCode()"),),
        ONCE,
        (APP,),
    ),
    Mistake(
        "the library does not hear how a report went",
        ((KEPT, "(waiting as? SubmissionResult)?.setResult(success)", "waiting.hashCode()"),),
        EARLIER,
        (APP,),
    ),
    Mistake(
        "a connection may be silent for as long as a crash waits to be written down",
        ((FAILURES, "private const val LONGEST_SILENCE_MS = 7_000", "private const val LONGEST_SILENCE_MS = 8_000"),),
        APP.only("FailureReportsTest.a net that answers on neither address of Sentry's door has failed while a crash still waits to be written down"),
        (APP,),
    ),
]
