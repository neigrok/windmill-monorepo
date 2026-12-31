package works.windmill.core

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test

class ProbeTest {
    @Test
    fun `every shared case is answered through the binding as its file expects`() {
        val verdicts = Probe().use(Probe::answerVectors)

        assertEquals(emptyList<String>(), verdicts.flatMap { it.failures })
        assertEquals(
            listOf(
                "gym/domain/training-reads.json" to 59u,
                "gym/domain/units.json" to 24u,
                "gym-note-text.json" to 29u,
                "journal/domain/values.json" to 42u,
                "journal/domain/echo-quotes.json" to 17u,
                "roadmap/domain/account.json" to 13u,
                "roadmap/domain/diagnostics.json" to 7u,
                "roadmap/domain/folders.json" to 27u,
                "roadmap/domain/graph.json" to 13u,
                "roadmap/domain/guides.json" to 3u,
                "roadmap/domain/landing.json" to 6u,
                "roadmap/domain/legend.json" to 6u,
                "roadmap/domain/pointers.json" to 5u,
                "roadmap/domain/progress.json" to 5u,
                "roadmap/domain/search.json" to 5u,
                "sync/corpus/derive/slug.json" to 20u,
                "roadmap-addresses.json" to 24u,
                "roadmap-link-urls.json" to 17u,
            ),
            verdicts.map { it.path to it.claimed },
        )
    }

    @Test
    fun `a call that panics answers its name and the place, and the next call answers as ever`() {
        Probe().use { probe ->
            val report = probe.fail().reports.single()

            assertEquals("probe.fail", report.call)
            assertEquals("crates/android/src/probe.rs", (report.cause as Cause.Panic).file)
            assertArrayEquals(byteArrayOf(1, 2, 3), probe.echo(byteArrayOf(1, 2, 3)))
        }
    }

    @Test
    fun `a list is read in windows, and a window past its end holds what is left`() {
        Probe().use { probe ->
            probe.list(rows = 100u).use { list ->
                assertEquals(100u, list.count())
                assertEquals(
                    listOf("big-task-99", "big-task-100"),
                    list.window(first = 98u, count = 40u).map(ProbeRow::id),
                )
            }
        }
    }
}
