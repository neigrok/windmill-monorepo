package works.windmill.system

import kotlin.time.Duration
import kotlinx.coroutines.channels.ReceiveChannel

// What proves whose request it is. Its text form says nothing, so that no report and no log can hold it.
class Credential(val token: String) {
    override fun toString() = "a credential"
}

enum class Method { GET, POST, PUT, DELETE }

// One request to a service of ours. One with a body is posted where nothing else is said, and one without is got. Without a credential it speaks for nobody, as whoever signs in does.
class ServiceRequest(
    val path: String,
    val headers: Map<String, String>,
    val credential: Credential?,
    val body: String?,
    // An answer that is longer than so many bytes is no answer.
    val longestAnswer: Long,
    val method: Method = if (body == null) Method.GET else Method.POST,
)

class ServiceAnswer(val status: Int, val body: ByteArray)

// A socket that is open, over which a service says what changed as it changes.
interface ServiceSocket {
    // Each text in the order it was said. It ends with the socket, whoever ended that.
    val said: ReceiveChannel<String>

    fun send(text: String)

    fun close()
}

// Carries a request to our services and brings its answer back. It decides nothing: whoever asks ends one that takes too long.
interface Network {
    // None where no answer came whole.
    suspend fun send(request: ServiceRequest): ServiceAnswer?

    // None where it did not open.
    suspend fun open(path: String, credential: Credential): ServiceSocket?
}

// One request whose answer is read as it comes. One with a body puts it, and one without gets.
class StreamedRequest(
    val path: String,
    val headers: Map<String, String>,
    val credential: Credential,
    val body: StreamedBody?,
    // A service that says nothing for so long is not there any more.
    val longestSilence: Duration,
)

class StreamedBody(val contentType: String, val bytes: ByteArray)

// An answer that has begun.
interface ServiceStream {
    val status: Int

    // Empty where the service does not say.
    val contentType: String

    // The next bytes, cut anywhere, and none after the last of them. Whether it ended or broke off only its own content can say.
    suspend fun next(): ByteArray?
}

// Carries a request whose answer comes over minutes.
interface StreamingNetwork {
    // What was made of the answer, or none where none began. The connection is closed as `read` returns, fails or is cancelled.
    suspend fun <Made> stream(request: StreamedRequest, read: suspend (ServiceStream) -> Made): Made?
}
