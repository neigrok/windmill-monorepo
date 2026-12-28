package works.windmill.roadmap.graph

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import works.windmill.roadmap.kept.Bounds
import works.windmill.roadmap.kept.Camera
import works.windmill.roadmap.kept.Framing
import works.windmill.roadmap.kept.GraphCanvas

class StageTest {
    private fun stage() = Stage(
        GraphCanvas(width = 400.0, height = 800.0, left = 0.0, top = 100.0, right = 0.0, bottom = 100.0, disc = 32.0),
        Framing(whole = Camera(0.0, 0.0, 1.0), readable = 1.0, floor = 0.5, ceiling = 2.5),
        Bounds(-1_000.0, -1_000.0, 1_000.0, 1_000.0),
    )

    @Test
    fun `a glide grows evenly around one point that stands still`() {
        val from = Camera(100.0, 0.0, 0.5)
        val to = Camera(0.0, 200.0, 2.0)
        val glide = Glide(from, to)

        assertEquals(1.0, glide.at(0.5).zoom, 1e-9)
        assertEquals(listOf(from, to), listOf(glide.at(0.0), glide.at(1.0)))

        // The point of the world that the first and the last camera show at one place.
        val still = (to.across * to.zoom - from.across * from.zoom) / (to.zoom - from.zoom)
        val seen = listOf(0.0, 0.3, 0.8).map { glide.at(it).run { (still - across) * zoom } }
        assertEquals(seen[0], seen[1], 1e-9)
        assertEquals(seen[0], seen[2], 1e-9)
    }

    @Test
    fun `a glide that does not grow goes straight`() {
        val glide = Glide(Camera(0.0, 0.0, 1.0), Camera(100.0, 40.0, 1.0))

        assertEquals(Camera(25.0, 10.0, 1.0), glide.at(0.25))
    }

    @Test
    fun `a longer way takes longer`() {
        val lasts = listOf(200.0, 300.0, 400.0).map { stage().lasts(Camera(0.0, 0.0, 1.0), Camera(it, 0.0, 1.0)) }

        assertEquals(listOf(480, 600, 720), lasts)
    }

    @Test
    fun `what is under the fingers stays there until the map is as near or as far as it goes`() {
        val stage = stage()
        val camera = Camera(50.0, 50.0, 1.0)
        val world = Pair(camera.across + (300 - 200), camera.down + (600 - 400))

        for (by in listOf(1.7, 9.0, 0.1)) {
            val zoomed = stage.zoomed(camera, by, across = 300.0, down = 600.0)
            assertEquals((1.0 * by).coerceIn(0.5, 2.5), zoomed.zoom, 0.0)
            assertEquals(300.0, stage.across(zoomed, world.first), 1e-9)
            assertEquals(600.0, stage.down(zoomed, world.second), 1e-9)
        }
        assertTrue(stage.isFree(200.0, 400.0) && !stage.isFree(200.0, 99.0) && !stage.isFree(200.0, 701.0))
    }
}
