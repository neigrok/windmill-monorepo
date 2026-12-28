package works.windmill.system

// What proves whose request it is. Its text form says nothing, so that no report and no log can hold it.
class Credential(val token: String) {
    override fun toString() = "a credential"
}

// One request to a service of ours. One with a body is posted, and one without is got. Without a credential it speaks for nobody, as whoever signs in does.
class ServiceRequest(
    val path: String,
    val headers: Map<String, String>,
    val credential: Credential?,
    val body: String?,
    // An answer that is longer than so many bytes is no answer.
    val longestAnswer: Long,
)

class ServiceAnswer(val status: Int, val body: ByteArray)

// Carries a request to our services and brings its answer back. It decides nothing: whoever asks ends one that takes too long.
interface Network {
    // None where no answer came whole.
    suspend fun send(request: ServiceRequest): ServiceAnswer?
}
