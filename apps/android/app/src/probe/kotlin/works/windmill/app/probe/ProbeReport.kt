package works.windmill.app.probe

import kotlin.time.DurationUnit
import org.json.JSONArray
import org.json.JSONObject
import works.windmill.app.BridgeFigures
import works.windmill.app.CallCost
import works.windmill.core.FileVerdict
import works.windmill.core.Probe

// What drive/probe.mjs reads off the phone.
object ProbeReport {
    fun measure(probe: Probe, bridge: BridgeFigures): JSONObject {
        val board = probe.list(rows = 5_000u)
        val answer = ByteArray(64 * 1024)
        val calls = JSONObject()
            .put("nothing", json(bridge.emptyCall))
            .put("forty rows of a list", json(CallCost.measure { board.window(first = 2_000u, count = 40u) }))
            .put("64 KB there and back", json(CallCost.measure { probe.echo(answer) }))
            .put("a list made and let go", json(CallCost.measure { probe.list(rows = 40u).close() }))
        board.close()

        return JSONObject()
            .put("libraryBytes", bridge.libraryBytes)
            .put("loadingMs", bridge.loading.toDouble(DurationUnit.MILLISECONDS))
            .put("firstAnswerMs", bridge.firstAnswer.toDouble(DurationUnit.MILLISECONDS))
            .put("callsUs", calls)
            .put("files", JSONArray(probe.answerVectors().map(::json)))
    }

    private fun json(cost: CallCost): JSONObject = JSONObject()
        .put("first", cost.first.toDouble(DurationUnit.MICROSECONDS))
        .put("median", cost.median.toDouble(DurationUnit.MICROSECONDS))
        .put("oneInTwenty", cost.oneInTwenty.toDouble(DurationUnit.MICROSECONDS))

    private fun json(verdict: FileVerdict): JSONObject = JSONObject()
        .put("path", verdict.path)
        .put("claimed", verdict.claimed.toInt())
        .put("failures", JSONArray(verdict.failures))
}
