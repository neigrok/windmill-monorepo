package works.windmill.app

import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import works.windmill.shell.Room

// Whatever can stand on the screen. Its names are what Android keeps for an app it has ended.
@Serializable
sealed interface Page {
    @Serializable
    @SerialName("room")
    data class InRoom(val room: Room) : Page

    @Serializable
    @SerialName("you")
    data object You : Page
}

// The pages one on another. At the foot there is always a room, and Back from it leaves the app.
@Stable
class Pages private constructor(private val stack: SnapshotStateList<Page>) {
    constructor(room: Room) : this(mutableStateListOf(Page.InRoom(room)))

    val all: List<Page>
        get() = stack

    // A second tap, while the first is still on its way, asks for what is there already.
    fun open(page: Page) {
        if (stack.last() != page) stack += page
    }

    fun enter(room: Room) {
        if (all == listOf(Page.InRoom(room))) return

        stack.clear()
        stack += Page.InRoom(room)
    }

    fun back() {
        if (stack.size > 1) stack.removeAt(stack.lastIndex)
    }

    companion object {
        private val written = ListSerializer(Page.serializer())

        // What an older version of the app has kept may name a page that is gone. Then nothing is kept.
        val Saver = Saver<Pages, SavedState>(
            save = { pages -> encodeToSavedState(written, pages.all.toList()) },
            restore = { kept ->
                try {
                    val pages = decodeFromSavedState(written, kept)
                    Pages(mutableStateListOf(*pages.toTypedArray()))
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )
    }
}
