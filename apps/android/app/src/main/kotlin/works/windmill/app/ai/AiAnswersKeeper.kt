package works.windmill.app.ai

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.app.PhoneDevice
import works.windmill.core.AiAnswers
import works.windmill.core.AiAnswersRequest
import works.windmill.core.AiAsk
import works.windmill.core.AiChangePlace
import works.windmill.core.AiChoice
import works.windmill.core.AiFeature
import works.windmill.core.AiTurn
import works.windmill.core.AiUse
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.system.Holding
import works.windmill.system.Method
import works.windmill.system.Network
import works.windmill.system.ServiceRequest
import works.windmill.system.SessionVault

// Whether Coach, Talk and Echoes may use an AI service, as the library keeps it. It carries the answers between the phone and its account, and decides nothing.
class AiAnswersKeeper(
    private val phone: PhoneDevice,
    private val lane: PhoneDevice.Lane,
    private val network: Network,
    private val vault: SessionVault,
    private val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
) {
    private val exchanging = Mutex()

    // None until they were read, and none where the phone's file does not say. Nothing is on then.
    var answers by mutableStateOf<AiAnswers?>(null)
        private set

    // The features whose answer the account will not take.
    var refused by mutableStateOf(emptyList<AiFeature>())
        private set

    // The account's answers are on their way, and may hold one that this phone does not have yet.
    val isReading get() = readings > 0
    private var readings by mutableIntStateOf(0)

    // The app has started, the account has changed, or the network is back.
    fun readAgain() {
        readings += 1
        scope.launch {
            hear(lane.ask { it.readAiAnswers() })
            exchange()
            readings -= 1
        }
    }

    // The question to ask before a use goes on, or none.
    suspend fun ask(usage: AiUse): AiAsk? {
        val asked = lane.ask { it.aiAsk(usage) }
        phone.tell(asked.turn)

        return asked.ask
    }

    fun shown(ask: AiAsk) = tell(AppEvent.AiConsentShown(ask.feature))

    // Whether the choice stands. One that could not be kept leaves the question open and the feature as it was. Whoever stops waiting changes nothing of that.
    suspend fun choose(usage: AiUse, ask: AiAsk, choice: AiChoice): Boolean = scope.async {
        tell(AppEvent.AiConsentAnswered(ask.feature, choice))
        val said = lane.ask { it.chooseAi(usage, choice) }

        kept(said, ask.feature, choice == AiChoice.TURN_ON, AiChangePlace.ASK)
    }.await()

    // Whether the switch stands where it was put.
    suspend fun turn(feature: AiFeature, isOn: Boolean): Boolean = scope.async {
        kept(lane.ask { it.answerAi(feature, isOn) }, feature, isOn, AiChangePlace.SETTINGS)
    }.await()

    private fun kept(said: AiTurn, feature: AiFeature, isOn: Boolean, place: AiChangePlace): Boolean {
        if (said.isChanged) {
            tell(AppEvent.AiConsentChanged(feature, isOn, place))
            scope.launch { exchange() }
        }
        hear(said)

        return said.answers != null
    }

    // Every request that may go now, one after another.
    private suspend fun exchange() = exchanging.withLock {
        while (true) {
            val next = lane.ask { it.nextAiRequest() }
            phone.tell(next.turn)
            val asked = next.request ?: return@withLock

            if (!asked.use { carry(it) }) return@withLock
        }
    }

    // Whether it went out at all. Without a credential it waits until its person is back.
    private suspend fun carry(asked: AiAnswersRequest): Boolean {
        val credential = when (val holding = vault.holding(asked.account())) {
            is Holding.Kept -> holding.credential
            Holding.Nothing, Holding.Unknown -> return false
        }
        val body = asked.body()
        val method = if (body == null) Method.GET else Method.PUT
        val request = ServiceRequest(asked.path(), headers = emptyMap(), credential, body, LONGEST_ANSWER, method)

        val began = TimeSource.Monotonic.markNow()
        val answer = withTimeoutOrNull(LONGEST_WAIT) { network.send(request) }
        val took = began.elapsedNow().inWholeMilliseconds.toUInt()

        val status = answer?.status?.toUShort()
        val heard = lane.ask { it.hearAiRequest(asked, status, answer?.body ?: ByteArray(0)) }
        heard.failure?.let { failure ->
            val operation = if (body == null) ApiOperation.READ_AI_ANSWERS else ApiOperation.WRITE_AI_ANSWER
            tell(AppEvent.ApiRequestFailed(operation, failure, status, took))
        }
        hear(heard)
        return true
    }

    private fun hear(said: AiTurn) {
        phone.tell(said.turn)
        said.dropped.forEach { tell(AppEvent.AiConsentDropped(it)) }

        answers = said.answers
        refused = said.refused
    }

    private companion object {
        val LONGEST_WAIT = 10.seconds
        const val LONGEST_ANSWER = 64L * 1024
    }
}
