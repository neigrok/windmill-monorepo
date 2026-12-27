package works.windmill.app

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import works.windmill.shell.Appearance
import works.windmill.shell.Room

// A memory of nothing but what it was given and what it was told.
class HeldMemory(private val opening: Opening) : Memory {
    val kept = mutableListOf<Any>()

    override suspend fun read() = opening

    override suspend fun keepIntroductionSeen() {
        kept += "introduction"
    }

    override suspend fun keepAppearance(appearance: Appearance) {
        kept += appearance
    }

    override suspend fun keepLastRoom(room: Room) {
        kept += room
    }
}

// For a page drawn by itself, over nothing that is kept.
fun remembersNothing() =
    Remembered(HeldMemory(Opening(Page.Introduction, Appearance.System)), CoroutineScope(Dispatchers.Unconfined))

@OptIn(ExperimentalCoroutinesApi::class)
class RememberedTest {
    @Test
    fun `the app has no first page until what it remembers is read, and what is chosen then is kept`() = runTest {
        val memory = HeldMemory(Opening(Page.InRoom(Room.Gym), Appearance.Dark))
        val remembered = Remembered(memory, backgroundScope)
        remembered.read()
        assertNull(remembered.firstPage)

        runCurrent()
        assertEquals(Page.InRoom(Room.Gym), remembered.firstPage)
        assertEquals(Appearance.Dark, remembered.appearance)

        remembered.choose(Appearance.Light)
        remembered.entered(Room.Journal)
        assertEquals(Appearance.Light, remembered.appearance)
        assertEquals(Page.InRoom(Room.Journal), remembered.firstPage)
        runCurrent()
        assertEquals(listOf(Appearance.Light, Room.Journal), memory.kept)
    }
}
