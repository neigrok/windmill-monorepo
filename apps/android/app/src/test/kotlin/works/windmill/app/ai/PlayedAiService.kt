package works.windmill.app.ai

import kotlinx.coroutines.Deferred
import kotlinx.coroutines.awaitCancellation
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.ServiceStream
import works.windmill.system.StreamedRequest
import works.windmill.system.StreamingNetwork

// What the service says to one request. One that stays open says nothing more and does not end, and what comes later is said piece by piece, as a test says it.
class Said(
    val status: Int,
    val contentType: String,
    val isLeftOpen: Boolean = false,
    val later: List<Deferred<String>> = emptyList(),
    val body: (callId: String) -> String,
)

class PassRefused(val status: Int, val code: String)

// Every door of ours that a question goes through, each request counted by what it asks for and who asks.
class PlayedAiService : Network, StreamingNetwork {
    val asked = mutableListOf<String>()
    val bodies = mutableListOf<String>()
    val says = ArrayDeque<Said>()
    var openStreams = 0
    var isReached = true
    var passRefused: PassRefused? = null
    var beforePass: suspend () -> Unit = { }

    // What is left, or nothing where the service does not say.
    var allowance: ServiceAnswer? = null

    // What the gym's service says of the link to a workout, and how it was asked.
    var link: ServiceAnswer? = null
    var beforeLink: suspend () -> Unit = { }
    val linksAsked = mutableListOf<String>()
    private var passes = 0

    override suspend fun send(request: ServiceRequest): ServiceAnswer? = if (isReached) answered(request) else null

    private suspend fun answered(request: ServiceRequest): ServiceAnswer? = when (request.path) {
        "/v1/ai/installations" -> {
            asked += "installation"
            answer(201, """{"allowance":null,"bound":false,"credential":"${"i".repeat(43)}"}""")
        }
        "/v1/ai/passes" -> {
            asked += "pass for ${request.credential?.token ?: "the phone"}"
            passes += 1
            val pass = "pass-$passes"
            beforePass()
            when (val refused = passRefused) {
                null -> answer(200, """{"expiresIn":600000,"pass":"$pass"}""")
                else -> answer(refused.status, """{"error":"No.","code":"${refused.code}"}""")
            }
        }
        "/v1/allowance" -> allowance
        "/v1/me/ai-services" -> answer(200, """{"coach":$UNASKED,"talk":$UNASKED,"echoes":$UNASKED}""")
        else -> link.takeIf { request.path.endsWith("/share") }?.also {
            linksAsked += "${request.method} ${request.path} for ${request.credential?.token}"
            beforeLink()
        }
    }

    override suspend fun <Made> stream(request: StreamedRequest, read: suspend (ServiceStream) -> Made): Made {
        val (call, rest) = checkNotNull(Regex("/v1/calls/([^/]+)/(.*)").matchEntire(request.path)).destructured
        asked += "$rest under ${request.credential.token}"
        request.body?.let { bodies += it.bytes.decodeToString() }

        val said = says.removeFirst()
        val left = ArrayDeque<suspend () -> String>()
        left += { said.body(call) }
        for (piece in said.later) left += piece::await
        openStreams += 1
        try {
            return read(
                object : ServiceStream {
                    override val status = said.status
                    override val contentType = said.contentType

                    override suspend fun next(): ByteArray? =
                        left.removeFirstOrNull()?.invoke()?.toByteArray() ?: if (said.isLeftOpen) awaitCancellation() else null
                },
            )
        } finally {
            openStreams -= 1
        }
    }

    private fun answer(status: Int, body: String) = ServiceAnswer(status, body.toByteArray())

    override suspend fun open(path: String, credential: Credential): ServiceSocket? = null

    private companion object {
        const val UNASKED = """{"answer":"unasked","answeredAt":null}"""
    }
}

private fun event(id: Int, name: String, data: String) = "id: $id\nevent: $name\ndata: $data\n\n"

fun started(call: String) = event(1, "started", """{"callId":"$call","served":"small","maxTokens":100}""")

fun text(id: Int, words: String) = event(id, "text", """{"delta":"$words"}""")

fun failed(id: Int) = event(id, "failed", """{"code":"provider_unavailable","charged":"0","allowance":null}""")

fun ended(id: Int, stop: String = "completed", parts: String = """{"text":"Done"}"""): String {
    val message = """{"role":"assistant","parts":[$parts],"carry":"wm-carry.v1.one"}"""
    return event(id, "ended", """{"stop":"$stop","message":$message,"charged":"0.01","allowance":null}""")
}

fun events(isLeftOpen: Boolean = false, later: List<Deferred<String>> = emptyList(), body: (String) -> String) =
    Said(200, "text/event-stream", isLeftOpen, later, body)

fun refusal(status: Int, code: String) = Said(status, "application/json") { """{"code":"$code","allowance":null}""" }

// Of a phone that nobody has signed in on, in dollars: this much is used, and this much held by what is under way.
fun allowance(used: String, held: String = "0", remaining: String = "0"): ServiceAnswer {
    val counted = """"tier":"anonymous","period":"lifetime","limit":"0.25","used":"$used","reserved":"$held","remaining":"$remaining""""
    val capabilities = """{"text":{"large":"medium","medium":"medium","small":"small"},"transcription":false}"""
    val code = if (remaining == "0") "subject_exhausted" else "ok"

    return ServiceAnswer(200, """{$counted,"resetsAt":null,"budgetResetsAt":null,"code":"$code","capabilities":$capabilities}""".toByteArray())
}

fun whole(isLeftOpen: Boolean = false) = events(isLeftOpen) { started(it) + text(2, "Done") + ended(3) }
