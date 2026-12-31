package works.windmill.shell

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.v2.runComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.GymHolding
import works.windmill.core.GymHoldingKind
import works.windmill.core.PhoneHoldings
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class YouPageTest {
    @Test
    fun `a phone is told by a count for each room that holds something, and by that nobody is signed in where none does`() =
        runComposeUiTest {
            var holdings by mutableStateOf<PhoneHoldings?>(null)
            setContent {
                WindmillTheme(Palette.Shell) { YouPage(Appearance.System, {}, {}, {}, Owner.Phone(holdings)) }
            }

            fun told(pages: Int, gym: GymHolding?, roadmaps: Int): List<String> {
                holdings = PhoneHoldings(pages.toUInt(), gym, roadmaps.toUInt(), isWorkKept = false)
                waitForIdle()

                val phone = onNode(hasText("Only on this phone") or hasText("Not signed in")).fetchSemanticsNode()
                return phone.config[SemanticsProperties.Text].map { it.text.replace('\u00A0', ' ') }
            }

            val gyms = GymHoldingKind.entries.map { told(pages = 0, GymHolding(it, 2u), roadmaps = 0).last() }
            assertEquals(listOf("2 workouts", "2 routines", "2 weigh-ins", "2 notes", "2 custom movements"), gyms)

            val workout = GymHolding(GymHoldingKind.WORKOUTS, 1u)
            assertEquals(listOf("Only on this phone", "3 pages, 1 workout, 1 roadmap"), told(pages = 3, workout, roadmaps = 1))
            assertEquals(listOf("Only on this phone", "1 page, 2 roadmaps"), told(pages = 1, gym = null, roadmaps = 2))
            assertEquals("Not signed in", told(pages = 0, gym = null, roadmaps = 0).first())
        }
}
