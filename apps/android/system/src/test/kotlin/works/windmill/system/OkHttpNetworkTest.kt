package works.windmill.system

import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.toList
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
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
    fun `a request without a body is got, and one that says so is put or deletes`() = runBlocking {
        val got = serveOne("HTTP/1.1 204 None\r\n\r\n")
        val credential = Credential("John-Doe")
        send(ServiceRequest("/v1/me/ai-services", emptyMap(), credential, body = null, longestAnswer = 8))
        assertEquals("GET /v1/me/ai-services HTTP/1.1", got.get(10, TimeUnit.SECONDS).lines().first())

        val put = serveOne("HTTP/1.1 204 None\r\n\r\n")
        send(ServiceRequest("/v1/me/ai-services/coach", emptyMap(), credential, body = "{}", longestAnswer = 8, Method.PUT))
        val lines = put.get(10, TimeUnit.SECONDS).lines()
        assertEquals(listOf("PUT /v1/me/ai-services/coach HTTP/1.1", "{}"), listOf(lines.first(), lines.last()))

        val deleted = serveOne("HTTP/1.1 204 None\r\n\r\n")
        send(ServiceRequest("/v1/me/sign-in-methods/google", emptyMap(), credential, body = null, longestAnswer = 8, Method.DELETE))
        assertEquals("DELETE /v1/me/sign-in-methods/google HTTP/1.1", deleted.get(10, TimeUnit.SECONDS).lines().first())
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
    fun `an answer that sets a cookie leaves none for the next request`() = runBlocking {
        serveOne("HTTP/1.1 200 OK\r\nSet-Cookie: wm_session=Jane-Doe; Path=/\r\nContent-Length: 2\r\n\r\n{}")
        assertEquals(200, send(push("{}", longest = 8))?.status)

        val heard = serveOne("HTTP/1.1 204 None\r\n\r\n")
        send(push("{}", longest = 8))
        val cookies = heard.get(10, TimeUnit.SECONDS).lines().filter { it.startsWith("Cookie", ignoreCase = true) }
        assertEquals(emptyList<String>(), cookies)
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
    fun `without TLS nobody but this machine is spoken to`() {
        val others = listOf("http://localhost:8972", "http://127.0.0.1.example.com", "http://127.0.0.1@example.com", "https://windmill.works")
        assertEquals(others, others.filter { runCatching { OkHttpNetwork.withoutTls(it) }.isFailure })

        OkHttpNetwork.withoutTls("http://127.0.0.1:8972")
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

    // More than the connection itself holds, so all of it has left only once the service has read some.
    @Test
    fun `a live call says what is spoken over it, and its sound waits here until the network takes it`() = runBlocking {
        val heard = CompletableFuture<List<String>>()
        val mayRead = CompletableFuture<Unit>()
        thread {
            server.accept().use { phone ->
                heard.complete(upgrade(phone))
                mayRead.get(10, TimeUnit.SECONDS)
                runCatching { phone.getInputStream().readAllBytes() }
            }
        }

        val socket = (withTimeout(10_000) { network.open(live()) } as Opening.Open).socket
        val lines = heard.get(10, TimeUnit.SECONDS)
        val expected = listOf("Authorization: Bearer John-Doe", "Sec-WebSocket-Protocol: big-task.v1")
        assertEquals(expected, lines.filter { it.startsWith("Authorization") || it.startsWith("Sec-WebSocket-Protocol") })

        withTimeout(1_000) { socket.untilTaken() }
        socket.send(ByteArray(15 * 1024 * 1024))
        assertNull(withTimeoutOrNull(1_000) { socket.untilTaken() })
        mayRead.complete(Unit)
        withTimeout(10_000) { socket.untilTaken() }
        socket.close()
    }

    @Test
    fun `a live call that ends says how`() = runBlocking {
        val over = CompletableFuture<Unit>()
        suspend fun end(serve: (Socket) -> Unit): SocketEnd {
            thread {
                server.accept().use { phone ->
                    upgrade(phone)
                    serve(phone)
                }
            }
            val socket = (withTimeout(10_000) { network.open(live(longestSilence = 300.milliseconds)) } as Opening.Open).socket
            return withTimeout(10_000) {
                socket.said.toList()
                socket.end()
            }
        }

        val closed = end { it.getOutputStream().write(byteArrayOf(0x88.toByte(), 0)) }
        val broken = end { }
        val unanswered = end { over.get(10, TimeUnit.SECONDS) }
        over.complete(Unit)

        assertEquals(listOf(SocketEnd.Closed, SocketEnd.Broken, SocketEnd.Unanswered), listOf(closed, broken, unanswered))
    }

    @Test
    fun `a live call that does not open says what it was refused with, where anybody refused it`() = runBlocking {
        thread { server.accept().close() }
        val lost = withTimeout(10_000) { network.open(live()) } as Opening.Refused
        assertEquals(null, lost.status)

        serveOne("HTTP/1.1 402 Payment Required\r\nContent-Length: 0\r\n\r\n")
        val refused = withTimeout(10_000) { network.open(live()) } as Opening.Refused
        assertEquals(402, refused.status)
    }

    @Test
    fun `a stream says whose it is and what it brings, and its answer is read as it comes`() = runBlocking {
        val isRead = CompletableFuture<Unit>()
        val heard = CompletableFuture<String>()
        thread {
            server.accept().use { phone ->
                heard.complete(asked(phone))
                phone.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 18\r\n\r\nBig task".toByteArray())
                isRead.get(10, TimeUnit.SECONDS)
                phone.getOutputStream().write("Small task".toByteArray())
            }
        }

        val made = stream(words("Größer")) { answer ->
            val first = answer.next()?.decodeToString()
            isRead.complete(Unit)
            val rest = generateSequence { runBlocking { answer.next() } }.joinToString("") { it.decodeToString() }
            listOf(answer.status, answer.contentType, first, rest, answer.next())
        }

        assertEquals(listOf(200, "text/event-stream", "Big task", "Small task", null), made)
        val expected = """
            PUT /v1/calls/a-call/text HTTP/1.1
            Authorization: Bearer John-Doe
            Accept-Encoding: identity
            Accept: text/event-stream
            Content-Type: application/json
            Content-Length: 8
            Host: 127.0.0.1:${server.localPort}
            Connection: Keep-Alive
            User-Agent: okhttp/5.5.1

            Größer
        """.trimIndent()
        assertEquals(expected, heard.get(10, TimeUnit.SECONDS))
    }

    @Test
    fun `a stream that breaks off or falls silent ends, and one that never began is none`() = runBlocking {
        serveOne("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nBig")
        assertEquals(listOf("Big", null), stream(words("{}")) { listOf(it.next()?.decodeToString(), it.next()) })

        val over = CompletableFuture<Unit>()
        thread {
            repeat(2) { answered ->
                server.accept().use { phone ->
                    asked(phone)
                    if (answered == 0) phone.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n".toByteArray())
                    phone.getInputStream().read()
                }
            }
            over.complete(Unit)
        }
        assertEquals("ended", stream(words("{}", silence = 200.milliseconds)) { it.next() ?: "ended" })
        assertNull(stream(words("{}", silence = 200.milliseconds)) { "begun" })
        assertEquals(Unit, over.get(10, TimeUnit.SECONDS))
    }

    // The service would answer for as long as it is let, and the phone wait for longer than this test does.
    @Test
    fun `whoever lets a stream go closes its connection, by returning, by failing or by being stopped`() = runBlocking {
        val closed = LinkedBlockingQueue<Int>()
        thread {
            repeat(4) { number ->
                server.accept().use { phone ->
                    asked(phone)
                    if (number < 3) phone.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: 9000\r\n\r\nBig".toByteArray())
                    phone.soTimeout = 10_000
                    runCatching { phone.getInputStream().read() }.onFailure { check(it !is SocketTimeoutException) }
                }
                closed.add(number)
            }
        }

        stream(words("{}")) { it.next() }
        assertEquals(0, closed.poll(5, TimeUnit.SECONDS))

        val failed = runCatching { stream(words("{}")) { error("Not taken") } }
        assertEquals("Not taken", failed.exceptionOrNull()?.message)
        assertEquals(1, closed.poll(5, TimeUnit.SECONDS))

        val isWaiting = CompletableDeferred<Unit>()
        val reading = launch(Dispatchers.Default) {
            network.stream(words("{}")) {
                it.next()
                isWaiting.complete(Unit)
                it.next()
            }
        }
        isWaiting.await()
        delay(200)
        reading.cancel()
        assertEquals(2, closed.poll(5, TimeUnit.SECONDS))

        val asking = launch(Dispatchers.Default) { network.stream(words("{}")) { it.next() } }
        delay(500)
        asking.cancel()
        assertEquals(3, closed.poll(5, TimeUnit.SECONDS))
    }

    // To these OkHttp would send a request once more by itself.
    @Test
    fun `words are sent once, whatever comes back`() = runBlocking {
        serveOne("HTTP/1.1 408 Timeout\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")

        assertEquals(408, stream(words("{}")) { it.status })
        server.soTimeout = 500
        assertNull(runCatching { server.accept() }.getOrNull())
    }

    @Test
    fun `an answer is asked for without a body`() = runBlocking {
        val heard = serveOne("HTTP/1.1 410 Gone\r\nContent-Length: 0\r\n\r\n")
        val request = StreamedRequest("/v1/calls/a-call/result", emptyMap(), Credential("John-Doe"), body = null, 10.seconds)

        assertEquals(listOf(410, "", null), stream(request) { listOf(it.status, it.contentType, it.next()) })
        assertEquals("GET /v1/calls/a-call/result HTTP/1.1", heard.get(10, TimeUnit.SECONDS).lines().first())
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

    private fun live(longestSilence: Duration = 10.seconds) =
        LiveRequest("/v1/calls/a-call/transcription?label=talk", Credential("John-Doe"), "big-task.v1", longestSilence)

    private suspend fun <Made> stream(request: StreamedRequest, read: suspend (ServiceStream) -> Made) =
        withTimeout(20_000) { network.stream(request, read) }

    private fun words(body: String, silence: Duration = 10.seconds) = StreamedRequest(
        "/v1/calls/a-call/text",
        headers = mapOf("Accept" to "text/event-stream"),
        Credential("John-Doe"),
        StreamedBody("application/json", body.toByteArray()),
        silence,
    )

    // What a phone asks, whole.
    private fun asked(phone: Socket): String {
        val input = phone.getInputStream()
        val said = StringBuilder()
        while (!said.endsWith("\r\n\r\n")) said.append(input.read().toChar())
        val length = Regex("Content-Length: (\\d+)").find(said)?.groupValues?.get(1)?.toInt() ?: 0
        said.append(input.readNBytes(length).decodeToString())
        return said.toString().replace("\r\n", "\n")
    }

    // Answers one request, and gives what it said.
    private fun serveOne(answer: String): CompletableFuture<String> {
        val heard = CompletableFuture<String>()
        thread {
            server.accept().use { phone ->
                val asked = asked(phone)
                phone.getOutputStream().write(answer.toByteArray())
                heard.complete(asked)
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
