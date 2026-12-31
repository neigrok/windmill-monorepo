package works.windmill.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.remember
import androidx.compose.runtime.retain.RetainedValuesStoreRegistry
import androidx.compose.runtime.retain.retainRetainedValuesStoreRegistry
import androidx.compose.runtime.saveable.SaveableStateHolder
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import works.windmill.shell.Room

// Gym and Roadmap as they were left: what was open and typed there, which Android keeps for an app it has ended as well, and
// what their pages had read, so that a room is whole at the first look. The journal saves each word by itself, and opens at
// tonight.
@Stable
class RoomsAsLeft(private val open: SaveableStateHolder, private val read: RetainedValuesStoreRegistry) {
    @Composable
    fun Standing(room: Room, content: @Composable () -> Unit) {
        when (room) {
            Room.Journal -> content()
            Room.Gym, Room.Roadmap -> open.SaveableStateProvider(room.name) { read.LocalRetainedValuesStoreProvider(room.name, content) }
        }
    }

    // Whoever comes next finds nothing of the one who has left, nor what stood in a room that nobody has gone back to.
    fun forget() {
        for (room in Room.entries) {
            open.removeState(room.name)
            read.clearChild(room.name)
        }
    }
}

@Composable
fun rememberRoomsAsLeft(): RoomsAsLeft {
    val open = rememberSaveableStateHolder()
    val read = retainRetainedValuesStoreRegistry()

    return remember(open, read) { RoomsAsLeft(open, read) }
}
