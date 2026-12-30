package works.windmill.design.theme

import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// The system's own face on Material's scale, as figma/look.tsv has it. A style that Figma does not name is Material's.
internal val WindmillType: Typography = Typography().run {
    copy(
        displayLarge = displayLarge.typeset(FontWeight.Bold, 57, 64, -0.5f),
        displaySmall = displaySmall.typeset(FontWeight.Bold, 36, 44, -0.3f),
        headlineLarge = headlineLarge.typeset(FontWeight.Bold, 32, 40, -0.3f),
        titleLargeEmphasized = titleLargeEmphasized.typeset(FontWeight.Bold, 22, 28, -0.1f),
        titleLarge = titleLarge.typeset(FontWeight.Medium, 22, 28, -0.1f),
        titleMedium = titleMedium.typeset(FontWeight.SemiBold, 16, 24, 0f),
        bodyLarge = bodyLarge.typeset(FontWeight.Normal, 16, 24, 0f),
        bodyMedium = bodyMedium.typeset(FontWeight.Normal, 14, 20, 0.1f),
        bodySmall = bodySmall.typeset(FontWeight.Normal, 12, 16, 0.1f),
        labelLarge = labelLarge.typeset(FontWeight.Medium, 14, 20, 0.1f),
        labelMedium = labelMedium.typeset(FontWeight.Medium, 12, 16, 0.2f),
    )
}

// The sentence under a title that introduces something. Material has no size between a body and a title.
val Typography.lead: TextStyle
    get() = bodyLarge.typeset(FontWeight.Normal, 18, 26, 0f)

// How wide the widest of these is, each on a line of its own.
@Composable
fun widest(words: List<String>, style: TextStyle): Dp {
    val ruler = rememberTextMeasurer()
    val width = words.maxOf { ruler.measure(it, style, maxLines = 1).size.width }

    return with(LocalDensity.current) { width.toDp() }
}

// For words that at large text take more of a line than there is room in it. They grow a little less, though never under what
// they are without it. Android grows a small size more than a large one, so the share is taken of what a person sees.
@Composable
fun TextStyle.fitting(room: Dp, taken: Dp): TextStyle {
    if (taken <= room) return this

    return with(LocalDensity.current) {
        val grown = fontSize.toDp()
        val least = minOf(fontSize.value.dp, grown)
        val fitting = (grown * (room / taken)).coerceAtLeast(least)

        scaled(fitting.toSp().value / fontSize.value)
    }
}

// Larger or smaller as a whole, with the space between its letters.
fun TextStyle.scaled(by: Float) = copy(fontSize = fontSize * by, letterSpacing = letterSpacing * by)

private fun TextStyle.typeset(weight: FontWeight, size: Int, line: Int, tracking: Float) = copy(
    fontWeight = weight,
    fontSize = size.sp,
    lineHeight = line.sp,
    letterSpacing = tracking.sp,
)

// From here on a row puts its words on lines of their own, and buttons stand under one another.
val largeText: Boolean
    @Composable @ReadOnlyComposable get() = LocalDensity.current.fontScale >= 1.3f
