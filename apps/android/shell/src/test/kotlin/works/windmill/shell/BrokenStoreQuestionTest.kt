package works.windmill.shell

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.runComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.StoreOnPhone
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class BrokenStoreQuestionTest {
    @Test
    fun `work that was never sent is spoken of wherever there may be some, and not of the settings`() = runComposeUiTest {
        val work = "The file is damaged. You can set it aside and start with an empty one. What’s in your account comes back once you’re signed in. " +
            "Nothing is deleted, but work that was never sent stays in the old file, and this app can’t show it now."
        val settings = "The file is damaged. You can set it aside and start with new settings. Your work isn’t in it."
        val asked = listOf(
            Triple(StoreOnPhone.ROADMAP, "Couldn’t open your roadmaps", work),
            Triple(StoreOnPhone.JOURNAL, "Couldn’t open your pages", work),
            Triple(StoreOnPhone.GYM, "Couldn’t open your training", work),
            Triple(StoreOnPhone.PHONE, "Couldn’t open the app’s settings", settings),
        )
        val answers = mutableListOf<String>()
        var store by mutableStateOf(StoreOnPhone.ROADMAP)
        setContent {
            WindmillTheme(Palette.Shell) { BrokenStoreQuestion(store, onSetAside = { answers += "aside" }, onLeave = { answers += "stays" }) }
        }

        for ((broken, title, words) in asked) {
            store = broken
            waitForIdle()
            onNodeWithText(title).assertIsDisplayed()
            onNodeWithText(words).assertIsDisplayed()
        }
        onNodeWithText("Set it aside").performClick()
        onNodeWithText("Not now").performClick()
        assertEquals(listOf("aside", "stays"), answers)
    }
}
