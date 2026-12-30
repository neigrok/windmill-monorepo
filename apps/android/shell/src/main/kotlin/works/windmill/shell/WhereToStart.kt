package works.windmill.shell

import androidx.annotation.DrawableRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.BiasAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import works.windmill.design.acts.Button
import works.windmill.design.bars.Foot
import works.windmill.design.bars.fade
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.design.theme.scaled
import works.windmill.design.theme.widest

// A room as this page shows it. `cut` says what a low window takes off its tall picture, so that heads and hands stay
// in: -1 takes all of it from the foot, 1 all of it from the top.
private enum class Opening(val room: Room, val scene: Scene, @DrawableRes val tall: Int, val cut: Float) {
    Roadmap(Room.Roadmap, Scene.Dusk, R.drawable.dusk_window, 0.4f),
    Journal(Room.Journal, Scene.DeepNight, R.drawable.deep_night_window, -0.1f),
    Gym(Room.Gym, Scene.Dawn, R.drawable.dawn_window, 0f),
}

private enum class Place { Head, Rooms, Note, SignIn }

// The rooms as three windows, or as rows where a window has no room for its name or its picture. There is a way to sign
// in once the app has one, and a note for a person who kept work here as they signed out.
@Composable
fun WhereToStart(onRoom: (Room) -> Unit, onSignIn: (() -> Unit)? = null, keptWork: Boolean = false) {
    val names = Opening.entries.map { stringResource(it.room.title) }
    val widestName = widest(names, MaterialTheme.typography.titleMedium)
    val leastName = if (LocalDensity.current.fontScale > 1f) 1f else 0.8f
    val large = largeText

    SubcomposeLayout(
        Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface).safeDrawingPadding(),
    ) { constraints ->
        val free = Constraints(maxWidth = constraints.maxWidth)
        val head = subcompose(Place.Head) { Head(TextAlign.Center) }.single().measure(free)
        val note = subcompose(Place.Note) {
            if (keptWork) KeptWork(Modifier.padding(horizontal = Space.group))
        }.map { it.measure(free) }
        val signIn = subcompose(Place.SignIn) {
            if (onSignIn != null) Foot { Button(stringResource(R.string.sign_in), onSignIn, Modifier.fillMaxWidth()) }
        }.map { it.measure(free) }

        val overSignIn = (constraints.maxHeight - signIn.sumOf { it.height }).coerceAtLeast(0)
        val overNote = overSignIn - note.sumOf { it.height }
        val shape = WindowsShape(
            width = constraints.maxWidth.toDp(),
            height = overNote.toDp(),
            head = head.height.toDp(),
            widestName = widestName,
            leastName = leastName,
        )
        val asWindows = shape.fits && !large

        val rooms = subcompose(Place.Rooms) { if (asWindows) Windows(shape, onRoom) else Rows(onRoom, keptWork) }
            .single()
            .measure(if (asWindows) free else Constraints.fixed(constraints.maxWidth, overSignIn))
        val above = shape.above.roundToPx()

        layout(constraints.maxWidth, constraints.maxHeight) {
            if (asWindows) {
                head.place(0, above)
                rooms.place(0, above + head.height + WindowsShape.UnderWords.roundToPx())
                note.forEach { it.place(0, overNote) }
            } else {
                rooms.place(0, 0)
            }
            signIn.forEach { it.place(0, overSignIn) }
        }
    }
}

// Three windows beside each other, as tall as their pictures would be whole. A low window of the phone takes from their
// height, down to three times their width: past that they no longer look like windows. A long name makes all three a
// little smaller, though not for a person who asked for larger text.
internal class WindowsShape(width: Dp, height: Dp, head: Dp, widestName: Dp, leastName: Float) {
    private val wide = width >= 600.dp
    val between = if (wide) Space.side else 6.dp
    val window = if (wide) 125.dp else (width - Space.line * 2 - between * 2) / 3
    val nameScale = minOf(1f, (window - RimWidth * 2 - Space.hair * 2) / widestName)

    private val whole = (window - RimWidth * 2) * 3.9f + NameLine + RimWidth * 2
    private val left = height - head - UnderWords - Space.side * 2
    val tall = minOf(whole, left)
    val above = Space.side + (left - tall) * 0.4f

    val fits = tall >= window * 3 && nameScale >= leastName

    companion object {
        val UnderWords = 28.dp
        val NameLine = 46.dp
    }
}

@Composable
private fun Windows(shape: WindowsShape, onRoom: (Room) -> Unit) {
    Row(
        Modifier.fillMaxWidth().wrapContentWidth(),
        horizontalArrangement = Arrangement.spacedBy(shape.between),
    ) {
        Opening.entries.forEach { RoomWindow(it, shape, onClick = { onRoom(it.room) }) }
    }
}

// Round above as a church window is, and the lead goes around the glass and the name alike.
@Composable
private fun RoomWindow(opening: Opening, shape: WindowsShape, onClick: () -> Unit) {
    val round = shape.window / 2

    Surface(
        onClick = onClick,
        modifier = Modifier.width(shape.window).height(shape.tall),
        shape = RoundedCornerShape(topStart = round, topEnd = round, bottomEnd = 14.dp, bottomStart = 14.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        border = BorderStroke(RimWidth, rim),
    ) {
        Column {
            Image(
                painterResource(opening.tall),
                contentDescription = null,
                Modifier.weight(1f).fillMaxWidth(),
                alignment = BiasAlignment(0f, opening.cut),
                contentScale = ContentScale.Crop,
            )
            Box(Modifier.fillMaxWidth().height(RimWidth).background(rim))
            Box(Modifier.fillMaxWidth().height(WindowsShape.NameLine), Alignment.Center) {
                Text(
                    stringResource(opening.room.title),
                    color = MaterialTheme.colorScheme.onSurface,
                    softWrap = false,
                    style = MaterialTheme.typography.titleMedium.scaled(shape.nameScale),
                )
            }
        }
    }
}

// What the page says, over the windows or at the head of the rows.
@Composable
private fun Head(align: TextAlign) {
    val centred = align == TextAlign.Center

    Column(
        Modifier.fillMaxWidth().padding(
            start = if (centred) Space.group else Space.close,
            end = if (centred) Space.group else Space.close,
            bottom = if (centred) 0.dp else Space.close,
        ),
        verticalArrangement = Arrangement.spacedBy(if (centred) Space.hair else Space.close),
        horizontalAlignment = if (centred) Alignment.CenterHorizontally else Alignment.Start,
    ) {
        OpeningTitle(stringResource(R.string.where_to_start), align)
        OpeningWords(stringResource(R.string.where_to_start_words), align)
    }
}

@Composable
private fun Rows(onRoom: (Room) -> Unit, keptWork: Boolean) {
    val list = rememberLazyListState()

    LazyColumn(
        Modifier.fillMaxSize().wrapContentWidth().widthIn(max = ColumnWidth).fillMaxWidth().fade(list),
        state = list,
        contentPadding = PaddingValues(Space.side),
        verticalArrangement = Arrangement.spacedBy(Space.line),
    ) {
        item { Head(TextAlign.Start) }
        items(Opening.entries) { RoomRow(it, onClick = { onRoom(it.room) }) }
        if (keptWork) item { KeptWork(Modifier.padding(horizontal = Space.close)) }
    }
}

@Composable
private fun RoomRow(opening: Opening, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Row(
            Modifier.padding(Space.line),
            horizontalArrangement = Arrangement.spacedBy(Space.side),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Roundel(opening.scene, 72.dp, told = false)
            Text(
                stringResource(opening.room.title),
                color = MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.titleLargeEmphasized,
            )
        }
    }
}

// What becomes of the work that a person kept on this phone as they signed out.
@Composable
private fun KeptWork(modifier: Modifier) {
    Text(
        stringResource(R.string.kept_changes),
        modifier.fillMaxWidth().padding(vertical = Space.line),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium.copy(lineBreak = LineBreak.Heading),
        textAlign = TextAlign.Center,
    )
}
