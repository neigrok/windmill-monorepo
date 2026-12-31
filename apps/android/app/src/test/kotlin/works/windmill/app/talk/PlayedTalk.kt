package works.windmill.app.talk

import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import works.windmill.app.ai.PlayedAiService
import works.windmill.system.LiveNetwork
import works.windmill.system.LiveRequest
import works.windmill.system.LiveSocket
import works.windmill.system.Microphone
import works.windmill.system.MicrophoneEnd
import works.windmill.system.Network
import works.windmill.system.Opening
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.SocketEnd

// For whoever has no Talk.
object NobodyListens : LiveNetwork {
    override suspend fun open(request: LiveRequest) = Opening.Refused(status = null)
}

// Everything of ours that Talk asks, for somebody who has Windmill One and has turned Talk on. Whatever syncs goes to services that do.
class PlayedTalk(private val synced: Network) : Network by synced, LiveNetwork {
    private val ai = PlayedAiService()
    private val isSlow = MutableStateFlow(false)
    val doors = CopyOnWriteArrayList<PlayedDoor>()

    override suspend fun send(request: ServiceRequest): ServiceAnswer? {
        if (request.path == "/v1/me/ai-services") isSlow.first { !it }

        return answered(request)
    }

    // What the account says about AI takes long to come.
    fun slows(isSlowNow: Boolean) {
        isSlow.value = isSlowNow
    }

    private suspend fun answered(request: ServiceRequest): ServiceAnswer? = when {
        "/v1/sync/" in request.path -> synced.send(request)
        request.path == "/v1/subscription" -> ServiceAnswer(200, PLAN.toByteArray())
        request.path == "/v1/allowance" -> ServiceAnswer(200, ALLOWANCE.toByteArray())
        request.path == "/v1/me/ai-services" -> ServiceAnswer(200, AI_ANSWERS.toByteArray())
        request.path == "/v1/auth/verify-code" -> ServiceAnswer(200, SESSION.toByteArray())
        request.path == "/v1/auth/logout" -> ServiceAnswer(204, ByteArray(0))
        else -> ai.send(request)
    }

    override suspend fun open(request: LiveRequest): Opening {
        val door = PlayedDoor(request.path.split("/")[3], "${request.protocol} under ${request.credential.token}")
        doors += door
        return Opening.Open(door)
    }

    private companion object {
        const val UNASKED = """{"answer":"unasked","answeredAt":null}"""
        const val AI_ANSWERS = """{"coach":$UNASKED,"talk":{"answer":"on","answeredAt":1},"echoes":$UNASKED}"""
        const val SESSION = """{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"session of John Doe"}"""
        const val PLAN = """{"windmillOne":true,"environment":"production","governing":null,"others":[]}"""
        const val SERVED = """{"large":"large","medium":"medium","small":"small"}"""
        const val ALLOWANCE = """{"tier":"one","period":"calendar_month_utc","limit":"7","used":"0","reserved":"0","remaining":"7",""" +
            """"resetsAt":1801440000000,"budgetResetsAt":null,"code":"ok","capabilities":{"text":$SERVED,"transcription":true}}"""
    }
}

// A door to live words whose service says what a test has it say, over a network that takes nothing while it is slow.
class PlayedDoor(private val call: String, val asked: String) : LiveSocket {
    override val said = Channel<String>(Channel.UNLIMITED)
    private val isSlow = MutableStateFlow(false)
    val isClosed = MutableStateFlow(false)

    // What was given to it, each sound by its first byte.
    val given = CopyOnWriteArrayList<String>()

    override fun send(text: String) {
        given += text.substringAfter(":\"").substringBefore("\"")
    }

    override fun send(sound: ByteArray) {
        given += "sound ${sound.first()}"
    }

    override suspend fun untilTaken() {
        isSlow.first { !it }
    }

    override suspend fun end() = SocketEnd.Broken

    override fun close() {
        isClosed.value = true
        said.close()
    }

    fun slows(isSlowNow: Boolean) {
        isSlow.value = isSlowNow
    }

    fun starts() = says(""""type":"started","callId":"$call","remainingSeconds":600""")

    fun writes(turn: Int, words: String) = says(""""type":"turn","turn":$turn,"text":"$words"""")

    fun completes(words: String) =
        says(""""type":"ended","stop":"completed","code":null,"text":"$words","seconds":1,"charged":"0","allowance":null""")

    private fun says(members: String) {
        said.trySend("{$members}")
    }
}

// A microphone that hears what a test has it hear, and does not close while it is slow.
class PlayedMicrophone : Microphone {
    override var isAllowed = true
    private val sounds = Channel<ByteArray>()
    private val isSlow = MutableStateFlow(false)
    val isOpen = MutableStateFlow(false)

    // How it was opened and closed, in that order.
    val turns = CopyOnWriteArrayList<String>()

    override suspend fun listen(onSound: suspend (ByteArray) -> Unit): MicrophoneEnd {
        turns += "opens"
        isOpen.value = true
        try {
            for (sound in sounds) onSound(sound)
        } finally {
            withContext(NonCancellable) { isSlow.first { !it } }
            turns += "closes"
            isOpen.value = false
        }
        return MicrophoneEnd.Failed
    }

    fun slows(isSlowNow: Boolean) {
        isSlow.value = isSlowNow
    }

    // A tenth of a second in which somebody speaks, told from the others by its first byte.
    suspend fun hears(mark: Byte) {
        val sound = ByteArray(4_800) { at -> if (at % 2 == 1) 4 else 0 }
        sound[0] = mark
        sounds.send(sound)
    }
}
