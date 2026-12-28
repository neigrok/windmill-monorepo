package works.windmill.app.syncing

import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest

// Reaches the services on this machine, without TLS, which the app's own network refuses. The service hears each request, and the first answers are lost.
class PlainNetwork(private val origin: String, private var lostAnswers: Int) : Network {
    override suspend fun send(request: ServiceRequest): ServiceAnswer? {
        val answer = withContext(Dispatchers.IO) { answered(request) }
        if (lostAnswers == 0) return answer

        lostAnswers -= 1
        return null
    }

    // Services that have ended answer nothing, as on the phone's own network.
    private fun answered(request: ServiceRequest): ServiceAnswer? = try {
        answer(request)
    } catch (_: IOException) {
        null
    }

    private fun answer(request: ServiceRequest): ServiceAnswer {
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
        return ServiceAnswer(connection.responseCode, body?.readBytes() ?: ByteArray(0))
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
}
