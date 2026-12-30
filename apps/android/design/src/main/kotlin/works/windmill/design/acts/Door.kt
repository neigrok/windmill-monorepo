package works.windmill.design.acts

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

// What goes on behind a door: nothing, something that still works, or something that has come and was not seen yet. Its words
// say which, and TalkBack reads them as they change.
enum class DoorState { Resting, Working, Waiting }

// The wide way at the foot into something larger, a chat or a search. It invites, so its words are quiet and stand at the
// start, as those of an empty field do.
@Composable
fun DoorButton(
    words: String,
    @DrawableRes symbol: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    state: DoorState = DoorState.Resting,
) {
    val ink = if (state == DoorState.Waiting) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant

    androidx.compose.material3.Button(
        onClick = onClick,
        shapes = ButtonDefaults.shapesFor(ButtonSize.Large.height),
        modifier = modifier.heightIn(min = ButtonSize.Large.height).told(state),
        colors = ButtonDefaults.buttonColors(MaterialTheme.colorScheme.secondaryContainer, ink),
        elevation = null,
        contentPadding = PaddingValues(horizontal = Space.group, vertical = 16.dp),
    ) {
        DoorSymbol(symbol, state)
        Spacer(Modifier.width(Space.close))
        Text(
            words,
            Modifier.weight(1f),
            overflow = TextOverflow.Ellipsis,
            maxLines = if (largeText) 2 else 1,
            style = MaterialTheme.typography.bodyLarge,
        )
    }
}

// The same way where a wide button is another's. TalkBack alone reads its words.
@Composable
fun RoundDoor(words: String, @DrawableRes symbol: Int, onClick: () -> Unit, state: DoorState = DoorState.Resting) {
    val ink = MaterialTheme.colorScheme.onSurface

    FilledIconButton(
        onClick = onClick,
        shapes = IconButtonDefaults.shapes(),
        modifier = Modifier.size(IconButtonStyle.Neutral.size).told(state).semantics { contentDescription = words },
        colors = IconButtonDefaults.filledIconButtonColors(MaterialTheme.colorScheme.secondaryContainer, ink),
    ) { DoorSymbol(symbol, state) }
}

@Composable
private fun DoorSymbol(@DrawableRes symbol: Int, state: DoorState) {
    val accent = MaterialTheme.colorScheme.primary

    when (state) {
        DoorState.Resting -> Icon(painterResource(symbol), contentDescription = null)
        DoorState.Working -> Progress(ProgressSize.Line, colour = accent)
        DoorState.Waiting -> Icon(painterResource(symbol), contentDescription = null, tint = accent)
    }
}

private fun Modifier.told(state: DoorState) = when (state) {
    DoorState.Resting -> this
    DoorState.Working, DoorState.Waiting -> semantics { liveRegion = LiveRegionMode.Polite }
}
