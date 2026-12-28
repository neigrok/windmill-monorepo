package works.windmill.app

import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.CaseStep
import works.windmill.core.Library
import works.windmill.core.Probe

// The shared layouts, as they come through the binding. The crate's own tests hold it to the rest of each file.
@RunWith(RobolectricTestRunner::class)
class GraphLayoutTest {
    private fun JSONArray.objects() = List(length()) { getJSONObject(it) }

    private fun JSONArray.strings() = List(length()) { getString(it) }

    private fun step(json: JSONObject): CaseStep {
        val (ms, counter, actor) = json.getString("born").split(':', limit = 3)

        return CaseStep(
            json.getString("id"),
            json.getString("label"),
            json.getString("ord"),
            ms.toULong(),
            counter.toULong(),
            actor,
            json.getString("color"),
            json.getJSONArray("follows").strings(),
        )
    }

    private fun flat(bytes: ByteArray) = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)

    private fun doubles(bytes: ByteArray) = List(bytes.size / 8) { flat(bytes).getDouble(it * 8) }

    private fun places(bytes: ByteArray) = List(bytes.size / 4) { flat(bytes).getInt(it * 4) }

    // The files write a negative zero as 0.
    private fun bits(number: Double) = (number + 0.0).toRawBits()

    @Test
    fun `every step and every link stands to the last bit where the web has it`() {
        Library.load()
        val files = File("../../../packages/api-contract/roadmap/layout").listFiles { file -> file.extension == "json" }.orEmpty()
        val cases = files.sortedBy { it.name }.associateWith { JSONObject(it.readText()) }

        // The fallback seats its files only where it is asked for by name, which no call does.
        val counts = cases.filterValues { it.optString("engine") == "bubble" }.map { (file, case) ->
            val steps = case.getJSONObject("roadmap").getJSONArray("steps").objects().map(::step)
            val seats = Probe().use { it.seat(steps) }
            assertNotNull(file.name, seats)
            checkNotNull(seats)

            val wanted = case.getJSONArray("seats").run { List(length()) { getJSONArray(it) } }
            assertEquals(file.name, wanted.flatMap { listOf(bits(it.getDouble(0)), bits(it.getDouble(1))) }, doubles(seats.seats).map(::bits))

            val place = steps.withIndex().associate { (at, step) -> step.id to at }
            val links = case.getJSONArray("links").objects()
            assertEquals(file.name, links.flatMap { listOf(place[it.getString("from")], place[it.getString("to")]) }, places(seats.links))
            assertEquals(file.name, links.flatMap { listOf(bits(it.getDouble("cx")), bits(it.getDouble("cy"))) }, doubles(seats.bends).map(::bits))

            assertEquals(file.name, steps.indices.toList(), places(seats.walk).sorted())
            "${file.nameWithoutExtension} ${steps.size}"
        }

        assertEquals(
            listOf(
                "archipelago 480", "braided 48", "ceiling 366", "deep 183", "empty 0", "handbook 5000", "ids 33", "islands 35",
                "learn-to-sail 8", "scripts 21", "wide 99",
            ),
            counts,
        )
    }
}
