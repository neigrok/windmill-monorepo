package works.windmill.app.talk

import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountDoors
import works.windmill.app.ai.AiPasses
import works.windmill.app.ai.Passed
import works.windmill.core.AccountDoorCall
import works.windmill.core.LineLoss
import works.windmill.core.TalkHeard
import works.windmill.core.TalkRequest
import works.windmill.core.hearSubscription
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.LiveNetwork
import works.windmill.system.LiveRequest
import works.windmill.system.LiveSocket
import works.windmill.system.Network
import works.windmill.system.Opening
import works.windmill.system.ServiceRequest
import works.windmill.system.SessionVault
import works.windmill.system.SocketEnd

// What Talk asks of our services, each request with what it hears of it. Whoever stops waiting lets go of the request.
class TalkLine(
    private val network: Network,
    private val live: LiveNetwork,
    private val passes: AiPasses,
    private val doors: AccountDoors,
    private val vault: SessionVault,
) {
    // An account without a credential hears what its service would answer.
    suspend fun readPlan(number: ULong, account: String): TalkHeard {
        val credential = when (val holding = vault.holding(account)) {
            is Holding.Kept -> holding.credential
            Holding.Nothing -> return TalkHeard.PlanRead(number, UNAUTHENTICATED, ByteArray(0))
            Holding.Unknown -> return TalkHeard.PlanRead(number, status = null, ByteArray(0))
        }

        return AccountDoorCall.readsSubscription().use { call ->
            doors.carry(call, credential) { status, body ->
                val heard = hearSubscription(status, body)
                heard.plan?.close()
                TalkHeard.PlanRead(number, status, body) to heard.failure
            }
        }
    }

    suspend fun read(request: TalkRequest): TalkHeard = underPass(request) { pass, number ->
        val asked = ServiceRequest(request.path, headers = emptyMap(), pass, body = null, LONGEST_ANSWER)
        val answer = network.send(asked)

        TalkHeard.Read(request.number, number, answer?.status?.toUShort(), answer?.body ?: ByteArray(0))
    }

    // Opens the door to live words and holds it until it is gone. Each thing that is said over it waits for the one before to leave the phone.
    suspend fun speak(request: TalkRequest, sayings: ReceiveChannel<(LiveSocket) -> Unit>, hear: (TalkHeard) -> Unit): TalkHeard =
        underPass(request) { pass, number ->
            when (val opening = live.open(LiveRequest(request.path, pass, PROTOCOL, LONGEST_SILENCE))) {
                is Opening.Refused -> TalkHeard.Unopened(request.number, number, opening.status?.toUShort())
                is Opening.Open -> try {
                    TalkHeard.Lost(request.number, converse(request.number, opening.socket, sayings, hear))
                } finally {
                    opening.socket.close()
                }
            }
        }

    private suspend fun converse(
        number: ULong,
        socket: LiveSocket,
        sayings: ReceiveChannel<(LiveSocket) -> Unit>,
        hear: (TalkHeard) -> Unit,
    ): LineLoss = coroutineScope {
        val saying = launch {
            for (say in sayings) {
                say(socket)
                socket.untilTaken()
                hear(TalkHeard.Sent(number))
            }
        }
        for (text in socket.said) hear(TalkHeard.Said(number, text))
        saying.cancel()

        when (socket.end()) {
            SocketEnd.Closed -> LineLoss.CLOSED
            SocketEnd.Unanswered -> LineLoss.UNANSWERED
            SocketEnd.Broken -> LineLoss.BROKEN
        }
    }

    private suspend fun underPass(request: TalkRequest, ask: suspend (Credential, ULong) -> TalkHeard): TalkHeard =
        when (val found = passes.pass(request.usage, request.expired)) {
            is Passed.Ready -> ask(Credential(found.pass.token()), found.pass.number())
            is Passed.Refused -> TalkHeard.NoPass(request.number, found.code)
            Passed.Lost -> TalkHeard.NoPass(request.number, refusal = null)
        }

    private companion object {
        const val PROTOCOL = "wm-live.v1"
        val LONGEST_SILENCE = 2.seconds
        const val LONGEST_ANSWER = 1024L * 1024
        val UNAUTHENTICATED: UShort = 401u
    }
}
