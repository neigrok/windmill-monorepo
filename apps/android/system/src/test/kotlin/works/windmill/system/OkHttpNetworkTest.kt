package works.windmill.system

import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import okhttp3.ConnectionSpec
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class OkHttpNetworkTest {
    private val server = ServerSocket(0, 1, InetAddress.getLoopbackAddress())
    private val origin = "http://127.0.0.1:${server.localPort}"
    private val network = OkHttpNetwork(origin, listOf(ConnectionSpec.CLEARTEXT))

    @After
    fun stop() = server.close()

    @Test
    fun `a request says whose it is and nothing beyond what is asked, and its answer comes whole`() = runBlocking {
        val heard = serveOne("HTTP/1.1 409 Conflict\r\nContent-Length: 8\r\n\r\nBig task")

        val answer = send(push("""{"first":1}""", longest = 8))

        assertEquals(409, answer?.status)
        assertEquals("Big task", answer?.body?.decodeToString())
        val expected = """
            POST /journal/v1/sync/push HTTP/1.1
            Sync-Schema: 17
            Authorization: Bearer John-Doe
            Content-Type: application/json
            Content-Length: 11
            Host: 127.0.0.1:${server.localPort}
            Connection: Keep-Alive
            Accept-Encoding: gzip
            User-Agent: okhttp/5.5.1

            {"first":1}
        """.trimIndent()
        assertEquals(expected, heard.get(10, TimeUnit.SECONDS))
    }

    @Test
    fun `an answer that is too long or breaks off is none`() = runBlocking {
        serveOne("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nBig tasks")
        assertNull(send(push("{}", longest = 8)))

        serveOne("HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nBig")
        assertNull(send(push("{}", longest = 8)))
    }

    @Test
    fun `a redirect is an answer like another and is not followed`() = runBlocking {
        serveOne("HTTP/1.1 307 Elsewhere\r\nLocation: $origin/elsewhere\r\nContent-Length: 0\r\n\r\n")

        assertEquals(307, send(push("{}", longest = 8))?.status)
    }

    @Test
    fun `whoever stops waiting ends the request`() = runBlocking {
        val accepted = CompletableFuture<Socket>()
        thread { accepted.complete(server.accept()) }

        val waiting = launch { network.send(push("{}", longest = 8)) }
        yield()
        val phone = accepted.get(10, TimeUnit.SECONDS)
        waiting.cancel()

        phone.soTimeout = 10_000
        phone.getInputStream().readAllBytes()
        phone.close()
    }

    @Test
    fun `the app's own network sends nothing without TLS`() = runBlocking {
        val request = push("{}", longest = 8)

        assertNull(withTimeout(10_000) { OkHttpNetwork(origin).send(request) })
        server.soTimeout = 100
        assertEquals(null, runCatching { server.accept() }.getOrNull())
    }

    @Test
    fun `a credential has no text of its own`() = assertEquals("a credential", Credential("John-Doe").toString())

    private suspend fun send(request: ServiceRequest) = withTimeout(10_000) { network.send(request) }

    private fun push(body: String, longest: Long) = ServiceRequest(
        "/journal/v1/sync/push",
        headers = mapOf("Sync-Schema" to "17"),
        Credential("John-Doe"),
        body,
        longest,
    )

    // Answers one request, and gives what it said.
    private fun serveOne(answer: String): CompletableFuture<String> {
        val heard = CompletableFuture<String>()
        thread {
            server.accept().use { phone ->
                val input = phone.getInputStream()
                val said = StringBuilder()
                while (!said.endsWith("\r\n\r\n")) said.append(input.read().toChar())
                val length = Regex("Content-Length: (\\d+)").find(said)?.groupValues?.get(1)?.toInt() ?: 0
                said.append(input.readNBytes(length).decodeToString())

                phone.getOutputStream().write(answer.toByteArray())
                heard.complete(said.toString().replace("\r\n", "\n"))
            }
        }
        return heard
    }
}
