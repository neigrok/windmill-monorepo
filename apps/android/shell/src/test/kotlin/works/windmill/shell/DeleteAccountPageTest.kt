package works.windmill.shell

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.runComposeUiTest
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.PlanCharge
import works.windmill.core.PlanStanding
import works.windmill.core.SeenPlan
import works.windmill.core.Shop
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class DeleteAccountPageTest {
    @Test
    fun `nothing is deleted before the phone has counted what goes and its person has typed the address`() = runComposeUiTest {
        var goes by mutableStateOf<GoesToo?>(null)
        var isUnderWay by mutableStateOf(false)
        val done = mutableListOf<String>()
        val acts = DeletionActs({ done += "types" }, { done += "deletes" }, { done += "tries again" }, { done += "updates" }, { done += "signs in" })
        setContent {
            WindmillTheme(Palette.Shell) {
                DeleteAccountPage("john@example.com", charged(PlanCharge.Nothing), goes, isUnderWay, refusal = null, { it == "john@example.com" }, acts, { done += "goes back" })
            }
        }
        // The bar names the page by the same words.
        fun deletes() = onNode(hasText("Delete account") and hasClickAction())

        onNode(hasSetTextAction()).performTextReplacement("john@example.com")
        deletes().assertIsNotEnabled()
        goes = GoesToo(unsent = 2, hasSetAside = true)
        waitForIdle()
        onNodeWithText("2 changes on this phone haven’t been confirmed by your account. They are deleted too.").assertIsDisplayed()
        onNodeWithText("This phone also keeps a damaged file", substring = true).assertExists()
        deletes().assertIsEnabled()

        onNode(hasSetTextAction()).performTextReplacement("jane@example.com")
        deletes().assertIsNotEnabled()
        onNode(hasSetTextAction()).performTextReplacement("john@example.com")
        deletes().performClick()
        isUnderWay = true
        waitForIdle()
        onNodeWithText("Deleting…").assertIsNotEnabled()
        onNodeWithContentDescription("Back").performClick()
        assertEquals(listOf("types", "types", "types", "deletes"), done)
    }

    @Test
    fun `nobody deletes their account before they could read who goes on charging them`() = runComposeUiTest {
        var plan by mutableStateOf<KnownPlan>(KnownPlan.Loading)
        val acts = DeletionActs({}, {}, {}, {}, {})
        setContent {
            WindmillTheme(Palette.Shell) {
                DeleteAccountPage("john@example.com", plan, GoesToo(0, false), isUnderWay = false, refusal = null, { it.isNotEmpty() }, acts, onBack = {})
            }
        }
        onNode(hasSetTextAction()).performTextReplacement("john@example.com")
        fun deletes() = onNode(hasText("Delete account") and hasClickAction())
        mainClock.advanceTimeBy(1_000)
        onNodeWithText("Loading…").assertExists()
        deletes().assertIsNotEnabled()

        // Whoever cannot see it is told, since it comes after the page has opened.
        fun said(told: KnownPlan): List<String> {
            plan = told
            waitForIdle()
            deletes().assertIsEnabled()
            val sentences = onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion)).fetchSemanticsNodes()
            return sentences.map { it.config[SemanticsProperties.Text].joinToString() }
        }
        assertEquals(emptyList<String>(), said(charged(PlanCharge.Nothing)))
        val nobodyKnows = listOf("Couldn’t load your plan. Any subscription keeps charging until you cancel.")
        listOf(KnownPlan.Unread, KnownPlan.NewerAppAlone, charged(null)).forEach { assertEquals(nobodyKnows, said(it)) }
        val everyShop = listOf(
            "Google Play keeps charging until you cancel.",
            "Apple keeps charging until you cancel. Cancel it on your iPhone.",
            "windmill.works keeps charging until you cancel.",
        )
        assertEquals(everyShop, said(charged(PlanCharge.GoesOn(Shop.entries))))
        val chargesNoMore = listOf(
            "Windmill One won’t renew, so Google Play won’t charge again.",
            "Windmill One won’t renew, so Apple won’t charge again.",
            "Windmill One won’t renew, so windmill.works won’t charge again.",
        )
        assertEquals(chargesNoMore, Shop.entries.flatMap { said(charged(PlanCharge.RunsOut(it))) })
    }

    @Test
    fun `nothing moves for whoever has no plan, unless the answer is late`() = runComposeUiTest {
        var plan by mutableStateOf<KnownPlan>(KnownPlan.Loading)
        val acts = DeletionActs({}, {}, {}, {}, {})
        mainClock.autoAdvance = false
        setContent {
            WindmillTheme(Palette.Shell) {
                DeleteAccountPage("john@example.com", plan, GoesToo(0, false), isUnderWay = false, refusal = null, { it.isNotEmpty() }, acts, onBack = {})
            }
        }
        fun top() = onNodeWithText("This deletes your account", substring = true).fetchSemanticsNode().positionInRoot.y
        fun loads() = onAllNodes(hasText("Loading…")).fetchSemanticsNodes().isNotEmpty()
        fun topsAfter(answer: KnownPlan): List<Float> {
            plan = answer
            waitForIdle()
            return List(60) {
                mainClock.advanceTimeByFrame()
                top()
            }
        }
        mainClock.advanceTimeBy(400)
        val stands = top()
        assertEquals(false, loads())
        assertEquals(List(60) { stands }, topsAfter(charged(PlanCharge.Nothing)))

        val aside = topsAfter(KnownPlan.Loading).last()
        assertEquals(true to true, loads() to (aside > stands))
        val back = topsAfter(charged(PlanCharge.Nothing))
        assertEquals(false to stands, loads() to back.last())
        assertTrue("it goes back by steps: $back", back.count { it > stands && it < aside } > 3)
        assertEquals(back.sortedDescending(), back)
    }

    @Test
    fun `whatever stands in the way has one way on`() = runComposeUiTest {
        var refusal by mutableStateOf(DeletionRefusal.NoAnswer)
        val done = mutableListOf<String>()
        val acts = DeletionActs({ done += "types" }, { done += "deletes" }, { done += "tries again" }, { done += "updates" }, { done += "signs in" })
        setContent {
            WindmillTheme(Palette.Shell) {
                DeleteAccountPage("john@example.com", KnownPlan.Loading, goes = null, isUnderWay = false, refusal, { it.isNotEmpty() }, acts, onBack = {})
            }
        }
        onNode(hasSetTextAction()).performTextReplacement("john@example.com")

        val ways = DeletionRefusal.entries.map { why ->
            refusal = why
            waitForIdle()
            val button = when (why) {
                DeletionRefusal.NewerAppAlone -> "Get the update"
                DeletionRefusal.SignedOut, DeletionRefusal.Unconfirmed -> "Sign in again"
                DeletionRefusal.NoAnswer, DeletionRefusal.NotNow, DeletionRefusal.NotBegun -> "Try again"
            }
            done.clear()
            onNodeWithText(button).performClick()
            why to done.single()
        }
        val expected = listOf(
            DeletionRefusal.NoAnswer to "tries again",
            DeletionRefusal.NotNow to "tries again",
            DeletionRefusal.NewerAppAlone to "updates",
            DeletionRefusal.SignedOut to "signs in",
            DeletionRefusal.Unconfirmed to "signs in",
            DeletionRefusal.NotBegun to "tries again",
        )
        assertEquals(expected, ways)
    }

    @Test
    fun `whoever has data of a deleted account here tries again, and is done once it is gone`() = runComposeUiTest {
        var isStillHere by mutableStateOf(true)
        var isUnderWay by mutableStateOf(false)
        val done = mutableListOf<String>()
        setContent {
            WindmillTheme(Palette.Shell) {
                AccountDeletedPage(LocalDate.of(2027, 1, 24), isStillHere, isUnderWay, { done += "tries again" }, { done += "is done" })
            }
        }
        onNodeWithText("Sign in before Jan 24 to bring it back.").assertIsDisplayed()
        onNodeWithText("Its data is still on this phone.").assertIsDisplayed()
        onNodeWithText("Try again").performClick()

        isUnderWay = true
        waitForIdle()
        onNodeWithText("Deleting…").assertIsNotEnabled()

        isStillHere = false
        isUnderWay = false
        waitForIdle()
        onNodeWithText("Its data is still on this phone.").assertDoesNotExist()
        onNodeWithText("Done").performClick()
        assertEquals(listOf("tries again", "is done"), done)
    }

    // What is told of the plan itself is for its own page.
    private fun charged(charge: PlanCharge?) = KnownPlan.Read(
        SeenPlan(PlanStanding.Free, others = emptyList(), isPaidTwice = false, isOn = false, isTest = false, runsFree = false),
        charge,
        left = null,
        today = LocalDate.of(2027, 1, 24),
    )
}
