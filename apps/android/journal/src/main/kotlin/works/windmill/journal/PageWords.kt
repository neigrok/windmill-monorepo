package works.windmill.journal

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay
import works.windmill.design.theme.Space

// The words of a day gone by. Those that somebody followed an echo to are `lit`: they come into sight and stand in the
// lamp's colour for a while. Where the phone is set to less motion, they change it at once.
@Composable
fun PageWords(words: String, lit: IntRange?, onDim: () -> Unit) {
    val ink = MaterialTheme.colorScheme.onSurface
    val lamp = MaterialTheme.colorScheme.primary
    val around = with(LocalDensity.current) { Space.part.toPx() }

    val place = remember { BringIntoViewRequester() }
    val light = remember { Animatable(0f) }
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    val dim by rememberUpdatedState(onDim)

    LaunchedEffect(lit) {
        light.snapTo(0f)
        val lines = lit?.let { layout?.getPathForRange(it.first, it.last + 1)?.getBounds() } ?: return@LaunchedEffect

        place.bringIntoView(lines.inflate(around))
        light.animateTo(1f, tween(TURNS_IN_MS))
        delay(StaysLit)
        light.animateTo(0f, tween(TURNS_IN_MS))
        dim()
    }

    Text(
        words,
        Modifier
            .bringIntoViewRequester(place)
            .drawWithContent {
                val text = layout
                if (lit == null || text == null || light.value == 0f) return@drawWithContent drawContent()

                val passage = text.getPathForRange(lit.first, lit.last + 1)
                clipPath(passage, ClipOp.Difference) { this@drawWithContent.drawContent() }
                clipPath(passage) { drawText(text, lerp(ink, lamp, light.value)) }
            },
        color = ink,
        onTextLayout = { layout = it },
        style = MaterialTheme.typography.bodyLarge,
    )
}

private const val TURNS_IN_MS = 300
private val StaysLit = 2_600.milliseconds
