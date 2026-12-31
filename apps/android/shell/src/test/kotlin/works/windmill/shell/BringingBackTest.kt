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
import works.windmill.core.SignInDoor
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class BringingBackTest {
    @Test
    fun `the page begins with the door that its person came by, or with its title where they chose none`() = runComposeUiTest {
        var door by mutableStateOf<SignInDoor?>(null)
        setContent { WindmillTheme(Palette.Shell) { BringingBack(Room.Gym, rooms = emptyList(), door) } }

        val named = (SignInDoor.entries + null).map { came ->
            door = came
            waitForIdle()
            onNode(hasText("Bringing it back")).fetchSemanticsNode().config[SemanticsProperties.Text].map { it.text }.first()
        }
        val chosen = listOf("SIGNED IN WITH EMAIL", "SIGNED IN WITH GOOGLE", "SIGNED IN WITH APPLE")
        assertEquals(chosen + List(2) { "Bringing it back" }, named)
    }
}
