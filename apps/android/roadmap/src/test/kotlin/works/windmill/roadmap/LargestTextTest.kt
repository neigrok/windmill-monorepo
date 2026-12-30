@file:OptIn(ExperimentalTestApi::class)

package works.windmill.roadmap

import androidx.activity.ComponentActivity
import androidx.compose.runtime.remember
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.runAndroidComposeUiTest
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.pictures.Phone
import works.windmill.pictures.assertFieldInSightOverKeyboard
import works.windmill.pictures.unwholeTexts
import works.windmill.roadmap.cover.LinkedRoadmap
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork

@RunWith(RobolectricTestRunner::class)
class LargestTextTest {
    private fun assertWhole(roadmap: String, seat: SharingSeat = SharingSeat(), lead: AndroidComposeUiTest<ComponentActivity>.() -> Unit) {
        val step = FakeStep("task", "Big task", addedAt = Instant.parse("2030-01-01T08:00:00Z"), doneAt = Instant.parse("2030-01-31T08:00:00Z"))
        val store = RoadmapFake(listOf(FakeRoadmap("big", roadmap, listOf(step))))
        store.shared.known["shown"] = FakeRoadmap("shown", "Donaudampfschifffahrt lernen", listOf(step))

        val texts = unwholeTexts(lead) {
            val work = RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob()))
            WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work, sharing = seat)) }
        }

        assertEquals(emptyList<String>(), texts.broken)
        assertEquals(emptyList<String>(), texts.cut)
    }

    private fun AndroidComposeUiTest<ComponentActivity>.act(words: Int) = act(activity!!.getString(words))

    private fun AndroidComposeUiTest<ComponentActivity>.act(words: String) {
        onNode((hasText(words) or hasContentDescription(words)) and hasClickAction()).performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
    }

    @Test
    fun `the Board of a roadmap with a long name is whole`() = assertWhole("Donaudampfschifffahrt lernen") {}

    @Test
    fun `on a phone on its side a very long name leaves a step in sight`() {
        val name = "Segeln lernen, bis zur Überfahrt nach Helgoland und wieder zurück nach Hause, ehe der Winter die Häfen schließt"
        val store = RoadmapFake(listOf(FakeRoadmap("big", name, listOf(FakeStep("task", "Big task")))))

        Phone(640, 320, textScale = 2f).hold()
        runAndroidComposeUiTest<ComponentActivity> {
            setContent {
                val work = remember { RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob())) }
                WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work)) }
            }
            waitForIdle()

            val step = onNode(hasText("Big task"), useUnmergedTree = true).fetchSemanticsNode()
            val foot = onNodeWithContentDescription("New step").fetchSemanticsNode()
            val endOfStep = step.positionInRoot.y + step.size.height
            assertTrue("The step ends at $endOfStep, and the foot begins at ${foot.boundsInRoot.top}", endOfStep <= foot.boundsInRoot.top)
        }
    }

    @Test
    fun `the kinds are whole`() = assertWhole("Big roadmap") {
        act("Big roadmap")
        act(R.string.roadmap_details)
        act(R.string.kinds)
    }

    @Test
    fun `the activity is whole`() = assertWhole("Donaudampfschifffahrt lernen") {
        act("Donaudampfschifffahrt lernen")
        act(R.string.roadmap_details)
        act(R.string.activity)
    }

    @Test
    fun `somebody else's roadmap by its link is whole`() = assertWhole("Big roadmap") {
        act("Big task")
        act(R.string.open_menu)
        act(R.string.edit_details)
        act(R.string.opened_roadmap)
        copy("https://windmill.works/t/shown")
        act(R.string.a_copied_link)
    }

    @Test
    fun `somebody else's roadmap is whole as its list, on its step and where it cannot be opened`() {
        val opened = FakeStep("task", "Big task", "How the big task is done.", opens = OpenedRoadmap("other", "Small roadmap", Counts(3, 8)))
        val store = RoadmapFake(listOf(FakeRoadmap("own", "Big roadmap", listOf(opened))))
        store.shared.known["shown"] = FakeRoadmap("shown", "Donaudampfschifffahrt lernen", listOf(opened))

        for (named in listOf("shown", "shown#?step=task", "private")) {
            val texts = unwholeTexts(lead = { if (named == "shown") act(R.string.show_board) }) {
                val work = RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob()))
                WindmillTheme(Palette.Roadmap) {
                    LinkedRoadmap("https://windmill.works/t/$named", Roadmap(store.moment, work), onClose = {})
                }
            }

            assertEquals(emptyList<String>(), texts.broken)
            assertEquals(emptyList<String>(), texts.cut)
        }
    }

    @Test
    fun `the ways to share are whole`() = assertWhole("Big roadmap", SharingSeat(isSignedIn = true)) {
        act(R.string.share)
        act(R.string.public_link)
    }

    @Test
    fun `the way to a sign-in from there is whole`() = assertWhole("Big roadmap") {
        act(R.string.share)
    }

    @Test
    fun `a new roadmap is whole`() = assertWhole("Big roadmap") {
        act("Big roadmap")
        act(R.string.all_roadmaps_and_more)
        act(R.string.new_roadmap)
        assertFieldInSightOverKeyboard(height = 260)
    }
}
