@file:OptIn(ExperimentalTestApi::class)

package works.windmill.roadmap.sharing

import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Intent
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.runAndroidComposeUiTest
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.SharingSeat
import works.windmill.roadmap.closeSheet
import works.windmill.roadmap.goBack
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.FakeRoadmap
import works.windmill.roadmap.kept.FakeStep
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.RoadmapFake
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Sharing
import works.windmill.roadmap.tap
import works.windmill.roadmap.tapSymbol
import works.windmill.roadmap.wait

@RunWith(RobolectricTestRunner::class)
class ShareSheetTest {
    private val store = RoadmapFake(
        listOf(
            FakeRoadmap("big", "Big roadmap", listOf(FakeStep("big", "Big task", opens = OpenedRoadmap("small", counts = Counts(0, 1), isOwned = true)))),
            FakeRoadmap("small", "Big task", listOf(FakeStep("only", "Only task")), under = "big"),
        ),
    )
    private val work by lazy { RoadmapWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob())) }
    private var seat by mutableStateOf(SharingSeat(isSignedIn = true))

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        RuntimeEnvironment.setQualifiers("en-w412dp-h839dp-mdpi")
    }

    private fun inRoom(steps: AndroidComposeUiTest<ComponentActivity>.() -> Unit) = runAndroidComposeUiTest<ComponentActivity> {
        setContent { WindmillTheme(Palette.Roadmap) { RoadmapRoom(menu = {}, Roadmap(store.moment, work, sharing = seat)) } }
        waitForIdle()
        steps()
    }

    private fun AndroidComposeUiTest<ComponentActivity>.share() {
        tap("Big roadmap")
        tap("Share")
    }

    // Of the sheet: whether the link is public, the sentence under it, and what can be tapped.
    private fun AndroidComposeUiTest<ComponentActivity>.told(): List<String> {
        fun words(those: SemanticsMatcher) = onAllNodes(those).fetchSemanticsNodes()
            .sortedBy { it.boundsInRoot.top }
            .map { node -> node.config[SemanticsProperties.Text].joinToString { it.text } }

        val turns = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Switch)
        val switch = onAllNodes(turns).fetchSemanticsNodes().map { "${it.config[SemanticsProperties.ToggleableState]}" }
        val acts = listOf("Share link", "Copy link", "Sign in").map { hasText(it) and hasClickAction() }
        return switch + words(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite)) + acts.flatMap(::words)
    }

    private fun hear(sharing: (Sharing) -> Sharing) =
        store.change { roadmaps -> roadmaps.map { if (it.id == "big") it.copy(sharing = sharing(it.sharing)) else it } }

    @Test
    fun `a roadmap is shown to everybody with its link, which goes to another app or is copied, and to its owner alone again`() = inRoom {
        share()
        assertEquals(listOf("Off", "Only you can view this roadmap."), told())

        tap("Public link")
        val anyone = "Anyone with this link can view and fork this roadmap, and it can appear in the public gallery."
        assertEquals(listOf("On", anyone, "Share link", "Copy link"), told())

        tap("Share link")
        val asked = shadowOf(activity).nextStartedActivity
        val sent = checkNotNull(asked.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java))
        assertEquals(
            listOf(Intent.ACTION_CHOOSER, Intent.ACTION_SEND, "text/plain", "https://windmill.works/t/big", "Big roadmap"),
            listOf(asked.action, sent.action, sent.type, sent.getStringExtra(Intent.EXTRA_TEXT), sent.getStringExtra(Intent.EXTRA_TITLE)),
        )

        tap("Copy link")
        wait(seconds = 1)
        val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)
        assertEquals("https://windmill.works/t/big", clipboard.primaryClip?.getItemAt(0)?.text)
        assertEquals(emptyList<String>(), told())

        share()
        tap("Public link")
        assertEquals(listOf("Off", "Only you can view this roadmap."), told())
        closeSheet()
        assertEquals(emptyList<String>(), told())
    }

    @Test
    fun `the sentence says what is true now, before the account has heard of the change and without a connection`() = inRoom {
        val link = "https://windmill.works/t/big"
        share()

        val said = mutableListOf<String>()
        for (isOffline in listOf(false, true)) {
            seat = SharingSeat(isSignedIn = true, isOffline)
            for (isPublic in listOf(true, false)) {
                for (isHeard in listOf(false, true)) {
                    for (hasSubtrees in listOf(false, true)) {
                        hear { Sharing(link.takeIf { isPublic }, isHeard, hasSubtrees) }
                        waitForIdle()
                        said += told()[1]
                    }
                }
            }
        }

        val soon = "This link opens once the change reaches Windmill."
        val online = "This link opens once the change reaches Windmill, when you’re online again."
        val then = "Then anyone with it can view and fork this roadmap, and it can appear in the public gallery."
        val thenAll = "Then anyone with it can view and fork this roadmap, subtrees included, and it can appear in the public gallery."
        val needs = "Sharing needs a connection."
        val expected = listOf(
            "$soon $then",
            "$soon $thenAll",
            "Anyone with this link can view and fork this roadmap, and it can appear in the public gallery.",
            "Anyone with this link can view and fork this roadmap, subtrees included, and it can appear in the public gallery.",
            "The link keeps opening until the change reaches Windmill.",
            "The link keeps opening until the change reaches Windmill.",
            "Only you can view this roadmap.",
            "Only you can view this roadmap.",
            "$online $then",
            "$online $thenAll",
            needs,
            needs,
            "The link keeps opening until the change reaches Windmill, when you’re online again.",
            "The link keeps opening until the change reaches Windmill, when you’re online again.",
            needs,
            needs,
        )
        assertEquals(expected, said)
        onNodeWithText("Public link").assertIsNotEnabled().assertHasNoClickAction()
    }

    @Test
    fun `without an account the sheet leads to one, waits beneath the sign-in, and stands there again after it`() = inRoom {
        var asked = 0
        seat = SharingSeat(onSignIn = { asked += 1 })
        share()
        assertEquals(listOf("Off", "Sign in to share a roadmap.", "Sign in"), told())
        onNodeWithText("Public link").assertIsNotEnabled()

        tap("Sign in")
        seat = SharingSeat(isCovered = true)
        wait(seconds = 1)
        assertEquals(1, asked)
        assertEquals(emptyList<String>(), told())

        seat = SharingSeat(isSignedIn = true)
        wait(seconds = 1)
        assertEquals(listOf("Off", "Only you can view this roadmap."), told())

        seat = SharingSeat()
        closeSheet()
        seat = SharingSeat(isSignedIn = true)
        wait(seconds = 1)
        assertEquals(emptyList<String>(), told())
    }

    @Test
    fun `a step has a link of its own while others can see it, and one that a step owns is shared from above`() = inRoom {
        tap("Big task")
        tapSymbol("Open the menu")
        onNodeWithText("Copy link").assertDoesNotExist()
        goBack()

        hear { it.copy(link = "https://windmill.works/t/big") }
        tap("Big task")
        tapSymbol("Open the menu")
        tap("Copy link")
        val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)
        assertEquals("https://windmill.works/t/big#?step=big", clipboard.primaryClip?.getItemAt(0)?.text)

        tap("Open subtree")
        tap("Big task")
        onNodeWithText("Roadmap details").assertIsDisplayed()
        onNodeWithText("Share").assertDoesNotExist()
    }

    @Test
    fun `once every step is done the Board itself offers to share, but not one that a step owns`() {
        for (roadmap in listOf("big", "small")) {
            store.change(roadmap) { steps -> steps.map { it.copy(doneAt = Instant.parse("2030-01-31T12:00:00Z")) } }
        }

        inRoom {
            tap("Share")
            assertEquals(listOf("Off", "Only you can view this roadmap."), told())
            closeSheet()

            tap("Big task")
            tap("Open subtree")
            onNodeWithText("Add a step whenever you’re ready.").assertIsDisplayed()
            onNodeWithText("Share").assertDoesNotExist()
        }
    }
}
