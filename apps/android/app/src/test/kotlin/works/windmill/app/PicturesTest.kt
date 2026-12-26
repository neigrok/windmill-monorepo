package works.windmill.app

import androidx.annotation.StringRes
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.gym.R as Gym
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.pictures.press
import works.windmill.shell.Room

// The frame around the rooms. What stands in a room has its pictures in the room's own module.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class PicturesTest {
    private val pictures = Pictures(
        frame("day", Phone(412, 915)) +
            frame("night", Phone(412, 915, night = true)) +
            frame("text-200", Phone(360, 800, language = "ru", textScale = 2f)) +
            frame("de", Phone(360, 800, language = "de")) +
            frame("bn", Phone(360, 800, language = "bn")) +
            frame("on-its-side", Phone(915, 412)) +
            frame("wide", Phone(840, 900)),
    )

    private fun frame(folder: String, phone: Phone): List<Picture> {
        val menus = Room.entries.map { room ->
            Picture(
                folder,
                "menu-${room.name.lowercase()}",
                phone,
                sameEverywhere = false,
                lead = { press(hasContentDescription(words(room.title))) },
            ) {
                Windmill(Pages(Page.InRoom(room)))
            }
        }
        val log = Picture(folder, "gym-the-log", phone, lead = { press(hasText(words(Gym.string.the_log))) }) {
            Windmill(Pages(Page.InRoom(Room.Gym)))
        }
        val you = Picture(folder, "you", phone) {
            Windmill(Pages(Page.InRoom(Room.Journal)).apply { open(Page.You) })
        }

        return menus + log + you
    }

    private fun words(@StringRes id: Int): String = RuntimeEnvironment.getApplication().getString(id)

    @Test
    fun `the frame looks as in its pictures by day`() = pictures.assertUnchanged("day")

    @Test
    fun `the frame looks as in its pictures by night`() = pictures.assertUnchanged("night")

    @Test
    fun `the frame looks as in its pictures in Russian at the largest text`() = pictures.assertUnchanged("text-200")

    @Test
    fun `the frame looks as in its pictures in German`() = pictures.assertUnchanged("de")

    @Test
    fun `the frame looks as in its pictures in Bengali`() = pictures.assertUnchanged("bn")

    @Test
    fun `the frame looks as in its pictures on a phone's side`() = pictures.assertUnchanged("on-its-side")

    @Test
    fun `the frame looks as in its pictures in a wide window`() = pictures.assertUnchanged("wide")

    @Test
    fun `there is a picture of each and of nothing else, and together they weigh less than 2 MB`() =
        pictures.assertComplete(heaviest = 2_000_000)
}
