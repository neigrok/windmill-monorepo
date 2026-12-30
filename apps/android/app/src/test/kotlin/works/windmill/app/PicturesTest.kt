package works.windmill.app

import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onRoot
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsCompat.Type
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.gym.GymRoom
import works.windmill.gym.R as Gym
import works.windmill.journal.JournalRoom
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.pictures.press
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.kept.Hue
import works.windmill.shell.R as Shell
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
            frame("wide", Phone(840, 900)) +
            Picture(
                "chosen",
                "you-dark-on-a-light-phone",
                Phone(412, 915),
                lead = {
                    openChoices()
                    press(hasText(words(Shell.string.dark)))
                },
            ) { You() } +
            Picture(
                "three-buttons",
                "you",
                Phone(360, 320, language = "ru", textScale = 2f),
                lead = { putThreeButtonsAtTheFoot() },
            ) { You() } +
            graph("day", Phone(412, 915)) +
            graph("text-200", Phone(412, 915, textScale = 2f)),
    )

    // The one page of a room that is drawn by the library's own numbers.
    private fun graph(name: String, phone: Phone) = Picture(
        "graph",
        name,
        phone,
        lead = { press(hasContentDescription("Graph")) },
    ) {
        val sail = remember {
            plantedRoadmap(
                "Learn to sail",
                listOf(
                    PlantedStep("Choose a sailing course", after = null, Hue.Terracotta, isDone = true),
                    PlantedStep("Name the boat parts", "Choose a sailing course", Hue.Sky, isDone = true),
                    PlantedStep("Rig the boat", "Name the boat parts", Hue.Terracotta, isDone = true),
                    PlantedStep("Read the wind before you leave the dock", "Rig the boat", Hue.Sky),
                    PlantedStep("Sail a triangle", "Read the wind before you leave the dock", Hue.Olive),
                    PlantedStep("Sail solo", "Sail a triangle", Hue.Gold),
                    PlantedStep("Dock under sail", "Read the wind before you leave the dock", Hue.Olive),
                    PlantedStep("Tie a bowline", "Name the boat parts", Hue.Olive),
                    PlantedStep("Fit a life jacket", "Choose a sailing course", Hue.Brick),
                    PlantedStep("Swim fifty metres in clothes", "Fit a life jacket", Hue.Plum),
                    PlantedStep("Learn who gives way", "Choose a sailing course", Hue.Sky),
                ),
            )
        }
        Windmill(Pages(Page.InRoom(Room.Roadmap)), remembersNothing(), journal = { }, gym = { }, roadmap = { RoadmapRoom(it, sail) })
    }

    private fun frame(folder: String, phone: Phone): List<Picture> {
        val menus = Room.entries.map { room ->
            Picture(
                folder,
                "menu-${room.name.lowercase()}",
                phone,
                sameEverywhere = false,
                lead = { press(hasContentDescription(words(room.title))) },
            ) {
                Windmill(Pages(Page.InRoom(room)), remembersNothing(), journal = { JournalRoom(it) }, gym = { GymRoom(it) }, roadmap = { RoadmapRoom(it) })
            }
        }
        val log = Picture(folder, "gym-the-log", phone, lead = { press(hasText(words(Gym.string.the_log))) }) {
            Windmill(Pages(Page.InRoom(Room.Gym)), remembersNothing(), journal = { JournalRoom(it) }, gym = { GymRoom(it) }, roadmap = { RoadmapRoom(it) })
        }
        val you = Picture(folder, "you", phone, sameEverywhere = false, lead = { openChoices() }) { You() }

        return menus + log + you
    }

    @Composable
    private fun You() = Windmill(Pages(Page.InRoom(Room.Journal)).apply { open(Page.You) }, remembersNothing(), journal = { JournalRoom(it) }, gym = { GymRoom(it) }, roadmap = { RoadmapRoom(it) })

    private fun ComposeUiTest.putThreeButtonsAtTheFoot() {
        val page = (onRoot().fetchSemanticsNode().root as ViewRootForTest).view
        val buttons = Insets.of(0, 0, 0, 48)
        val insets = WindowInsetsCompat.Builder()
            .setInsets(Type.navigationBars(), buttons)
            .setInsets(Type.tappableElement(), buttons)
            .build()

        runOnUiThread { ViewCompat.dispatchApplyWindowInsets(page, insets) }
    }

    private fun ComposeUiTest.openChoices() = press(hasText(words(Shell.string.appearance)))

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
    fun `the app is dark on a light phone once a person has chosen so`() = pictures.assertUnchanged("chosen")

    @Test
    fun `what scrolls under a phone's three buttons shows there a little`() = pictures.assertUnchanged("three-buttons")

    @Test
    fun `the Graph is drawn from the library's own seats and names`() = pictures.assertUnchanged("graph")

    @Test
    fun `there is a picture of each and of nothing else, and together they weigh less than 560 KB`() =
        pictures.assertComplete(heaviest = 560_000)
}
