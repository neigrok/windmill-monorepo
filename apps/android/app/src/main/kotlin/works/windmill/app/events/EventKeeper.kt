package works.windmill.app.events

import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.app.PhoneDevice
import works.windmill.core.AppBuild
import works.windmill.core.AppEvent
import works.windmill.core.CoachTurn
import works.windmill.core.WaitingEvents
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.SessionVault

// Hands what happened in the app to the library, which keeps it and says when what goes, and posts that. Nobody waits for any of it.
class EventKeeper(
    private val phone: PhoneDevice,
    private val network: Network,
    private val vault: SessionVault,
    private val build: AppBuild,
    private val scope: CoroutineScope,
) {
    // Of their own, so that no other call to the phone's file waits behind them.
    private val lane = phone.Lane()
    private val posting = Mutex()
    private var inFront: Job? = null

    fun tell(event: AppEvent) {
        scope.launch { phone.tell(lane.ask { it.record(event, build) }) }
    }

    // What a turn of Coach told of itself, once it is over.
    fun tell(turn: CoachTurn) {
        scope.launch { phone.tell(lane.ask { it.recordTurn(turn, build) }) }
    }

    // What Talk told of itself since it was asked last.
    fun tellOfTalk() {
        scope.launch { phone.tell(lane.ask { it.recordTalk(build) }) }
    }

    fun begin() {
        inFront?.cancel()
        inFront = scope.launch {
            while (isActive) {
                post()
                delay(BETWEEN_POSTS)
            }
        }
    }

    // One last time, before the system lets the app sleep.
    fun end() {
        inFront?.cancel()
        scope.launch { post() }
    }

    // Every batch that may go now, one after another, once the round before has ended. Whoever stops waiting for a round does
    // not call it off: a request may have arrived, and what comes of it is heard.
    suspend fun post() {
        val round = scope.launch {
            posting.withLock {
                while (true) {
                    val next = lane.ask { it.nextEvents() }
                    phone.tell(next.turn)
                    val batch = next.batch ?: break

                    batch.use { waiting ->
                        val answer = sent(waiting)
                        phone.tell(lane.ask { it.hearEvents(waiting, answer?.status?.toUShort(), answer?.body ?: ByteArray(0)) })
                    }
                }
            }
        }
        round.join()
    }

    // A person's events go by their own credential, and all others by none.
    private suspend fun sent(waiting: WaitingEvents): ServiceAnswer? {
        val credential: Credential? = waiting.account()?.let { account ->
            when (val holding = vault.holding(account)) {
                is Holding.Kept -> holding.credential
                Holding.Nothing, Holding.Unknown -> return null
            }
        }
        val request = ServiceRequest("/v1/events", headers = emptyMap(), credential, waiting.body(), LONGEST_ANSWER)

        return withTimeoutOrNull(LONGEST_WAIT) { network.send(request) }
    }

    private companion object {
        val BETWEEN_POSTS = 30.seconds
        val LONGEST_WAIT = 30.seconds
        const val LONGEST_ANSWER = 4L * 1024
    }
}
