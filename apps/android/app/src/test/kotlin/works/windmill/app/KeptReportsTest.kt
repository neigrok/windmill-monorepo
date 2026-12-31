package works.windmill.app

import io.sentry.IConnectionStatusProvider.ConnectionStatus
import io.sentry.IConnectionStatusProvider.IConnectionStatusObserver
import io.sentry.SendCachedEnvelopeFireAndForgetIntegration
import io.sentry.SendFireAndForgetEnvelopeSender
import io.sentry.SendFireAndForgetOutboxSender
import io.sentry.Sentry
import io.sentry.SentryOptions
import io.sentry.android.core.SentryAndroidOptions
import java.io.Closeable
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketException
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.TimeUnit
import java.util.zip.GZIPInputStream
import kotlin.concurrent.thread
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class KeptReportsTest {
    @get:Rule
    val phone = TemporaryFolder()

    @After
    fun stop() {
        Sentry.close()
    }

    @Test
    fun `a report that an earlier start left stays on the phone until an answer came for it`() {
        val ends = Door.entries.map { door ->
            val port = ServerSocket(0).use { it.localPort }
            val reports = phone.newFolder(door.name)

            var report = ""
            startApp(Door.IS_NOT_THERE, port, reports) {
                report = Sentry.captureException(IllegalStateException("John Doe's page")).toString()
            }

            val came = startApp(door, port, reports).distinct().map { if (it == report) "the report" else it }
            val kept = filesIn(reports)

            val cameThen = startApp(Door.ANSWERS_200, port, reports).distinct().map { if (it == report) "the report" else it }
            val keptThen = filesIn(reports)

            "$door: came $came, kept $kept. At the next start: came $cameThen, kept $keptThen"
        }

        val expected = """
            IS_NOT_THERE: came [], kept 1. At the next start: came [the report], kept 0
            CLOSES_UNREAD: came [], kept 1. At the next start: came [the report], kept 0
            READS_AND_CLOSES: came [the report], kept 1. At the next start: came [the report], kept 0
            READS_AND_SAYS_NOTHING: came [the report], kept 1. At the next start: came [the report], kept 0
            ANSWERS_200: came [the report], kept 0. At the next start: came [], kept 0
            ANSWERS_400: came [the report], kept 0. At the next start: came [], kept 0
            ANSWERS_429: came [the report], kept 0. At the next start: came [], kept 0
            ANSWERS_503: came [the report], kept 0. At the next start: came [], kept 0
        """.trimIndent()
        assertEquals(expected, ends.joinToString("\n"))
    }

    // The library's handler for signals writes its reports into a folder of its own, which the next start goes through.
    @Test
    fun `a crash of the library stays on the phone too until an answer came for it`() {
        val port = ServerSocket(0).use { it.localPort }
        val reports = phone.newFolder()

        startApp(Door.IS_NOT_THERE, port, reports) { Sentry.captureException(IllegalStateException("John Doe's page")) }
        val report = reports.walk().single { it.extension == "envelope" }
        report.copyTo(report.resolveSibling("outbox").resolve(report.name))
        report.delete()

        val starts = listOf(Door.READS_AND_CLOSES, Door.READS_AND_SAYS_NOTHING, Door.ANSWERS_200).map { door ->
            "$door: came ${startApp(door, port, reports).distinct().size}, kept ${filesIn(reports)}"
        }

        val expected = listOf(
            "READS_AND_CLOSES: came 1, kept 1",
            "READS_AND_SAYS_NOTHING: came 1, kept 1",
            "ANSWERS_200: came 1, kept 0",
        )
        assertEquals(expected, starts)
    }

    @Test
    fun `a report of the running start stays without an answer too, and leaves at one`() {
        val ends = listOf(Door.READS_AND_CLOSES, Door.ANSWERS_200).map { door ->
            val port = ServerSocket(0).use { it.localPort }
            val reports = phone.newFolder(door.name)

            startApp(door, port, reports) { Sentry.captureException(IllegalStateException("John Doe's page")) }

            "$door: kept ${filesIn(reports)}"
        }

        assertEquals(listOf("READS_AND_CLOSES: kept 1", "ANSWERS_200: kept 0"), ends)
    }

    @Test
    fun `a report that an earlier start left goes out once in a start, though the net changes`() {
        val port = ServerSocket(0).use { it.localPort }
        val reports = phone.newFolder()
        startApp(Door.IS_NOT_THERE, port, reports) { Sentry.captureException(IllegalStateException("John Doe's page")) }

        val came = startApp(Door.READS_AND_SAYS_NOTHING, port, reports) { net ->
            net.onConnectionStatusChanged(ConnectionStatus.CONNECTED)
        }

        assertEquals(1, came.size)
    }

    // One life of the app, as long as its reports need: the ids of those that Sentry's door has read to the end meanwhile.
    private fun startApp(door: Door, port: Int, reports: File, use: (IConnectionStatusObserver) -> Unit = {}): List<String> {
        val app = SentryAndroidOptions()
        FailureReports().configure(app, dsn = "http://key@127.0.0.1:$port/1")

        // The library reads a phone's own clock through the app's options, and there is none here.
        val options = SentryOptions()
        options.dsn = app.dsn
        options.setTransportFactory(app.transportFactory)
        options.cacheDirPath = reports.path
        options.readTimeoutMillis = 200
        options.integrations.clear()
        val left = SendCachedEnvelopeFireAndForgetIntegration(SendFireAndForgetEnvelopeSender { options.cacheDirPath })
        options.addIntegration(left)
        val leftBySignals = SendCachedEnvelopeFireAndForgetIntegration(SendFireAndForgetOutboxSender { options.outboxPath })
        options.addIntegration(leftBySignals)

        return PlayedDoor(door, port).use { played ->
            Sentry.init(options)
            use(left)

            // The library sends what an earlier start left on this one thread, so it is done with that when this comes back.
            options.executorService.submit {}.get(10, TimeUnit.SECONDS)
            Sentry.close()
            played.came
        }
    }

    private fun filesIn(reports: File): Int = reports.walk().count { it.extension == "envelope" }

    private enum class Door(val answer: String? = null) {
        IS_NOT_THERE,
        CLOSES_UNREAD,
        READS_AND_CLOSES,
        READS_AND_SAYS_NOTHING,
        ANSWERS_200("200 OK"),
        ANSWERS_400("400 Bad Request"),
        ANSWERS_429("429 Too Many Requests"),
        ANSWERS_503("503 Service Unavailable"),
    }

    private class PlayedDoor(private val door: Door, port: Int) : Closeable {
        private val server = ServerSocket(port, 10, InetAddress.getLoopbackAddress())
        val came = CopyOnWriteArrayList<String>()

        init {
            if (door == Door.IS_NOT_THERE) server.close()
            thread(isDaemon = true) { meetWhoeverComes() }
        }

        override fun close() = server.close()

        private fun meetWhoeverComes() {
            while (true) {
                val socket = try {
                    server.accept()
                } catch (_: SocketException) {
                    return
                }

                if (door != Door.CLOSES_UNREAD) came += readReport(socket)
                if (door.answer != null) socket.getOutputStream().write("HTTP/1.1 ${door.answer}\r\n\r\n".toByteArray())
                if (door != Door.READS_AND_SAYS_NOTHING) socket.close()
            }
        }

        private fun readReport(socket: Socket): String {
            val request = socket.getInputStream().buffered()
            val head = StringBuilder()
            while (!head.endsWith("\r\n\r\n")) head.append(Char(request.read()))

            val length = "Content-Length: (\\d+)".toRegex().find(head)!!.groupValues[1].toInt()
            val envelope = GZIPInputStream(request.readNBytes(length).inputStream()).reader().readLines()
            return "\"event_id\":\"(\\w+)\"".toRegex().find(envelope.first())!!.groupValues[1]
        }
    }
}
