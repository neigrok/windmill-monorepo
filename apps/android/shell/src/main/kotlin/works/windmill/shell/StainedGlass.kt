package works.windmill.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

// The pictures of stained glass, alike by day and by night. A round one is cut from a square, and TalkBack says what it
// shows. A tall one is the same scene as a window over the room's name, which says enough.
internal enum class Scene(@DrawableRes val round: Int, @StringRes val shows: Int) {
    GoldenHour(R.drawable.golden_hour, R.string.golden_hour),
    Dusk(R.drawable.dusk, R.string.dusk),
    DeepNight(R.drawable.deep_night, R.string.deep_night),
    Dawn(R.drawable.dawn, R.string.dawn),
}

internal val RimWidth = 3.dp

// The lead around the glass: dark by day, and by night a step lighter than the page.
internal val rim: Color
    @Composable get() = with(MaterialTheme.colorScheme) { if (night) surfaceContainerHigh else onSurface }

// Whether the page is dark. The mark has a hub and a door of its own for each light.
internal val night: Boolean
    @Composable get() = MaterialTheme.colorScheme.surface.luminance() < 0.5f

@Composable
internal fun Roundel(scene: Scene, size: Dp, modifier: Modifier = Modifier, told: Boolean = true) {
    Image(
        painterResource(scene.round),
        contentDescription = if (told) stringResource(scene.shows) else null,
        modifier = modifier.size(size).clip(CircleShape).border(RimWidth, rim, CircleShape),
    )
}
