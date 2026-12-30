package works.windmill.app.probe

import kotlin.time.Duration
import kotlin.time.Duration.Companion.nanoseconds

// What a call into the library costs: the first, which finds nothing ready, the usual one, and the slowest of twenty.
data class CallCost(val first: Duration, val median: Duration, val oneInTwenty: Duration) {
    companion object {
        fun measure(call: () -> Unit): CallCost {
            val first = timed(call)
            repeat(2_000) { call() }
            val costs = List(1_000) { timed(call) }.sorted()

            return CallCost(first, median = costs[500], oneInTwenty = costs[950])
        }
    }
}

private fun timed(work: () -> Unit): Duration {
    val started = System.nanoTime()
    work()
    return (System.nanoTime() - started).nanoseconds
}
