package works.windmill.shell

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.runComposeUiTest
import java.time.LocalDate
import java.time.ZoneId
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.AiAllowance
import works.windmill.core.Money
import works.windmill.core.PlanStanding
import works.windmill.core.PurchaseEnd
import works.windmill.core.SeenPlan
import works.windmill.core.Shop
import works.windmill.design.rows.RowPlace
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class PlanPageTest {
    private val twelve = Money("12.00", "USD")

    private fun ms(day: String) = LocalDate.parse(day).atTime(12, 0).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()

    // Its days are told as they are from January 24, 2027.
    private fun read(
        standing: PlanStanding,
        others: List<PlanStanding> = emptyList(),
        isPaidTwice: Boolean = false,
        isOn: Boolean = true,
        isTest: Boolean = false,
        runsFree: Boolean = false,
        left: AiAllowance? = AiAllowance(isWindmillOnes = true, remaining = Money("5", "USD"), limit = Money("7", "USD")),
    ) = KnownPlan.Read(SeenPlan(standing, others, isPaidTwice, isOn, isTest, runsFree), charge = null, left, LocalDate.of(2027, 1, 24))

    // From the top of the screen down.
    private fun ComposeUiTest.words(): List<String> {
        waitForIdle()
        val nodes = onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.Text), useUnmergedTree = true).fetchSemanticsNodes()
        return nodes.sortedBy { it.positionInRoot.y }.map { it.config[SemanticsProperties.Text].joinToString() }
    }

    @Test
    fun `the page says what the account holds, what follows from it and who bills it`() = runComposeUiTest {
        var plan by mutableStateOf<KnownPlan>(KnownPlan.Unread)
        setContent { WindmillTheme(Palette.Shell) { PlanPage(plan, onTryAgain = {}, onBack = {}) } }

        // What is included is the same under all of them that have the name.
        fun said(told: KnownPlan): String {
            plan = told
            return words().takeWhile { it != "What’s included" }.joinToString(" | ")
        }

        assertEquals("Plan | Couldn’t load your plan | Try again", said(KnownPlan.Unread))
        assertEquals("Plan | Update Windmill to see your plan.", said(KnownPlan.NewerAppAlone))
        assertEquals("Plan | Update Windmill to see your plan.", said(read(PlanStanding.NewerAppAlone, left = null)))
        val billedToo = listOf(PlanStanding.Paused(Shop.WEB))
        assertEquals("Plan | Update Windmill to see your plan.", said(read(PlanStanding.NewerAppAlone, billedToo)))
        assertEquals("Plan | Free | AI left | \$5.00 of \$7.00", said(read(PlanStanding.Free, isOn = false)))
        assertEquals(
            "Windmill One | Active | This account has Windmill One without a subscription. Nothing is charged. | AI left | \$5.00 of \$7.00",
            said(read(PlanStanding.Given)),
        )
        assertEquals(
            "Windmill One | Active | Renews | Oct 23, 2027 | Next charge | \$12.00 | AI left | \$5.00 of \$7.00 | Billed by | Google Play",
            said(read(PlanStanding.Renews(ms("2027-10-23"), twelve, Shop.GOOGLE_PLAY))),
        )
        assertEquals(
            "Windmill One | Active | Waiting for Apple to confirm the renewal. Until then, AI runs on the free allowance." +
                " | Renews | Renewing | Next charge | \$12.00 | AI allowance | Free until renewed" +
                " | Billed by | App Store | Bought in the App Store. Change or cancel it there, on your iPhone.",
            said(read(PlanStanding.Renewing(twelve, Shop.APP_STORE), runsFree = true)),
        )
        assertEquals(
            "Windmill One | Ends Feb 14 | Renewal is off, so Paddle won’t charge again." +
                " | Billed by | Paddle | Bought on the web. Change or cancel it where you bought it.",
            said(read(PlanStanding.Ends(ms("2027-02-14"), Shop.WEB), left = null)),
        )
        assertEquals(
            "Windmill One | Payment problem | Google Play is retrying the payment. Until it goes through, AI runs on the free allowance and Talk waits." +
                " | AI allowance | Free until paid | Billed by | Google Play",
            said(read(PlanStanding.PaymentFails(Shop.GOOGLE_PLAY), runsFree = true)),
        )
        assertEquals(
            "Windmill One | On hold | Google Play couldn’t charge your payment method. Windmill One comes back when a charge goes through." +
                " | Billed by | Google Play",
            said(read(PlanStanding.OnHold(Shop.GOOGLE_PLAY), isOn = false)),
        )
        assertEquals("Windmill One | On hold | Billed by | Google Play", said(read(PlanStanding.OnHold(Shop.GOOGLE_PLAY))))
        assertEquals("Windmill One | Paused | Billed by | Google Play", said(read(PlanStanding.Paused(Shop.GOOGLE_PLAY), isOn = false)))
        assertEquals(
            "Plan | Refunded Jan 2 | Windmill One and the AI that was left ended then.",
            said(read(PlanStanding.Refunded(ms("2027-01-02")), isOn = false)),
        )

        val stays = "Everything you made stays, and AI is back on the free allowance."
        val ends = listOf(PurchaseEnd.CANCELLED, PurchaseEnd.UNPAID, null)
        assertEquals(
            listOf(
                "Plan | Ended Dec 31, 2026 | Renewal was turned off. $stays",
                "Plan | Ended Dec 31, 2026 | Google Play couldn’t charge your payment method. $stays",
                "Plan | Ended Dec 31, 2026 | $stays",
            ),
            ends.map { said(read(PlanStanding.Ended(ms("2026-12-31"), it, Shop.GOOGLE_PLAY), isOn = false)) },
        )
    }

    @Test
    fun `how the plan stands is said by itself to whoever cannot see it, as the answer comes`() = runComposeUiTest {
        var plan by mutableStateOf<KnownPlan>(KnownPlan.Loading)
        setContent { WindmillTheme(Palette.Shell) { PlanPage(plan, onTryAgain = {}, onBack = {}) } }

        fun saidByThemselves(): List<String> {
            waitForIdle()
            val live = onAllNodes(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
            return live.fetchSemanticsNodes().map { it.config[SemanticsProperties.Text].joinToString() }
        }

        assertEquals(emptyList<String>(), saidByThemselves())
        plan = read(PlanStanding.Paused(Shop.GOOGLE_PLAY), isOn = false)
        assertEquals(listOf("Paused"), saidByThemselves())
        plan = KnownPlan.Unread
        assertEquals(listOf("Couldn’t load your plan"), saidByThemselves())
    }

    @Test
    fun `whoever pays twice reads that before the rest, and any other subscription stands after it`() = runComposeUiTest {
        var plan by mutableStateOf<KnownPlan>(KnownPlan.Loading)
        setContent { WindmillTheme(Palette.Shell) { PlanPage(plan, onTryAgain = {}, onBack = {}) } }
        val renews = PlanStanding.Renews(ms("2027-02-14"), price = null, Shop.GOOGLE_PLAY)

        plan = read(renews, listOf(PlanStanding.Renews(ms("2027-02-20"), twelve, Shop.APP_STORE)), isPaidTwice = true, isTest = true, left = null)
        val paidTwice = listOf(
            "Windmill One", "Active", "Sandbox", "Test purchase. No money is taken.",
            "You’re paying twice", "App Store", "Active",
            "Two subscriptions pay for Windmill One. Keep one and cancel the other where it’s billed.",
            "Renews", "Feb 14, 2027", "Billed by", "Google Play",
            "What’s included",
        )
        assertEquals(paidTwice, words().take(paidTwice.size))

        plan = read(renews, listOf(PlanStanding.Ends(ms("2027-02-20"), Shop.WEB)), left = null)
        val paidOnce = listOf(
            "Windmill One", "Active",
            "Renews", "Feb 14, 2027", "Billed by", "Google Play",
            "Other subscriptions", "Paddle", "Ends Feb 20",
            "What’s included",
        )
        assertEquals(paidOnce, words().take(paidOnce.size))
    }

    @Test
    fun `You names Windmill One only to whoever has it, and says first what waits for them`() = runComposeUiTest {
        val day = ms("2027-02-14")
        val renews = PlanStanding.Renews(day, twelve, Shop.GOOGLE_PLAY)
        val plans = listOf(
            KnownPlan.Loading,
            KnownPlan.Unread,
            read(PlanStanding.Free, isOn = false),
            read(PlanStanding.Ended(day, PurchaseEnd.CANCELLED, Shop.WEB), isOn = false),
            read(PlanStanding.Given),
            read(renews),
            read(renews, listOf(renews), isPaidTwice = true),
            read(PlanStanding.Renewing(twelve, Shop.GOOGLE_PLAY)),
            read(PlanStanding.Ends(day, Shop.GOOGLE_PLAY)),
            read(PlanStanding.PaymentFails(Shop.GOOGLE_PLAY)),
            read(PlanStanding.OnHold(Shop.GOOGLE_PLAY), isOn = false),
            read(PlanStanding.Paused(Shop.GOOGLE_PLAY), isOn = false),
        )
        setContent {
            WindmillTheme(Palette.Shell) {
                Column { plans.forEach { PlanRow(PlanDoor(it) {}, RowPlace.Alone) } }
            }
        }

        val lines = listOf(
            "Plan",
            "Plan", "Couldn’t load",
            "Plan", "Free",
            "Plan", "Free",
            "Windmill One is on", "Journal by voice, more from Coach",
            "Windmill One is on", "Journal by voice, more from Coach",
            "Windmill One", "You’re paying twice",
            "Windmill One", "Renewing",
            "Windmill One", "Ends Feb 14",
            "Windmill One", "Payment didn’t go through",
            "Windmill One", "Payment didn’t go through",
            "Windmill One", "Paused",
        )
        assertEquals(lines, words())
    }
}
