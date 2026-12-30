package works.windmill.design.theme

import androidx.compose.material3.ColorScheme
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

// What Figma's collection "Android · Rooms" holds for one room in one light, by its names.
internal class RoomColours(
    val surface: Color,
    val surfaceContainerLowest: Color,
    val surfaceContainerLow: Color,
    val surfaceContainer: Color,
    val surfaceContainerHigh: Color,
    val secondaryContainer: Color,
    val onSurface: Color,
    val onSurfaceVariant: Color,
    val outline: Color,
    val outlineVariant: Color,
    val primary: Color,
    val onPrimary: Color,
    val primaryContainer: Color,
    val scrim: Color,
    val inverseSurface: Color,
    val inverseOnSurface: Color,
    val inversePrimary: Color,
)

// What "Android · Material" adds to them, the same in every room.
internal class SharedColours(val error: Color, val onError: Color, val own: OwnColours)

// The colours that Material has no role for, Figma's group "windmill".
@Immutable
class OwnColours(val done: Color, val record: Color, val alarm: Color)

internal fun ownColours(dark: Boolean): OwnColours = sharedColours(dark).own

// Material has 48 roles and Figma names 19 of them. A stock control may wear any, so each of the others is one of ours.
internal fun colourScheme(palette: Palette, dark: Boolean): ColorScheme {
    val colours = roomColours(palette, dark)
    val shared = sharedColours(dark)

    return ColorScheme(
        surface = colours.surface,
        surfaceContainerLowest = colours.surfaceContainerLowest,
        surfaceContainerLow = colours.surfaceContainerLow,
        surfaceContainer = colours.surfaceContainer,
        surfaceContainerHigh = colours.surfaceContainerHigh,
        secondaryContainer = colours.secondaryContainer,
        onSurface = colours.onSurface,
        onSurfaceVariant = colours.onSurfaceVariant,
        outline = colours.outline,
        outlineVariant = colours.outlineVariant,
        primary = colours.primary,
        onPrimary = colours.onPrimary,
        primaryContainer = colours.primaryContainer,
        scrim = colours.scrim,
        inverseSurface = colours.inverseSurface,
        inverseOnSurface = colours.inverseOnSurface,
        inversePrimary = colours.inversePrimary,
        error = shared.error,
        onError = shared.onError,

        // The page, by its older name.
        background = colours.surface,
        onBackground = colours.onSurface,

        // The page has no lighter and no darker self, and height never tints it.
        surfaceBright = colours.surface,
        surfaceDim = colours.surface,
        surfaceTint = colours.surface,

        // The one neutral fill, under its other names.
        surfaceContainerHighest = colours.secondaryContainer,
        surfaceVariant = colours.secondaryContainer,
        secondaryFixed = colours.secondaryContainer,
        secondaryFixedDim = colours.secondaryContainer,

        // Words on a fill are ink, whichever fill it is.
        onSecondaryContainer = colours.onSurface,
        onSecondaryFixed = colours.onSurface,
        onPrimaryContainer = colours.onSurface,
        onTertiaryContainer = colours.onSurface,

        // A second colour would be a second voice, so it is quiet ink.
        secondary = colours.onSurfaceVariant,
        onSecondary = colours.surface,
        onSecondaryFixedVariant = colours.onSurfaceVariant,

        // A room has one accent, so a third colour is that accent too.
        tertiary = colours.primary,
        onTertiary = colours.onPrimary,
        tertiaryContainer = colours.primaryContainer,

        // The accent that stays as it is by day and by night: ours, which has its own of each.
        primaryFixed = colours.primary,
        primaryFixedDim = colours.primary,
        onPrimaryFixed = colours.onPrimary,
        onPrimaryFixedVariant = colours.onPrimary,
        tertiaryFixed = colours.primary,
        tertiaryFixedDim = colours.primary,
        onTertiaryFixed = colours.onPrimary,
        onTertiaryFixedVariant = colours.onPrimary,

        // The one red is a word or a filled button, never a ground.
        errorContainer = colours.surfaceContainerLow,
        onErrorContainer = shared.error,
    )
}
