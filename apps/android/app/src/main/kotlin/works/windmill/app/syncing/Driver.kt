package works.windmill.app.syncing

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.app.PhoneDevice
import works.windmill.core.Heard
import works.windmill.core.LaneName
import works.windmill.core.Order
import works.windmill.core.SyncRequest
import works.windmill.core.Turn
import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.ServiceRequest

// The sessions this phone holds, each by the name of its account.
fun interface Sessions {
    suspend fun credential(account: String): Credential?
}

// Carries out what the stores order, each beside the others, and decides nothing. Its scope runs on one thread.
class Driver(
    private val phone: PhoneDevice,
    private val network: Network,
    private val sessions: Sessions,
    private val scope: CoroutineScope,
) {
    // A request that is out, by the number its store gave it.
    private class Sending(val ask: ULong, val job: Job)

    private val sending = mutableMapOf<LaneName, Sending>()
    private val timers = mutableMapOf<LaneName, Job>()

    fun start() {
        scope.launch {
            for (turn in phone.turns) follow(turn)
        }
    }

    // What concerns every store is said to each.
    fun hear(heard: Heard) = LaneName.entries.forEach { lane -> scope.launch { say(lane, heard) } }

    private fun follow(turn: Turn) {
        for (order in turn.orders) {
            when (order) {
                is Order.Send -> sending[order.lane] = Sending(order.request.ask, scope.launch { send(order.lane, order.request) })
                is Order.GiveUp -> sending[order.lane]?.takeIf { it.ask == order.ask }?.job?.cancel()
                is Order.WakeAfter -> timers.put(order.lane, scope.launch { wake(order.lane, order.millis) })?.cancel()
                is Order.Rest -> timers.remove(order.lane)?.cancel()
            }
        }

        // A step waits for the calls that were asked for before it.
        for (lane in turn.more) scope.launch { phone.lane(lane).ask { phone.tell(it.step(lane)) } }
    }

    // Told within the lane, so that no order passes one that was given later.
    private suspend fun say(lane: LaneName, heard: Heard) = phone.lane(lane).ask { phone.tell(it.hear(lane, heard)) }

    private suspend fun send(lane: LaneName, request: SyncRequest) = say(lane, answer(request) ?: Heard.NoAnswer(request.ask))

    private suspend fun answer(request: SyncRequest): Heard.Answered? {
        val credential = sessions.credential(request.account) ?: return null
        val addressed = ServiceRequest(
            request.path,
            headers = mapOf("Sync-Schema" to request.schema.toString()),
            credential,
            request.body,
            request.longestAnswer.toLong(),
        )

        val sentAt = phone.moment()
        val answer = network.send(addressed) ?: return null
        return Heard.Answered(request.ask, answer.status.toUShort(), answer.body, sentAt = sentAt, cameAt = phone.moment())
    }

    // The store compares the clock itself, so a timer that slept with the phone does no harm.
    private suspend fun wake(lane: LaneName, millis: ULong) {
        delay(millis.toLong())
        scope.launch { say(lane, Heard.Woke) }
    }
}
