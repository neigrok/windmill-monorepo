package works.windmill.app

import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.SignInKeeper
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.ai.AiPasses
import works.windmill.app.events.EventKeeper
import works.windmill.core.Heard

// The stores of the app, for whoever tells them what goes on around them.
interface Stores {
    fun start()

    fun hear(heard: Heard)

    // Ends the answers of Coach that a phone left running and nobody will finish.
    fun endAbandonedTurns()
}

// What the app does as it starts, comes to the front and leaves it, and as the network comes and goes. The scope runs on
// one thread, so whatever the stores are told waits in its order.
class AppLife(
    private val stores: Stores,
    private val account: AccountKeeper,
    private val signIn: SignInKeeper,
    private val aiAnswers: AiAnswersKeeper,
    private val aiPasses: AiPasses,
    private val echoes: EchoKeeper,
    private val events: EventKeeper,
    private val scope: CoroutineScope,
) {
    private val isKnown = CompletableDeferred<Unit>()

    // An answer grows old by itself, so somebody looks for one again and again while the app is in front.
    private var looking: Job? = null

    // Nothing is asked of a service before the stores know whether an account is leaving. What they hear until then waits.
    fun start() {
        scope.launch {
            account.resume()
            stores.start()
            isKnown.complete(Unit)
            signIn.update.look()
            signIn.apple?.resume()
        }
    }

    // Returns once the stores know whose the phone is.
    suspend fun untilKnown() = isKnown.await()

    fun comeToFront() {
        hear(Heard.InFront)
        signIn.arrivals.hearFront(isInFront = true)
        account.lookAgain()
        account.endSessions()
        events.begin()
        looking = scope.launch {
            isKnown.await()
            while (true) {
                stores.endAbandonedTurns()
                delay(BETWEEN_LOOKS)
            }
        }
    }

    fun goBehind() {
        looking?.cancel()
        events.end()
        hear(Heard.Behind)
        signIn.arrivals.hearFront(isInFront = false)
    }

    fun networkIsBack() {
        hear(Heard.NetworkBack)
        signIn.hearNetwork(isThere = true)
        echoes.hearNetwork(isThere = true)
        account.lookAgain()
        account.endSessions()
        scope.launch {
            isKnown.await()
            aiAnswers.readAgain()
            aiPasses.settle()
        }
    }

    fun networkIsGone() {
        hear(Heard.NetworkGone)
        signIn.hearNetwork(isThere = false)
        echoes.hearNetwork(isThere = false)
    }

    private fun hear(heard: Heard) {
        scope.launch {
            isKnown.await()
            stores.hear(heard)
        }
    }

    private companion object {
        val BETWEEN_LOOKS = 1.minutes
    }
}
