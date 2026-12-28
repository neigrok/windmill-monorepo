package works.windmill.app

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.Ended
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.KindKey
import works.windmill.roadmap.kept.LegendKind
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapFile
import works.windmill.roadmap.kept.Typed

// What a roadmap says of itself, in the phone's store.
class AboutKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

    private suspend fun RoadmapKeeper.about(roadmap: String): RoadmapAbout = checkNotNull(open(roadmap).about())

    // A hue that no kind of a new roadmap has claimed.
    private suspend fun RoadmapKeeper.wearSky(roadmap: String): KindKey {
        assertEquals(done, recolour(roadmap, board(roadmap).chosen(Choice(isAllBut = true)), Hue.Sky))
        return KindKey(id = null, Hue.Sky)
    }

    @Test
    fun `a kind is made, named, recoloured with its steps and deleted once none wears it`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val id = keeper.plant("Original roadmap", "")
        val before = keeper.about(id).kinds
        val sky = keeper.wearSky(id)
        assertEquals(LegendKind(null, Kind(Hue.Sky, null), "", steps = 1), keeper.about(id).kind(sky))
        val missing = RoadmapChange.NameKind(KindKey("missing", Hue.Sky), "Build")
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.change(id, missing))

        // Two fields that are left one after the other, before the page has seen the kind that the first has made.
        assertEquals(done, keeper.change(id, RoadmapChange.NameKind(sky, " Build ")))
        assertEquals(done, keeper.change(id, RoadmapChange.DescribeKind(sky, "Things you make")))
        val build = checkNotNull(keeper.about(id).wearer(Hue.Sky))
        assertEquals(LegendKind(build.id, Kind(Hue.Sky, "Build"), "Things you make", steps = 1), build)

        assertEquals(done, keeper.change(id, RoadmapChange.RecolourKind(build.key, Hue.Plum)))
        assertEquals(Hue.Plum, keeper.board(id).upNext.window(0, 1).single().kind.hue)
        val plum = checkNotNull(keeper.about(id).wearer(Hue.Plum))
        assertEquals(build.copy(kind = Kind(Hue.Plum, "Build")), plum)
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.change(id, RoadmapChange.DeleteKind(checkNotNull(plum.id))))

        val next = checkNotNull(keeper.about(id).nextHue)
        assertEquals(done, keeper.change(id, RoadmapChange.MakeKind(next)))
        val made = checkNotNull(keeper.about(id).wearer(next))
        assertEquals(true, made.isRemovable)
        assertEquals(refused(Refusal.ChangedElsewhere), keeper.change(id, RoadmapChange.RecolourKind(made.key, Hue.Plum)))
        assertEquals(done, keeper.change(id, RoadmapChange.DeleteKind(checkNotNull(made.id))))
        assertEquals((before.map { it.id } + plum.id).toSet(), keeper.about(id).kinds.map { it.id }.toSet())
    }

    @Test
    fun `a guide is joined with what was written meanwhile, and one that is too long is refused`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val id = keeper.plant("Original roadmap", "")
        val opened = "Big task\n\nSmall task"
        assertEquals(done, keeper.change(id, RoadmapChange.WriteGuide(Typed(opened, ""))))

        keeper.change(id, RoadmapChange.WriteGuide(Typed("Big task, done elsewhere\n\nSmall task", opened)))
        keeper.change(id, RoadmapChange.WriteGuide(Typed("Big task\n\nSmall task, mine \uD83D", opened)))
        val joined = "Big task, done elsewhere\n\nSmall task, mine \uFFFD"
        assertEquals(joined, keeper.about(id).guide)

        assertEquals(refused(Refusal.Unfit), keeper.change(id, RoadmapChange.WriteGuide(Typed("a".repeat(5001), joined))))
        assertEquals(joined, keeper.about(id).guide)
        assertEquals(done, keeper.change(id, RoadmapChange.WriteGuide(Typed("", joined))))
        assertEquals("", keeper.about(id).guide)
    }

    @Test
    fun `an exported roadmap goes by its name, and makes the same steps again`() = runBlocking {
        val keeper = keeper(phone.shelf())
        val id = keeper.plant("Work/home", "# Work/home\n\n- Big task\n  - Small task\n")
        val file = checkNotNull(keeper.open(id).exported("Work/home"))
        assertEquals("Work-home.md", file.name)

        val again = keeper.plant("Work/home", file.text)
        assertEquals(RoadmapFile(file.name, file.text), keeper.open(again).exported("Work/home"))
        assertEquals(keeper.open(id).counts, keeper.open(again).counts)
    }

    @Test
    fun `a change of the roadmap whose end is not known is told by what stands afterwards`() = runBlocking {
        val shelf = phone.shelf()
        val keeper = keeper(shelf)
        val id = keeper.plant("Original roadmap", "")
        val sky = keeper.wearSky(id)
        val changes = listOf(
            RoadmapChange.Rename(" Renamed "),
            RoadmapChange.WriteGuide(Typed("A step a day.", "")),
            RoadmapChange.NameKind(sky, "Build"),
            RoadmapChange.DescribeKind(sky, "Things you make"),
            RoadmapChange.RecolourKind(sky, Hue.Plum),
            RoadmapChange.MakeKind(Hue.Sky),
        )
        shelf.isKnown = false

        for (change in changes) {
            shelf.writes = false
            assertEquals(Ended.NotWritten, keeper.change(id, change))
            shelf.writes = true
            assertEquals(done, keeper.change(id, change))
        }

        val deletion = RoadmapChange.DeleteKind(checkNotNull(keeper.about(id).wearer(Hue.Sky)?.id))
        shelf.writes = false
        assertEquals(Ended.NotWritten, keeper.change(id, deletion))
        shelf.writes = true
        assertEquals(done, keeper.change(id, deletion))
    }
}
