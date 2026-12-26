package works.windmill.design.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf

// Whose colours a page wears: a room's, or those of the shell around the rooms.
enum class Palette { Shell, Roadmap, Journal, Gym }

private val LocalDark = staticCompositionLocalOf<Boolean?> { null }
private val LocalOwnColours = staticCompositionLocalOf<OwnColours> { error("no WindmillTheme stands around this") }

// All that a part does not have to say, since its theme says it: colours, type, corners and how things move. A theme
// within another is as dark as that one, so only the outermost has to be told.
@Composable
fun WindmillTheme(
    palette: Palette,
    dark: Boolean = WindmillTheme.dark,
    content: @Composable () -> Unit,
) {
    CompositionLocalProvider(LocalDark provides dark, LocalOwnColours provides ownColours(dark)) {
        MaterialTheme(
            colorScheme = colourScheme(palette, dark),
            typography = WindmillType,
            shapes = WindmillShapes,
            motionScheme = MotionScheme.standard(),
            content = content,
        )
    }
}

object WindmillTheme {
    val dark: Boolean
        @Composable @ReadOnlyComposable get() = LocalDark.current ?: isSystemInDarkTheme()

    val own: OwnColours
        @Composable @ReadOnlyComposable get() = LocalOwnColours.current
}
