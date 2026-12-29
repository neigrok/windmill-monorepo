package works.windmill.app

import android.content.Context
import android.provider.Settings
import java.io.File
import java.time.Instant
import java.util.TimeZone
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.withContext
import works.windmill.core.Device
import works.windmill.core.DeviceStart
import works.windmill.core.LaneName
import works.windmill.core.Library
import works.windmill.core.Moment
import works.windmill.core.Received
import works.windmill.core.Report
import works.windmill.core.Turn

// The library over this phone's stores, made as the first call comes. One that does not open is told by the answer of the
// call that needed it, and the next such call tries again. No call runs on the main thread.
class PhoneDevice(start: () -> DeviceStart, private val tell: (Report) -> Unit) {
    private val device by lazy {
        Library.load()
        Device(start())
    }

    private val stores = LaneName.entries.associateWith { Lane() }
    private val untaken = Channel<Turn>(Channel.UNLIMITED)

    // What is left to do of each call, in the order the calls were told, for the one that carries it out.
    val turns: ReceiveChannel<Turn> = untaken

    // One for each store: its calls run one at a time, in the order they were asked for, and wait for no other store's.
    inner class Lane {
        private val dispatcher = Dispatchers.IO.limitedParallelism(1)

        suspend fun <Answer> ask(call: (Device) -> Answer): Answer = withContext(dispatcher) { call(device) }
    }

    fun lane(name: LaneName): Lane = stores.getValue(name)

    // Both clocks, to say when a request was sent and when its answer came.
    fun moment(): Moment = device.moment()

    // Reads an answer beside the lane it is for, which goes on with its other calls: one to a pull may be megabytes long.
    suspend fun receive(lane: LaneName, ask: ULong, status: UShort, body: ByteArray, sentAt: Moment, cameAt: Moment): Received {
        val read = withContext(Dispatchers.IO) { device.receive(lane, ask, status, body, sentAt, cameAt) }
        tell(read.turn)

        return read.received
    }

    // The time of the library's own clock. It asks no store, so it may be called anywhere.
    fun now(): Instant = Instant.ofEpochMilli(device.nowMs())

    // The day where the phone is, or none where its tables do not say.
    suspend fun today(): String? {
        val today = withContext(Dispatchers.IO) { device.today(TimeZone.getDefault().id) }
        tell(today.turn)

        return today.day
    }

    fun tell(turn: Turn) {
        turn.reports.forEach(tell)

        if (turn.orders.isNotEmpty() || turn.more.isNotEmpty()) untaken.trySend(turn)
    }

    companion object {
        // The part of Android that is updated on its own, and not the copy in the system's folder.
        private const val ZONE_TABLES = "/apex/com.android.tzdata/etc/tz/tzdata"

        fun start(context: Context, backedUp: File, leftOut: File) = DeviceStart(
            backedUp = backedUp.path,
            leftOut = leftOut.path,
            isPresent = true,
            boot = Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, 0).toString(),
            appVersion = context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty(),
            zoneTables = ZONE_TABLES,
        )
    }
}
