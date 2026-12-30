package works.windmill.roadmap.graph

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.colour
import works.windmill.roadmap.kept.Hue

// A step that waits is drawn in a quiet shade of its kind, Figma's "kind-locked".
@Immutable
internal data class LockedColours(val fill: Color, val ring: Color, val dot: Color)

// All that a map is drawn in, by day or by night. A kind stands in it by its place among the hues.
@Immutable
internal data class MapColours(
    val page: Color,
    val ink: Color,
    val quietInk: Color,
    val accent: Color,
    // The ground of a step that a proposal adds, and what lies over one that it removes.
    val softAccent: Color,
    val veil: Color,
    val link: Color,
    val litLink: Color,
    val kinds: List<Color>,
    val locked: List<LockedColours>,
)

@Composable
internal fun mapColours(): MapColours {
    val scheme = MaterialTheme.colorScheme
    val dark = WindmillTheme.dark
    val kinds = Hue.entries.map { it.colour }

    return remember(scheme, dark) {
        MapColours(
            page = scheme.surface,
            ink = scheme.onSurface,
            quietInk = scheme.onSurfaceVariant,
            accent = scheme.primary,
            softAccent = scheme.primaryContainer.compositeOver(scheme.surface),
            veil = scheme.surface.copy(alpha = 0.6f),
            link = if (dark) Color(0xFF5F5E5C) else Color(0xFF9E8C6B),
            litLink = if (dark) Color(0xFFAAA8A2) else Color(0xFF845230),
            kinds = kinds,
            locked = Hue.entries.map { locked(it, dark) },
        )
    }
}

private fun locked(hue: Hue, dark: Boolean): LockedColours = when (hue) {
    Hue.Terracotta ->
        if (dark) LockedColours(Color(0xFF3F2A1D), Color(0xFF825237), Color(0xFF74462C))
        else LockedColours(Color(0xFFECD7C6), Color(0xFFC47D58), Color(0xFFD7AA8E))
    Hue.Olive ->
        if (dark) LockedColours(Color(0xFF31311D), Color(0xFF5B6234), Color(0xFF51572D))
        else LockedColours(Color(0xFFDEDEC6), Color(0xFF869450), Color(0xFFB5BB8F))
    Hue.Gold ->
        if (dark) LockedColours(Color(0xFF413318), Color(0xFF745B23), Color(0xFF785D22))
        else LockedColours(Color(0xFFEDE0C2), Color(0xFFAE8839), Color(0xFFDCC184))
    Hue.Brick ->
        if (dark) LockedColours(Color(0xFF3B231A), Color(0xFF8C4C3A), Color(0xFF693525))
        else LockedColours(Color(0xFFE7D0C3), Color(0xFFBF7E6A), Color(0xFFCC9987))
    Hue.Sky ->
        if (dark) LockedColours(Color(0xFF2B2F2F), Color(0xFF4B6169), Color(0xFF41535A))
        else LockedColours(Color(0xFFD7DCD8), Color(0xFF73939F), Color(0xFFA4B7BB))
    Hue.Plum ->
        if (dark) LockedColours(Color(0xFF35232B), Color(0xFF7B4F74), Color(0xFF5A3650))
        else LockedColours(Color(0xFFE1D0D4), Color(0xFFAD80A2), Color(0xFFBE9AB2))
}
