package works.windmill.system

import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine
import okhttp3.Call
import okhttp3.Callback
import okhttp3.ConnectionSpec
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response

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

    private fun addressed(request: ServiceRequest): Request {
        val addressed = Request.Builder().url(origin + request.path)
        request.headers.forEach { (name, value) -> addressed.header(name, value) }
        request.credential?.let { addressed.header("Authorization", "Bearer ${it.token}") }
        request.body?.let { addressed.post(it.toByteArray().toRequestBody(JSON)) }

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

    private companion object {
        val JSON = "application/json".toMediaType()
    }
}
