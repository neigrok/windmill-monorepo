package works.windmill.app

import androidx.compose.runtime.Composable
import works.windmill.design.pages.PageStack
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.GymRoom
import works.windmill.journal.JournalRoom
import works.windmill.roadmap.RoadmapRoom
import works.windmill.shell.Introduction
import works.windmill.shell.Room
import works.windmill.shell.RoomMenu
import works.windmill.shell.WhereToStart
import works.windmill.shell.YouPage

// The whole app on the screen: each page in its own colours, and the ways from one to another.
@Composable
fun Windmill(pages: Pages) {
    WindmillTheme(Palette.Shell) {
        PageStack(pages.all, onBack = pages::back) { page ->
            when (page) {
                Page.Introduction -> Introduction(onDone = { pages.replaceAll(Page.WhereToStart) })
                Page.WhereToStart -> WhereToStart(onRoom = { pages.replaceAll(Page.InRoom(it)) })
                is Page.InRoom -> WindmillTheme(page.room.palette) { InRoom(page.room, pages) }
                Page.You -> YouPage(onBack = pages::back)
            }
        }
    }
}

@Composable
private fun InRoom(room: Room, pages: Pages) {
    val menu = @Composable {
        RoomMenu(room, onRoom = { pages.replaceAll(Page.InRoom(it)) }, onYou = { pages.open(Page.You) })
    }

    when (room) {
        Room.Journal -> JournalRoom(menu)
        Room.Gym -> GymRoom(menu)
        Room.Roadmap -> RoadmapRoom(menu)
    }
}
