package works.windmill.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.shell.Appearance
import works.windmill.shell.Room

// Where the phone keeps what the app remembers of itself.
interface Memory {
    suspend fun read(): Opening

    suspend fun keepIntroductionSeen()

    suspend fun keepAppearance(appearance: Appearance)

    suspend fun keepLastRoom(room: Room)
}

// The page the app begins with when Android kept none of it, and how light it is.
data class Opening(val page: Page, val appearance: Appearance)

// What the app remembers of itself, whoever is signed in. What a person chooses is so at once, and kept after that.
class Remembered(private val memory: Memory, private val scope: CoroutineScope) {
    // Where the app begins if it is opened now, and none until that is read. It may be opened again without being ended.
    var firstPage by mutableStateOf<Page?>(null)
        private set

    var appearance by mutableStateOf(Appearance.System)
        private set

    fun read() {
        scope.launch {
            val opening = memory.read()
            appearance = opening.appearance
            firstPage = opening.page
        }
    }

    fun choose(appearance: Appearance) {
        this.appearance = appearance
        scope.launch { memory.keepAppearance(appearance) }
    }

    fun introductionSeen() {
        firstPage = Page.WhereToStart
        scope.launch { memory.keepIntroductionSeen() }
    }

    // The library has forgotten the room of whoever signed out.
    fun left() {
        firstPage = Page.WhereToStart
    }

    fun entered(room: Room) {
        firstPage = Page.InRoom(room)
        scope.launch { memory.keepLastRoom(room) }
    }
}
