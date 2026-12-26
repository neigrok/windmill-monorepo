package works.windmill.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.theme.Palette

// The rooms, in the order of their menu.
enum class Room(@StringRes val title: Int, @DrawableRes val symbol: Int, val palette: Palette) {
    Journal(R.string.journal, Design.drawable.book_2, Palette.Journal),
    Gym(R.string.gym, Design.drawable.exercise, Palette.Gym),
    Roadmap(R.string.roadmap, Design.drawable.map, Palette.Roadmap),
}

// The symbol of the room a person is in, at the head of its bar. It opens the way to the others and to You, in a menu
// that is as wide from every room.
@Composable
fun RoomMenu(room: Room, onRoom: (Room) -> Unit, onYou: () -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }

    Box {
        IconButton(room.symbol, stringResource(room.title), { open = true })

        Menu(open, onDismiss = { open = false }, Modifier.widthIn(min = 208.dp)) {
            for (choice in Room.entries) {
                MenuChoice(
                    stringResource(choice.title),
                    chosen = choice == room,
                    onClick = {
                        open = false
                        onRoom(choice)
                    },
                    symbol = choice.symbol,
                )
            }

            MenuDivider()

            MenuItem(
                stringResource(R.string.you),
                onClick = {
                    open = false
                    onYou()
                },
                symbol = Design.drawable.account_circle,
            )
        }
    }
}
