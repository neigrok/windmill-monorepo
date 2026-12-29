package works.windmill.app.syncing

import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import kotlin.concurrent.thread
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket

// Reaches the services on this machine, without TLS, which the app's own network refuses. The service hears each request, and the first answers are lost.
class PlainNetwork(private val origin: String, private var lostAnswers: Int) : Network {
    override suspend fun send(request: ServiceRequest): ServiceAnswer? {
        val answer = withContext(Dispatchers.IO) { answered(request) }
        if (lostAnswers == 0) return answer

        lostAnswers -= 1
        return null
    }

    override suspend fun open(path: String, credential: Credential): ServiceSocket? = withContext(Dispatchers.IO) {
        val opened = answered(ServiceRequest(path, emptyMap(), credential, body = null, longestAnswer = 0))
        if (opened?.status == 200) AskedSocket(path.substringBefore("?") + "/" + opened.body.decodeToString(), credential) else null
    }

    // The services here speak no WebSocket, so what one has to say is asked for again and again.
    private inner class AskedSocket(private val path: String, private val credential: Credential) : ServiceSocket {
        override val said = Channel<String>(Channel.UNLIMITED)

        init {
            thread(isDaemon = true) {
                while (!said.isClosedForSend) {
                    val answer = asked("says", body = null)
                    answer?.body?.decodeToString()?.lines()?.filter(String::isNotEmpty)?.forEach(said::trySend)
                    if (answer?.status != 200) said.close()
                    Thread.sleep(20)
                }
            }
        }

        override fun send(text: String) {
            asked("hear", text)
        }

        override fun close() {
            said.cancel()
            asked("hang_up", body = null)
        }

        private fun asked(act: String, body: String?) =
            answered(ServiceRequest("$path/$act", emptyMap(), credential, body, longestAnswer = 0))
    }

    // None where the services are not reached, as on the app's own network: a test ends them while its phones still ask.
    private fun answered(request: ServiceRequest): ServiceAnswer? = try {
        val connection = URI(origin + request.path).toURL().openConnection() as HttpURLConnection
        request.headers.forEach(connection::setRequestProperty)
        request.credential?.let { connection.setRequestProperty("Authorization", "Bearer ${it.token}") }
        connection.connectTimeout = 10_000
        connection.readTimeout = 10_000
        request.body?.let {
            connection.doOutput = true
            connection.outputStream.write(it.toByteArray())
        }

        val body = if (connection.responseCode < 400) connection.inputStream else connection.errorStream
        ServiceAnswer(connection.responseCode, body?.readBytes() ?: ByteArray(0))
    } catch (_: IOException) {
        null
    }
}

// Never answers, and tells what it was asked and when somebody stopped waiting.
class SilentNetwork : Network {
    val met = Channel<String>(Channel.UNLIMITED)

    suspend fun next(): String = withTimeout(10_000) { met.receive() }

    override suspend fun send(request: ServiceRequest): ServiceAnswer? {
        met.trySend("${request.path} by ${request.headers}, up to ${request.longestAnswer} bytes")
        try {
            awaitCancellation()
        } finally {
            met.trySend("ended")
        }
    }

    override suspend fun open(path: String, credential: Credential): ServiceSocket? {
        met.trySend("opens $path, ${credential.token}")
        try {
            awaitCancellation()
        } finally {
            met.trySend("closed")
        }
    }
}
