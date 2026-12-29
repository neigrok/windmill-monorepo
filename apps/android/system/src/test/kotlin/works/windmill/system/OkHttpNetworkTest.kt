package works.windmill.system

import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import kotlinx.coroutines.channels.toList
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import okhttp3.ConnectionSpec
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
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
            Authorization: Bearer John-Doe
            Sync-Schema: 17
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
    fun `a request without a body is got, and one with a body is put where it says so`() = runBlocking {
        val got = serveOne("HTTP/1.1 204 None\r\n\r\n")
        val credential = Credential("John-Doe")
        send(ServiceRequest("/v1/me/ai-services", emptyMap(), credential, body = null, longestAnswer = 8))
        assertEquals("GET /v1/me/ai-services HTTP/1.1", got.get(10, TimeUnit.SECONDS).lines().first())

        val put = serveOne("HTTP/1.1 204 None\r\n\r\n")
        send(ServiceRequest("/v1/me/ai-services/coach", emptyMap(), credential, body = "{}", longestAnswer = 8, Method.PUT))
        val lines = put.get(10, TimeUnit.SECONDS).lines()
        assertEquals(listOf("PUT /v1/me/ai-services/coach HTTP/1.1", "{}"), listOf(lines.first(), lines.last()))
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
    fun `a socket says whose it is, and what is said over it comes in its order until it ends`() = runBlocking {
        val heard = CompletableFuture<List<String>>()
        thread {
            server.accept().use { phone ->
                val opening = upgrade(phone)
                phone.getOutputStream().write(text("Big task") + text("Small task"))
                val said = said(phone)
                phone.getOutputStream().write(byteArrayOf(0x88.toByte(), 0))
                heard.complete(opening + said)
            }
        }

        val socket = checkNotNull(withTimeout(10_000) { network.open("/journal/v1/sync/live?schema=17", Credential("John-Doe")) })
        assertEquals("Big task", withTimeout(10_000) { socket.said.receive() })
        socket.send("ping")
        assertEquals(listOf("Small task"), withTimeout(10_000) { socket.said.toList() })

        val expected = listOf(
            "GET /journal/v1/sync/live?schema=17 HTTP/1.1",
            "Authorization: Bearer John-Doe",
            "ping",
        )
        val lines = heard.get(10, TimeUnit.SECONDS)
        assertEquals(expected, lines.filter { it.startsWith("GET") || it.startsWith("Authorization") || it == "ping" })
    }

    @Test
    fun `a socket that is refused is none, and one that breaks off ends`() = runBlocking {
        serveOne("HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
        assertNull(withTimeout(10_000) { network.open("/journal/v1/sync/live?schema=17", Credential("John-Doe")) })

        thread { server.accept().use(::upgrade) }
        val socket = checkNotNull(withTimeout(10_000) { network.open("/journal/v1/sync/live?schema=17", Credential("John-Doe")) })
        assertEquals(emptyList<String>(), withTimeout(10_000) { socket.said.toList() })
    }

    @Test
    fun `whoever closes a socket or stops waiting for it ends its connection`() = runBlocking {
        val ended = CompletableFuture<Unit>()
        thread {
            repeat(2) { opened ->
                server.accept().use { phone ->
                    phone.soTimeout = 10_000
                    if (opened == 0) upgrade(phone)
                    runCatching { phone.getInputStream().readAllBytes() }.onFailure { check(it !is SocketTimeoutException) }
                }
            }
            ended.complete(Unit)
        }

        val socket = checkNotNull(withTimeout(10_000) { network.open("/journal/v1/sync/live?schema=17", Credential("John-Doe")) })
        socket.close()
        val waiting = launch { network.open("/journal/v1/sync/live?schema=17", Credential("John-Doe")) }
        delay(500)
        waiting.cancel()

        assertEquals(Unit, ended.get(10, TimeUnit.SECONDS))
    }

    // A phone that says more than is taken is not read further, and its connection holds the rest.
    @Test
    fun `texts that nobody takes stay with whoever says them`() = runBlocking {
        val written = AtomicInteger()
        thread {
            server.accept().use { phone ->
                upgrade(phone)
                val long = text("a".repeat(100_000))
                runCatching {
                    repeat(1_000) {
                        phone.getOutputStream().write(long)
                        written.incrementAndGet()
                    }
                }
            }
        }

        val socket = checkNotNull(withTimeout(10_000) { network.open("/journal/v1/sync/live?schema=17", Credential("John-Doe")) })
        delay(2_000)
        assertTrue("${written.get()} were taken in", written.get() in 16..200)
        socket.close()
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

    // Opens a WebSocket as a service does, and gives the lines that asked for it.
    private fun upgrade(phone: Socket): List<String> {
        val input = phone.getInputStream()
        val asked = StringBuilder()
        while (!asked.endsWith("\r\n\r\n")) asked.append(input.read().toChar())
        val lines = asked.lines()

        val key = lines.first { it.startsWith("Sec-WebSocket-Key: ") }.substringAfter(": ")
        val digest = MessageDigest.getInstance("SHA-1").digest((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").toByteArray())
        val accepted = Base64.getEncoder().encodeToString(digest)
        phone.getOutputStream().write(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: $accepted\r\n\r\n"
                .toByteArray(),
        )
        return lines
    }

    // One text as a service frames it.
    private fun text(words: String): ByteArray {
        val length = words.length
        val head = if (length < 126) {
            byteArrayOf(0x81.toByte(), length.toByte())
        } else {
            byteArrayOf(0x81.toByte(), 127) + ByteBuffer.allocate(Long.SIZE_BYTES).putLong(length.toLong()).array()
        }
        return head + words.toByteArray()
    }

    // One short text as a phone frames it, masked.
    private fun said(phone: Socket): String {
        val input = phone.getInputStream()
        val length = input.readNBytes(2)[1].toInt() and 0x7f
        val mask = input.readNBytes(4)
        val masked = input.readNBytes(length)
        return masked.indices.map { (masked[it].toInt() xor mask[it % 4].toInt()).toChar() }.joinToString("")
    }
}
