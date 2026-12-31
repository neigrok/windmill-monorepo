package works.windmill.shell

import androidx.annotation.PluralsRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.core.SignInDoor
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space

// One room as it comes back from the account: how many of how many are here.
data class RoomBack(val room: Room, val landed: Int, val total: Int, val isWhole: Boolean)

// A new phone gets what its person has in their account, whom a `door` let in where that is known. It leads to `opening` by
// itself, so there is nothing to tap.
@Composable
fun BringingBack(opening: Room, rooms: List<RoomBack>, door: SignInDoor?) {
    BoxWithConstraints(
        Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface).safeDrawingPadding(),
        Alignment.TopCenter,
    ) {
        LazyColumn(
            Modifier.widthIn(max = ColumnWidth).fillMaxHeight(),
            contentPadding = PaddingValues(Space.side, top = maxOf(40.dp, maxHeight * 0.26f), Space.side, Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            item { Head(stringResource(opening.title), door) }
            itemsIndexed(rooms) { at, room -> BackRow(room, RowPlace.at(at, rooms.size)) }
        }
    }
}

@Composable
private fun Head(opening: String, door: SignInDoor?) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val type = MaterialTheme.typography
    val signedIn = when (door) {
        SignInDoor.EMAIL -> R.string.signed_in_with_email
        SignInDoor.GOOGLE -> R.string.signed_in_with_google
        SignInDoor.APPLE -> R.string.signed_in_with_apple
        // The key that came along from the last phone let them in, and they chose no way.
        SignInDoor.RESTORE_KEY, null -> null
    }

    Column(
        Modifier.padding(start = Space.close, end = Space.close, bottom = Space.side).semantics(mergeDescendants = true) { heading() },
        verticalArrangement = Arrangement.spacedBy(Space.close),
    ) {
        if (signedIn != null) Text(stringResource(signedIn), color = quiet, style = type.labelMedium)
        Text(stringResource(R.string.bringing_it_back), color = MaterialTheme.colorScheme.onSurface, style = type.headlineMediumEmphasized)
        Text(stringResource(R.string.opening_once_ready, opening), color = quiet, style = type.bodyLarge)
    }
}

@Composable
private fun BackRow(back: RoomBack, place: RowPlace) {
    val counted = when (back.room) {
        Room.Journal -> back.counted(R.plurals.pages_back)
        Room.Gym -> back.counted(R.plurals.workouts_back)
        // No service counts roadmaps.
        Room.Roadmap -> null
    }

    ListRow(
        RowWords(stringResource(back.room.title), meta = counted),
        Modifier.semantics(mergeDescendants = true) { },
        place = place,
        lead = { Icon(painterResource(back.room.symbol), contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant) },
        trail = if (back.isWhole) null else ({ Progress(ProgressSize.SmallLine) }),
    )
}

@Composable
private fun RoomBack.counted(@PluralsRes sentence: Int): String =
    pluralStringResource(sentence, total, landed.toString(), total.toString())
