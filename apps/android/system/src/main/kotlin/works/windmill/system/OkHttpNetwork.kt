package works.windmill.system

import java.io.IOException
import java.net.SocketTimeoutException
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.toJavaDuration
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.trySendBlocking
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import okhttp3.Call
import okhttp3.Callback
import okhttp3.ConnectionSpec
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.BufferedSink
import okio.ByteString.Companion.toByteString

// Our services over OkHttp, at one origin. It logs nothing and keeps nothing: no cookie, no cache.
class OkHttpNetwork internal constructor(private val origin: String, connections: List<ConnectionSpec>) :
    Network, StreamingNetwork, LiveNetwork {
    // Speaks TLS alone, whatever the origin says.
    constructor(origin: String) : this(origin, listOf(ConnectionSpec.MODERN_TLS))

    // A redirect would carry a request to where nobody sent it. How long an answer may take is the store's to say.
    private val client = OkHttpClient.Builder()
        .connectionSpecs(connections)
        .followRedirects(false)
        .followSslRedirects(false)
        .readTimeout(0, TimeUnit.MILLISECONDS)
        .writeTimeout(0, TimeUnit.MILLISECONDS)
        .build()

    // Whoever stops waiting for the answer ends the request.
    override suspend fun send(request: ServiceRequest): ServiceAnswer? = suspendCancellableCoroutine { waiting ->
        val call = client.newCall(addressed(request))
        waiting.invokeOnCancellation { call.cancel() }

        call.enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) = waiting.resume(null)

            override fun onResponse(call: Call, response: Response) = waiting.resume(whole(response, request.longestAnswer))
        })
    }

    override suspend fun open(path: String, credential: Credential): ServiceSocket? =
        when (val opening = opened(client, addressed(path, credential).build())) {
            is Opening.Open -> opening.socket
            is Opening.Refused -> null
        }

    override suspend fun open(request: LiveRequest): Opening {
        val pinging = client.newBuilder().pingInterval(request.longestSilence.toJavaDuration()).build()
        val addressed = addressed(request.path, request.credential).header("Sec-WebSocket-Protocol", request.protocol)

        return opened(pinging, addressed.build())
    }

    // Whoever stops waiting for it to open ends it.
    private suspend fun opened(client: OkHttpClient, request: Request): Opening = suspendCancellableCoroutine { waiting ->
        val opening = client.newWebSocket(request, Listening(waiting))
        waiting.invokeOnCancellation { opening.cancel() }
    }

    override suspend fun <Made> stream(request: StreamedRequest, read: suspend (ServiceStream) -> Made): Made? {
        val silence = request.longestSilence.toJavaDuration()
        val patient = client.newBuilder().readTimeout(silence).writeTimeout(silence).build()
        val call = patient.newCall(addressed(request))
        val answer = OpenStream(call, begun(call) ?: return null)

        return try {
            read(answer)
        } finally {
            answer.close()
        }
    }

    // None where no answer began.
    private suspend fun begun(call: Call): Response? = suspendCancellableCoroutine { waiting ->
        waiting.invokeOnCancellation { call.cancel() }

        call.enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) = waiting.resume(null)

            override fun onResponse(call: Call, response: Response) =
                waiting.resume(response) { _, unread, _ -> unread.close() }
        })
    }

    private fun addressed(path: String, credential: Credential?): Request.Builder {
        val addressed = Request.Builder().url(origin + path)

        return if (credential == null) addressed else addressed.header("Authorization", "Bearer ${credential.token}")
    }

    private fun addressed(request: ServiceRequest): Request {
        val addressed = addressed(request.path, request.credential)
        request.headers.forEach { (name, value) -> addressed.header(name, value) }
        addressed.method(request.method.name, request.body?.toByteArray()?.toRequestBody(JSON))

        return addressed.build()
    }

    // Nothing on the way may hold an answer back to make it smaller.
    private fun addressed(request: StreamedRequest): Request {
        val addressed = addressed(request.path, request.credential).header("Accept-Encoding", "identity")
        request.headers.forEach { (name, value) -> addressed.header(name, value) }
        request.body?.let { addressed.put(SentOnce(it)) }

        return addressed.build()
    }

    // The line may still break within an answer.
    private fun whole(response: Response, longest: Long): ServiceAnswer? = try {
        response.use {
            val isLonger = it.body.source().request(longest + 1)
            if (isLonger) null else ServiceAnswer(it.code, it.body.bytes())
        }
    } catch (_: IOException) {
        null
    }

    // Whoever asks says when it is sent again, and the client by itself never does.
    private class SentOnce(private val body: StreamedBody) : RequestBody() {
        override fun contentType() = body.contentType.toMediaType()

        override fun contentLength() = body.bytes.size.toLong()

        override fun writeTo(sink: BufferedSink) {
            sink.write(body.bytes)
        }

        override fun isOneShot() = true
    }

    private class OpenStream(private val call: Call, private val response: Response) : ServiceStream {
        private val source = response.body.source()

        override val status = response.code
        override val contentType = response.header("Content-Type").orEmpty()

        // Whoever stops waiting closes the stream, and that ends the read.
        override suspend fun next(): ByteArray? = suspendCancellableCoroutine { waiting ->
            aside.execute { waiting.resume(piece()) }
        }

        @Synchronized
        private fun piece(): ByteArray? = try {
            if (source.exhausted()) null else source.readByteArray(minOf(source.buffer.size, LONGEST_PIECE))
        } catch (_: IOException) {
            null
        }

        // The end of the call ends a read that still waits, and what is left is let go after it.
        fun close() {
            call.cancel()
            aside.execute(::letGo)
        }

        @Synchronized
        private fun letGo() = response.close()

        private companion object {
            const val LONGEST_PIECE = 64L * 1024
            val aside = Dispatchers.IO.asExecutor()
        }
    }

    private class OpenSocket(
        private val socket: WebSocket,
        override val said: Channel<String>,
        private val end: Deferred<SocketEnd>,
    ) : LiveSocket {
        override fun send(text: String) {
            socket.send(text)
        }

        override fun send(sound: ByteArray) {
            socket.send(sound.toByteString())
        }

        // OkHttp tells nobody when it has written, so it is looked at again and again.
        override suspend fun untilTaken() {
            while (socket.queueSize() > 0) delay(BETWEEN_LOOKS)
        }

        override suspend fun end() = end.await()

        override fun close() {
            said.cancel()
            socket.cancel()
        }

        private companion object {
            val BETWEEN_LOOKS = 10.milliseconds
        }
    }

    // A text waits here until those before it are taken, and so does the service that says it: nobody holds more than a few.
    private class Listening(private val waiting: CancellableContinuation<Opening>) : WebSocketListener() {
        private val said = Channel<String>(capacity = 16)
        private val end = CompletableDeferred<SocketEnd>()

        override fun onOpen(webSocket: WebSocket, response: Response) {
            val socket = OpenSocket(webSocket, said, end)
            waiting.resume(Opening.Open(socket)) { _, _, _ -> socket.close() }
        }

        override fun onMessage(webSocket: WebSocket, text: String) {
            said.trySendBlocking(text)
        }

        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
            endAs(SocketEnd.Closed)
            webSocket.cancel()
        }

        // It did not open, or it broke. What came before is still said.
        override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
            endAs(if (t is SocketTimeoutException) SocketEnd.Unanswered else SocketEnd.Broken)
            if (waiting.isActive) waiting.resume(Opening.Refused(response?.code))
        }

        // Only the first word of it counts: a socket that the service closed is broken off here after that.
        private fun endAs(how: SocketEnd) {
            end.complete(how)
            said.close()
        }
    }

    companion object {
        // For every build but the release: their services are a program at the other end of the cable. Android itself refuses it to an app whose manifest does not allow it.
        fun withoutTls(origin: String): OkHttpNetwork {
            require(origin.toHttpUrl().host == "127.0.0.1") { "only this machine is spoken to without TLS" }

            return OkHttpNetwork(origin, listOf(ConnectionSpec.CLEARTEXT))
        }

        private val JSON = "application/json".toMediaType()
    }
}
