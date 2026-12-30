package works.windmill.app.syncing

import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.app.PhoneDevice
import works.windmill.app.Stores
import works.windmill.core.Device
import works.windmill.core.Heard
import works.windmill.core.LaneName
import works.windmill.core.Order
import works.windmill.core.Speaker
import works.windmill.core.SyncRequest
import works.windmill.core.SyncSocket
import works.windmill.core.Turn
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket

// The sessions this phone holds, each by the name of its account.
fun interface Sessions {
    suspend fun holding(account: String): Holding
}

// What the screens show of each store.
fun interface Shown {
    // The store has changed by itself, and what is shown of it is read again.
    suspend fun readAgain(lane: LaneName)
}

// Carries out what the stores order, each beside the others, and decides nothing. Its scope runs on one thread.
class Driver(
    private val phone: PhoneDevice,
    private val network: Network,
    private val sessions: Sessions,
    private val shown: Shown,
    private val scope: CoroutineScope,
) : Stores {
    // The requests that are out, each by the number its store gave it: a store may have two at once.
    private val sending = LaneName.entries.associateWith { mutableMapOf<ULong, Job>() }

    // The sockets that open or are open, by their numbers, and those that something can be said over.
    private val listening = LaneName.entries.associateWith { mutableMapOf<ULong, Job>() }
    private val sockets = LaneName.entries.associateWith { mutableMapOf<ULong, ServiceSocket>() }
    private val timers = mutableMapOf<LaneName, Job>()

    // Of the changes that come while one is read only the last matters.
    private val changes = LaneName.entries.associateWith { Channel<Unit>(Channel.CONFLATED) }

    override fun start() {
        scope.launch {
            for (turn in phone.turns) follow(turn)
        }
        changes.forEach { (lane, changes) -> scope.launch { readAgain(lane, changes) } }
    }

    // Whoever wrote a store beside this driver, and does not read it again, says so.
    fun showAgain(lane: LaneName) {
        changes.getValue(lane).trySend(Unit)
    }

    // What concerns every store is said to each.
    override fun hear(heard: Heard) = LaneName.entries.forEach { lane -> scope.launch { say(lane, heard) } }

    override fun endAbandonedTurns() = LaneName.entries.forEach { lane -> scope.launch { tell(lane) { it.endAbandonedTurns(lane) } } }

    private fun follow(turn: Turn) {
        for (order in turn.orders) {
            when (order) {
                is Order.Send -> sending.getValue(order.lane)[order.request.ask] = scope.launch { send(order.lane, order.request) }
                is Order.GiveUp -> sending.getValue(order.lane).remove(order.ask)?.cancel()
                is Order.WakeAfter -> timers.put(order.lane, scope.launch { wake(order.lane, order.millis) })?.cancel()
                is Order.Rest -> timers.remove(order.lane)?.cancel()
                is Order.OpenLive -> listening.getValue(order.lane)[order.socket.socket] = scope.launch { listen(order.lane, order.socket) }
                is Order.SendLive -> sockets.getValue(order.lane)[order.socket]?.send(order.text)
                is Order.CloseLive -> listening.getValue(order.lane).remove(order.socket)?.cancel()
            }
        }

        // A step waits for the calls that were asked for before it.
        for (lane in turn.more) scope.launch { tell(lane) { it.step(lane) } }
    }

    // Told within the lane, so that no order passes one that was given later. A store that changed by itself is read again
    // for whoever shows it, as whoever writes does after a write.
    private suspend fun tell(lane: LaneName, call: (Device) -> Turn) {
        val turn = phone.lane(lane).ask { device -> call(device).also(phone::tell) }

        if (lane in turn.changed) showAgain(lane)
    }

    private suspend fun say(lane: LaneName, heard: Heard) = tell(lane) { it.hear(lane, heard) }

    // The first change is shown at once. A long first reading changes the store with every step, and is shown as it grows.
    private suspend fun readAgain(lane: LaneName, changes: ReceiveChannel<Unit>) {
        for (change in changes) {
            shown.readAgain(lane)
            delay(BETWEEN_READINGS)
        }
    }

    private suspend fun send(lane: LaneName, request: SyncRequest) {
        val heard = answer(lane, request) ?: Heard.NoAnswer(request.ask)
        sending.getValue(lane).remove(request.ask)

        try {
            say(lane, heard)
        } finally {
            heard.destroy()
        }
    }

    private suspend fun answer(lane: LaneName, request: SyncRequest): Heard.Received? {
        val credential = when (val speaker = request.speaker) {
            Speaker.Nobody -> null
            is Speaker.Account -> when (val holding = sessions.holding(speaker.id)) {
                is Holding.Kept -> holding.credential
                Holding.Nothing -> return refused(lane, request)
                Holding.Unknown -> return null
            }
        }
        val addressed = ServiceRequest(
            request.path,
            headers = mapOf("Sync-Schema" to request.schema.toString()),
            credential,
            request.body,
            request.longestAnswer.toLong(),
        )

        val sentAt = phone.moment()
        val answer = network.send(addressed) ?: return null
        return Heard.Received(phone.receive(lane, request.ask, answer.status.toUShort(), answer.body, sentAt, phone.moment()))
    }

    // An account without a credential hears what its service would answer, and pauses until it signs in again.
    private suspend fun refused(lane: LaneName, request: SyncRequest): Heard.Received {
        val now = phone.moment()

        return Heard.Received(phone.receive(lane, request.ask, UNAUTHENTICATED, ByteArray(0), now, now))
    }

    // Says all that comes over a socket to its lane, a text at a time, until it ends or is closed.
    private suspend fun listen(lane: LaneName, opening: SyncSocket) {
        val id = opening.socket
        val opened = when (val holding = sessions.holding(opening.account)) {
            is Holding.Kept -> network.open(opening.path, holding.credential)
            // A pull follows, and hears why.
            Holding.Nothing, Holding.Unknown -> null
        }
        opened?.let { socket ->
            try {
                sockets.getValue(lane)[id] = socket
                say(lane, Heard.LiveOpened(id))
                for (text in socket.said) say(lane, Heard.LiveMessage(id, text))
            } finally {
                sockets.getValue(lane).remove(id)
                socket.close()
            }
        }

        listening.getValue(lane).remove(id)
        say(lane, Heard.LiveEnded(id))
    }

    // The store compares the clock itself, so a timer that slept with the phone does no harm.
    private suspend fun wake(lane: LaneName, millis: ULong) {
        delay(millis.toLong())
        scope.launch { say(lane, Heard.Woke) }
    }

    private companion object {
        val BETWEEN_READINGS = 500.milliseconds
        val UNAUTHENTICATED: UShort = 401u
    }
}
