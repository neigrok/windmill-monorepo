package works.windmill.app

import android.os.Bundle
import android.os.Parcel
import androidx.activity.BackEventCompat
import androidx.annotation.StringRes
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.android.controller.ActivityController
import works.windmill.gym.R as Gym
import works.windmill.shell.R as Shell

// The way back, as Android asks for it: by the arrow, by a gesture it lets us follow, and after it has ended the app.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class BackTest {
    private lateinit var phone: ActivityController<MainActivity>

    private val back
        get() = phone.get().onBackPressedDispatcher

    private fun words(@StringRes id: Int): String = RuntimeEnvironment.getApplication().getString(id)

    private fun opened(uses: ComposeUiTest.() -> Unit) = runEmptyComposeUiTest {
        phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        uses()
        phone.close()
    }

    // What stands on the screen: a room by the symbol that opens its menu, a bar by its title.
    private fun ComposeUiTest.shown(): List<String> {
        val rooms = listOf(Shell.string.journal, Shell.string.gym, Shell.string.roadmap).map(::words)
        val titles = listOf(Shell.string.you, Gym.string.routines, Gym.string.the_log, Gym.string.coach).map(::words)

        return rooms.filter { exists(hasContentDescription(it)) } +
            titles.filter { exists(hasText(it) and isHeading()) }
    }

    private fun ComposeUiTest.exists(matcher: SemanticsMatcher) =
        onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty()

    private fun ComposeUiTest.menuStandsOpen() = exists(hasText(words(Shell.string.you)) and hasClickAction())

    private fun ComposeUiTest.openMenu(@StringRes room: Int) {
        onNodeWithContentDescription(words(room)).performClick()
        waitForIdle()
    }

    private fun ComposeUiTest.tap(@StringRes words: Int) {
        onNode(hasText(words(words)) and hasClickAction()).performClick()
        waitForIdle()
    }

    private fun ComposeUiTest.pressBack() {
        runOnUiThread { back.onBackPressed() }
        waitForIdle()
    }

    private fun gesture(progress: Float) =
        BackEventCompat(touchX = 0f, touchY = 400f, progress, BackEventCompat.EDGE_LEFT)

    @Test
    fun `Back leads from You to the room beneath it, and from there out of the app`() = opened {
        openMenu(Shell.string.journal)
        tap(Shell.string.roadmap)
        openMenu(Shell.string.roadmap)
        tap(Shell.string.you)
        assertEquals(listOf("You"), shown())

        pressBack()
        assertEquals(listOf("Roadmap"), shown())
        assertFalse("Back is still ours", back.hasEnabledCallbacks())
    }

    @Test
    fun `Back leads from the log to the routines, and from there out of the app`() = opened {
        openMenu(Shell.string.journal)
        tap(Shell.string.gym)
        tap(Gym.string.the_log)
        assertEquals(listOf("Gym", "The log"), shown())

        pressBack()
        assertEquals(listOf("Gym", "Routines"), shown())
        assertFalse("Back is still ours", back.hasEnabledCallbacks())
    }

    @Test
    fun `the gesture shows what lies beneath while the finger is down, and takes nothing away if it is let go early`() =
        opened {
            openMenu(Shell.string.journal)
            tap(Shell.string.you)

            runOnUiThread {
                back.dispatchOnBackStarted(gesture(progress = 0f))
                back.dispatchOnBackProgressed(gesture(progress = 0.5f))
            }
            waitForIdle()
            assertEquals(listOf("Journal", "You"), shown())

            runOnUiThread { back.dispatchOnBackCancelled() }
            waitForIdle()
            assertEquals(listOf("You"), shown())
        }

    @Test
    fun `after Android has ended the app it stands where it stood, with the same beneath it`() = opened {
        openMenu(Shell.string.journal)
        tap(Shell.string.gym)
        tap(Gym.string.coach)
        openMenu(Shell.string.gym)
        tap(Shell.string.you)

        val kept = Bundle()
        phone.pause().stop().saveInstanceState(kept).destroy()
        phone = Robolectric.buildActivity(MainActivity::class.java).setup(kept.throughTheSystem())
        waitForIdle()
        assertEquals(listOf("You"), shown())

        pressBack()
        assertEquals(listOf("Gym", "Coach"), shown())
        assertFalse(menuStandsOpen())
    }

    // Android keeps bytes and no objects, so what cannot be written down is lost here as it is on a phone.
    private fun Bundle.throughTheSystem(): Bundle {
        val parcel = Parcel.obtain()
        parcel.writeBundle(this)
        val bytes = parcel.marshall()
        parcel.recycle()

        val read = Parcel.obtain()
        read.unmarshall(bytes, 0, bytes.size)
        read.setDataPosition(0)
        return read.readBundle(MainActivity::class.java.classLoader)!!
    }
}
