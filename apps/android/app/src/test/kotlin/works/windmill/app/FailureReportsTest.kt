package works.windmill.app

import io.sentry.Attachment
import io.sentry.Breadcrumb
import io.sentry.EventProcessor
import io.sentry.Hint
import io.sentry.Sentry
import io.sentry.SentryEnvelope
import io.sentry.SentryEvent
import io.sentry.SentryOptions
import io.sentry.android.core.SentryAndroidOptions
import io.sentry.protocol.App
import io.sentry.protocol.DebugImage
import io.sentry.protocol.DebugMeta
import io.sentry.protocol.Device
import io.sentry.protocol.Message
import io.sentry.protocol.OperatingSystem
import io.sentry.protocol.Request
import io.sentry.protocol.SentryStackFrame
import io.sentry.protocol.SentryStackTrace
import io.sentry.protocol.SentryThread
import io.sentry.protocol.User
import io.sentry.transport.ITransport
import io.sentry.transport.RateLimiter
import java.io.IOException
import java.io.StringWriter
import java.util.Date
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import works.windmill.core.Cause
import works.windmill.core.InternalException
import works.windmill.core.Report

class FailureReportsTest {
    private val sent = mutableListOf<String>()
    private val failures = FailureReports()

    @After
    fun stop() {
        Sentry.close()
    }

    @Test
    fun `a caught failure leaves with its types and its stack, and with nothing a person wrote`() {
        start(FullPhone())
        val cause = IOException("John Doe's page could not be read")
        cause.stackTrace = arrayOf(StackTraceElement("works.windmill.journal.Page", "read", "Page.kt", 10))
        val failure = IllegalStateException("John Doe's page is not open", cause)
        failure.stackTrace = arrayOf(StackTraceElement("works.windmill.journal.Page", "open", "Page.kt", 20))

        Sentry.captureException(failure)

        val report = """
            {"timestamp":"1970-01-01T00:00:00.000Z",
            "threads":{"values":[
            {"id":1,"name":"main","state":"NATIVE","crashed":false,"current":true,"main":true,
            "stacktrace":{"frames":[
            {"function":"__ioctl","package":"libc.so","native":true,"instruction_addr":"0x2000"}]}}]},
            "exception":{"values":[
            {"type":"IOException","module":"java.io","thread_id":1,
            "stacktrace":{"frames":[
            {"filename":"Page.kt","function":"read","module":"works.windmill.journal.Page",
            "lineno":10,"native":false}]},
            "mechanism":{"type":"chained","exception_id":1,"parent_id":0}},
            {"type":"IllegalStateException","module":"java.lang","thread_id":1,
            "stacktrace":{"frames":[
            {"filename":"Page.kt","function":"open","module":"works.windmill.journal.Page",
            "lineno":20,"native":false}]},
            "mechanism":{"type":"chained","exception_id":0}}]},
            "contexts":{
            "app":{"app_identifier":"works.windmill.app","app_name":"Windmill","app_version":"1.0.0","app_build":"1"},
            "device":{"manufacturer":"Example","model":"Small phone","archs":["arm64-v8a"]},
            "os":{"name":"Android","version":"17","build":"EXAMPLE","kernel_version":"6.0"}},
            "release":"works.windmill.app@1.0.0+1","environment":"production","platform":"java",
            "debug_meta":{"images":[
            {"type":"elf","debug_id":"example","code_id":"example","code_file":"libdevice_android.so",
            "image_addr":"0x1000","image_size":4096,"arch":"arm64"}]}}
        """
        assertEquals(listOf(report.lines().joinToString("") { it.trim() }), sent)
    }

    @Test
    fun `a call that panicked leaves as the call and the place in it`() {
        start()

        failures.send(Report("journal.save_page", Cause.Panic("crates/journal/src/page.rs", 30u)))

        val report = """
            {"timestamp":"1970-01-01T00:00:00.000Z",
            "exception":{"values":[
            {"type":"RustPanic",
            "stacktrace":{"frames":[
            {"function":"journal.save_page","in_app":true},
            {"filename":"crates/journal/src/page.rs","lineno":30,"in_app":true}]},
            "mechanism":{"type":"panic","handled":true}}]},
            "level":"error",
            "contexts":{},
            "release":"works.windmill.app@1.0.0+1","environment":"production","platform":"java"}
        """
        assertEquals(listOf(report.lines().joinToString("") { it.trim() }), sent)
    }

    @Test
    fun `a call that failed leaves as the call and our word for the failure`() {
        start()

        failures.send(Report("journal.open", Cause.Failure("store.damaged", 26)))

        val report = """
            {"timestamp":"1970-01-01T00:00:00.000Z",
            "exception":{"values":[
            {"type":"store.damaged 26",
            "stacktrace":{"frames":[{"function":"journal.open","in_app":true}]},
            "mechanism":{"type":"failure","handled":true}}]},
            "level":"error",
            "contexts":{},
            "release":"works.windmill.app@1.0.0+1","environment":"production","platform":"java"}
        """
        assertEquals(listOf(report.lines().joinToString("") { it.trim() }), sent)
    }

    @Test
    fun `a panic UniFFI caught outside the one entry leaves without its words`() {
        start()
        val panic = InternalException("byte index 5 is not a char boundary; it is inside 'é' of `Café with John Doe`")
        panic.stackTrace = arrayOf(StackTraceElement("works.windmill.core.Device", "<init>", "device_android.kt", 10))

        Sentry.captureException(panic)

        val report = """
            {"timestamp":"1970-01-01T00:00:00.000Z",
            "exception":{"values":[
            {"type":"InternalException","module":"works.windmill.core","thread_id":1,
            "stacktrace":{"frames":[
            {"filename":"device_android.kt","function":"<init>","module":"works.windmill.core.Device",
            "lineno":10,"native":false}]},
            "mechanism":{"type":"chained","exception_id":0}}]},
            "contexts":{},
            "release":"works.windmill.app@1.0.0+1","environment":"production","platform":"java"}
        """
        assertEquals(listOf(report.lines().joinToString("") { it.trim() }), sent)
    }

    @Test
    fun `a net that answers on neither address of Sentry's door has failed while a crash still waits to be written down`() {
        val options = SentryAndroidOptions()
        failures.configure(options, dsn = "https://key@example.com/1")

        assertTrue(2 * options.connectionTimeoutMillis < options.flushTimeoutMillis)
        assertTrue(2 * options.readTimeoutMillis < options.flushTimeoutMillis)
    }

    // As the app starts it, but for what only a phone has, whose place the finders given here take.
    private fun start(vararg finders: EventProcessor) {
        val options = SentryAndroidOptions()
        failures.configure(options, dsn = "https://key@example.com/1")
        options.release = "works.windmill.app@1.0.0+1"
        options.isSendModules = false
        options.integrations.clear()
        finders.forEach(options::addEventProcessor)
        options.setTransportFactory { _, _ -> Kept(options, sent) }
        Sentry.init(options)
    }

    // Fills every field of a report, as the library fills some and a careless hand might fill the others.
    private class FullPhone : EventProcessor {
        override fun process(event: SentryEvent, hint: Hint): SentryEvent {
            hint.addAttachment(Attachment("John Doe's page".toByteArray(), "page.txt"))
            event.message = Message().apply { formatted = "John Doe's page" }
            event.request = Request().apply { url = "https://example.com/john-doe" }
            event.user = User().apply { id = "installation-1" }
            event.addBreadcrumb(Breadcrumb("John Doe opened a page"))
            event.serverName = "John Doe's phone"
            event.transaction = "John Doe's page"
            event.setTag("page", "John Doe's page")
            event.setExtra("page", "John Doe's page")
            event.logger = "John Doe's page"
            event.dist = "installation-1"
            event.fingerprints = listOf("John Doe's page")
            event.setModules(mapOf("page" to "John Doe's page"))
            event.unknown = mapOf("logentry" to "John Doe's page")

            val waiting = SentryStackFrame()
            waiting.function = "__ioctl"
            waiting.`package` = "/data/app/installation-1/libc.so"
            waiting.instructionAddr = "0x2000"
            waiting.setNative(true)
            event.threads = listOf(
                SentryThread().apply {
                    id = 1
                    name = "main"
                    state = "NATIVE"
                    setCrashed(false)
                    setCurrent(true)
                    setMain(true)
                    stacktrace = SentryStackTrace(listOf(waiting))
                    unknown = mapOf("page" to "John Doe's page")
                },
            )
            event.exceptions?.forEach { exception ->
                exception.unknown = mapOf("page" to "John Doe's page")
                exception.mechanism?.description = "John Doe's page"
                exception.mechanism?.helpLink = "https://example.com/john-doe"
                exception.mechanism?.meta = mapOf("page" to "John Doe's page")
                exception.mechanism?.data = mapOf("page" to "John Doe's page")
            }

            val threadStacks = event.threads.orEmpty().mapNotNull { it.stacktrace }
            val exceptionStacks = event.exceptions.orEmpty().mapNotNull { it.stacktrace }
            for (stack in threadStacks + exceptionStacks) {
                stack.registers = mapOf("x0" to "John Doe")
                for (frame in stack.frames.orEmpty()) {
                    frame.absPath = "/data/app/installation-1/Page.kt"
                    frame.contextLine = "John Doe's page"
                    frame.preContext = listOf("John Doe's page")
                    frame.postContext = listOf("John Doe's page")
                    frame.vars = mapOf("page" to "John Doe's page")
                    frame.unknown = mapOf("page" to "John Doe's page")
                }
            }

            event.debugMeta = DebugMeta().apply {
                images = listOf(
                    DebugImage().apply {
                        type = "elf"
                        debugId = "example"
                        debugFile = "/data/app/installation-1/libdevice_android.so.dbg"
                        codeId = "example"
                        codeFile = "/data/app/installation-1/libdevice_android.so"
                        imageAddr = "0x1000"
                        setImageSize(4096L)
                        arch = "arm64"
                    },
                )
            }

            event.contexts.setApp(
                App().apply {
                    appIdentifier = "works.windmill.app"
                    appName = "Windmill"
                    appVersion = "1.0.0"
                    appBuild = "1"
                    appStartTime = Date(0)
                    viewNames = listOf("John Doe's page")
                },
            )
            event.contexts.setDevice(
                Device().apply {
                    name = "John Doe's phone"
                    manufacturer = "Example"
                    model = "Small phone"
                    archs = arrayOf("arm64-v8a")
                    batteryLevel = 50f
                    freeStorage = 1000
                    bootTime = Date(0)
                    id = "installation-1"
                },
            )
            event.contexts.setOperatingSystem(
                OperatingSystem().apply {
                    name = "Android"
                    version = "17"
                    build = "EXAMPLE"
                    kernelVersion = "6.0"
                    rawDescription = "John Doe's Android"
                },
            )
            event.contexts.put("page", mapOf("words" to "John Doe's page"))
            return event
        }
    }

    // Keeps what would go over the network, but for the id, the moment, the thread and the name of the library.
    private class Kept(private val options: SentryOptions, private val sent: MutableList<String>) : ITransport {
        override fun send(envelope: SentryEnvelope, hint: Hint) {
            for (item in envelope.items) {
                val event = item.getEvent(options.serializer)
                if (event == null) {
                    sent += item.header.type.itemType
                    continue
                }

                event.eventId = null
                event.timestamp = Date(0)
                event.sdk = null
                event.exceptions?.forEach { exception -> exception.threadId = exception.threadId?.let { 1 } }

                val text = StringWriter()
                options.serializer.serialize(event, text)
                sent += text.toString()
            }
        }

        override fun flush(timeoutMillis: Long) = Unit

        override fun getRateLimiter(): RateLimiter? = null

        override fun close(isRestarting: Boolean) = Unit

        override fun close() = Unit
    }
}
