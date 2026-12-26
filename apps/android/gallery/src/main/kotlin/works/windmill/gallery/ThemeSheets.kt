package works.windmill.gallery

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.unit.sp
import works.windmill.design.theme.Palette
import works.windmill.design.theme.Space
import works.windmill.design.theme.WindmillTheme
import works.windmill.design.theme.lead

internal val themeSheets = listOf(
    Sheet("Colours") { InColumn { Colours() } },
    Sheet("Type") { InColumn { Type() } },
)

// A row for each colour and a column for each room, with the words that stand on it.
@Composable
private fun Colours() {
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f

    Row(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
        for (palette in Palette.entries) {
            WindmillTheme(palette, dark) {
                Column(Modifier.weight(1f), Arrangement.spacedBy(Space.hair)) { Swatches(palette.name) }
            }
        }
    }
}

@Composable
private fun Swatches(name: String) {
    val scheme = MaterialTheme.colorScheme
    val own = WindmillTheme.own
    val ink = scheme.onSurface

    Swatch(name, scheme.surface, ink)
    Swatch("Quiet", scheme.surface, scheme.onSurfaceVariant)
    Swatch("Lowest", scheme.surfaceContainerLowest, ink)
    Swatch("Low", scheme.surfaceContainerLow, ink)
    Swatch("Card", scheme.surfaceContainer, ink)
    Swatch("High", scheme.surfaceContainerHigh, ink)
    Swatch("Neutral", scheme.secondaryContainer, ink)
    Swatch("Outline", scheme.outline, scheme.surface)
    Swatch("Variant", scheme.outlineVariant, ink)
    Swatch("Accent", scheme.primary, scheme.onPrimary)
    Swatch("Tint", scheme.primaryContainer, ink)
    Swatch("Inverse", scheme.inverseSurface, scheme.inverseOnSurface)
    Swatch("Inverse", scheme.inverseSurface, scheme.inversePrimary)
    Swatch("Error", scheme.error, scheme.onError)
    Swatch("Done", own.done, scheme.surface)
    Swatch("Record", own.record, scheme.surface)
    Swatch("Alarm", own.alarm, scheme.surface)
}

@Composable
private fun Swatch(name: String, ground: Color, words: Color) {
    val style = MaterialTheme.typography.bodySmall

    Box(Modifier.fillMaxWidth().background(ground, MaterialTheme.shapes.small).padding(Space.close)) {
        Text(name, color = words, autoSize = TextAutoSize.StepBased(6.sp, style.fontSize), maxLines = 1, style = style)
    }
}

@Composable
private fun Type() {
    val type = MaterialTheme.typography
    val ink = MaterialTheme.colorScheme.onSurface

    Text("82.5", color = ink, style = type.displayLarge)
    Text("Where to start?", color = ink, style = type.displaySmall)
    Text("One place for what you grow at.", color = ink, style = type.lead)
    Text("Read the wind", color = ink, style = type.headlineLarge)
    Text("Up next", color = ink, style = type.titleLargeEmphasized)
    Text("Learn to sail", color = ink, style = type.titleLarge)
    Text("Leave the dock", color = ink, style = type.titleMedium)
    Text("Long day. The walk home was worth it.", color = ink, style = type.bodyLarge)
    Text("Unlocks Leave the dock", color = ink, style = type.bodyMedium)
    Text("Set Aside", color = ink, style = type.labelLarge)
    Text("3 of 14 done", color = ink, style = type.bodySmall)
    Text("Routines", color = ink, style = type.labelMedium)
    Text("হাওয়া পড়তে শেখো", color = ink, style = type.titleMedium)
}
