package works.windmill.app

import android.os.Bundle
import android.os.Parcel
import androidx.activity.BackEventCompat
import androidx.annotation.StringRes
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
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
import works.windmill.pictures.waitFor
import works.windmill.pictures.waitUntilSo
import works.windmill.shell.R as Shell

// The way back, as Android asks for it: by the arrow, by a gesture it lets us follow, and after it has ended the app.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class BackTest {
    private lateinit var phone: ActivityController<MainActivity>

    private val back
        get() = phone.get().onBackPressedDispatcher

    private fun words(@StringRes id: Int): String = RuntimeEnvironment.getApplication().getString(id)

    // Its first page comes once the phone's file is read.
    private fun ComposeUiTest.begin(kept: Bundle? = null) {
        val start = Robolectric.buildActivity(MainActivity::class.java)
        phone = if (kept == null) start.setup() else start.setup(kept)
        waitUntilSo { (phone.get().application as WindmillApplication).remembered.firstPage != null }
        waitForIdle()
    }

    private fun opened(uses: ComposeUiTest.() -> Unit) = runEmptyComposeUiTest {
        begin()
        uses()
        phone.close()
    }

    // What stands on the screen: a room by the symbol that opens its menu, a page by its title.
    private fun ComposeUiTest.shown(): List<String> {
        val rooms = listOf(Shell.string.journal, Shell.string.gym, Shell.string.roadmap).map(::words)
        val titles = listOf(
            Shell.string.three_ways,
            Shell.string.map_what_you_learn,
            Shell.string.a_page_a_night,
            Shell.string.log_the_set,
            Shell.string.where_to_start,
            Shell.string.you,
            Shell.string.about_windmill,
            Gym.string.routines,
            Gym.string.the_log,
        ).map(::words)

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

    private fun ComposeUiTest.enter(@StringRes room: Int) {
        tap(Shell.string.skip)
        tap(room)
    }

    private fun ComposeUiTest.pressBack() {
        runOnUiThread { back.onBackPressed() }
        waitForIdle()
    }

    private fun ComposeUiTest.dragBackHalfWay() {
        fun finger(progress: Float) = BackEventCompat(0f, 400f, progress, BackEventCompat.EDGE_LEFT)

        runOnUiThread {
            back.dispatchOnBackStarted(finger(progress = 0f))
            back.dispatchOnBackProgressed(finger(progress = 0.5f))
        }
        waitForIdle()
    }

    private fun ComposeUiTest.letGoEarly() {
        runOnUiThread { back.dispatchOnBackCancelled() }
        waitForIdle()
    }

    // The process has gone, and a person comes back to the app out of the list of the last ones.
    private fun ComposeUiTest.endAndOpenAgain() {
        val kept = Bundle()
        phone.pause().stop().saveInstanceState(kept).destroy()
        begin(kept.throughTheSystem())
    }

    @Test
    fun `Back turns the introduction back, shows the page before, and leaves the app from the first`() =
        opened {
            tap(Shell.string.next)
            tap(Shell.string.next)
            assertEquals(listOf("A page a night."), shown())

            dragBackHalfWay()
            assertEquals(listOf("Map what you’re learning.", "A page a night."), shown())
            letGoEarly()
            assertEquals(listOf("A page a night."), shown())

            pressBack()
            pressBack()
            assertEquals(listOf("Three ways to grow."), shown())
            assertFalse("Back is still ours", back.hasEnabledCallbacks())
        }

    @Test
    fun `Back turns the introduction back also where its finger has begun to turn the page`() = opened {
        tap(Shell.string.next)
        onRoot().performTouchInput {
            down(centerLeft)
            repeat(4) { moveBy(Offset(width * 0.05f, 0f)) }
        }

        dragBackHalfWay()
        onRoot().performTouchInput { cancel() }
        pressBack()

        assertEquals(listOf("Three ways to grow."), shown())
    }

    @Test
    fun `a short quick swipe turns the introduction's page, also right after Next has turned one`() = opened {
        tap(Shell.string.next)
        onRoot().performTouchInput {
            swipe(Offset(width * 0.6f, centerY), Offset(width * 0.3f, centerY), durationMillis = 100)
        }
        waitForIdle()

        assertEquals(listOf("A page a night."), shown())
    }

    @Test
    fun `the introduction leads to the rooms, and none of the way in lies under the one that is chosen`() = opened {
        repeat(3) { tap(Shell.string.next) }
        tap(Shell.string.get_started)
        assertEquals(listOf("Where to start?"), shown())
        assertFalse("Back is still ours", back.hasEnabledCallbacks())

        tap(Shell.string.journal)
        assertEquals(listOf("Journal"), shown())
        assertFalse("Back is still ours", back.hasEnabledCallbacks())
    }

    @Test
    fun `Back leads from You to the room beneath it, and from there out of the app`() = opened {
        enter(Shell.string.journal)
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
    fun `Back turns the pages of About Windmill first, and its arrow and its last word lead to You`() = opened {
        enter(Shell.string.journal)
        openMenu(Shell.string.journal)
        tap(Shell.string.you)

        tap(Shell.string.about_windmill)
        tap(Shell.string.next)
        assertEquals(listOf("Map what you’re learning.", "About Windmill"), shown())
        pressBack()
        assertEquals(listOf("Three ways to grow.", "About Windmill"), shown())
        pressBack()
        assertEquals(listOf("You"), shown())

        tap(Shell.string.about_windmill)
        tap(Shell.string.next)
        onNodeWithContentDescription("Back").performClick()
        waitForIdle()
        assertEquals(listOf("You"), shown())

        tap(Shell.string.about_windmill)
        repeat(3) { tap(Shell.string.next) }
        tap(Shell.string.done)
        assertEquals(listOf("You"), shown())
    }

    @Test
    fun `Back leads from the log to the routines, and from there out of the app`() = opened {
        enter(Shell.string.gym)
        tap(Gym.string.the_log)
        assertEquals(listOf("Gym", "The log"), shown())

        pressBack()
        assertEquals(listOf("Gym", "Routines"), shown())
        assertFalse("Back is still ours", back.hasEnabledCallbacks())
    }

    @Test
    fun `the gesture shows what lies beneath while the finger is down, and takes nothing away if it is let go early`() =
        opened {
            enter(Shell.string.journal)
            openMenu(Shell.string.journal)
            tap(Shell.string.you)

            dragBackHalfWay()
            assertEquals(listOf("Journal", "You"), shown())

            letGoEarly()
            assertEquals(listOf("You"), shown())
        }

    @Test
    fun `after Android has ended the app it stands where it stood, with the same beneath it`() = opened {
        repeat(2) { tap(Shell.string.next) }
        endAndOpenAgain()
        assertEquals(listOf("A page a night."), shown())

        enter(Shell.string.gym)
        tap(Gym.string.the_log)
        openMenu(Shell.string.gym)
        tap(Shell.string.you)

        endAndOpenAgain()
        assertEquals(listOf("You"), shown())

        pressBack()
        assertEquals(listOf("Gym", "The log"), shown())
        assertFalse(menuStandsOpen())
    }

    @Test
    fun `opened anew without having been ended the app begins in the room it was left in, where Coach speaks first`() = opened {
        enter(Shell.string.gym)
        phone.close()

        begin()
        waitFor(hasText(words(Gym.string.coach_hello)))
        assertEquals(listOf("Gym"), shown())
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
