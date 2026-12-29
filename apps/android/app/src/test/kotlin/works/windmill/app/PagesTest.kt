package works.windmill.app

import androidx.compose.runtime.saveable.SaverScope
import androidx.savedstate.savedState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.shell.Room

@RunWith(RobolectricTestRunner::class)
class PagesTest {
    private val pages = Pages(Page.InRoom(Room.Journal))

    @Test
    fun `another room takes the place of all that stood on the first`() {
        pages.open(Page.You)

        pages.replaceAll(Page.InRoom(Room.Gym))

        assertEquals(listOf(Page.InRoom(Room.Gym)), pages.all)
    }

    @Test
    fun `a tap repeated while its page is on the way asks for nothing more`() {
        pages.open(Page.You)
        pages.open(Page.You)
        assertEquals(listOf(Page.InRoom(Room.Journal), Page.You), pages.all)

        pages.back()
        pages.back()
        assertEquals(listOf(Page.InRoom(Room.Journal)), pages.all)
    }

    @Test
    fun `the pages of the way in are gone with it, and what was beneath them stands there again`() {
        pages.open(Page.You)
        pages.open(Page.EmailAddress)
        pages.open(Page.EmailCode("john@example.com"))

        pages.leaveSignIn()

        assertEquals(listOf(Page.InRoom(Room.Journal), Page.You), pages.all)
    }

    @Test
    fun `what Android kept gives the same pages, and nothing where a page is gone from the app`() {
        pages.replaceAll(Page.InRoom(Room.Roadmap))
        pages.open(Page.You)
        pages.open(Page.EmailCode("john@example.com"))
        val kept = with(Pages.Saver) { SaverScope { true }.save(pages) }!!
        assertEquals(listOf(Page.InRoom(Room.Roadmap), Page.You, Page.EmailCode("john@example.com")), Pages.Saver.restore(kept)?.all)

        val older = savedState {
            putInt("size", 1)
            putSavedState("0", savedState { putString("type", "attic") })
        }
        assertNull(Pages.Saver.restore(older))
    }
}
