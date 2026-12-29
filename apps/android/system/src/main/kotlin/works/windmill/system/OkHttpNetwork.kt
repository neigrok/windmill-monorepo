package works.windmill.system

import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.trySendBlocking
import kotlinx.coroutines.suspendCancellableCoroutine
import okhttp3.Call
import okhttp3.Callback
import okhttp3.ConnectionSpec
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener

// Our services over OkHttp, at one origin. It logs nothing and keeps nothing: no cookie, no cache.
class OkHttpNetwork internal constructor(private val origin: String, connections: List<ConnectionSpec>) : Network {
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

    // Whoever stops waiting for it to open ends it.
    override suspend fun open(path: String, credential: Credential): ServiceSocket? = suspendCancellableCoroutine { waiting ->
        val opening = client.newWebSocket(addressed(path, credential).build(), Listening(waiting))
        waiting.invokeOnCancellation { opening.cancel() }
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

    // The line may still break within an answer.
    private fun whole(response: Response, longest: Long): ServiceAnswer? = try {
        response.use {
            val isLonger = it.body.source().request(longest + 1)
            if (isLonger) null else ServiceAnswer(it.code, it.body.bytes())
        }
    } catch (_: IOException) {
        null
    }

    private class OpenSocket(private val socket: WebSocket, override val said: Channel<String>) : ServiceSocket {
        override fun send(text: String) {
            socket.send(text)
        }

        override fun close() {
            said.cancel()
            socket.cancel()
        }
    }

    // A text waits here until those before it are taken, and so does the service that says it: nobody holds more than a few.
    private class Listening(private val waiting: CancellableContinuation<ServiceSocket?>) : WebSocketListener() {
        private val said = Channel<String>(capacity = 16)

        override fun onOpen(webSocket: WebSocket, response: Response) =
            waiting.resume(OpenSocket(webSocket, said)) { _, socket, _ -> socket?.close() }

        override fun onMessage(webSocket: WebSocket, text: String) {
            said.trySendBlocking(text)
        }

        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
            said.close()
            webSocket.cancel()
        }

        // It did not open, or it broke. What came before is still said.
        override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
            said.close()
            if (waiting.isActive) waiting.resume(null)
        }
    }

    private companion object {
        val JSON = "application/json".toMediaType()
    }
}
