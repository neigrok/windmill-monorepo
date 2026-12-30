package works.windmill.design.pages

import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.navigation3.runtime.NavEntry
import androidx.navigation3.ui.NavDisplay

// Pages one on another, of which the last is seen. The system's Back takes it away, and its gesture shows the one
// beneath while the finger is still down. A page fades in over the one it covers and out over the one it leaves, so a
// bar that both of them show stands still.
@Composable
fun <T : Any> PageStack(
    pages: List<T>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable (T) -> Unit,
) {
    val motion = MaterialTheme.motionScheme

    NavDisplay(
        backStack = pages,
        modifier = modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface),
        onBack = onBack,
        transitionSpec = {
            fadeIn(motion.defaultEffectsSpec()) togetherWith ExitTransition.KeepUntilTransitionsFinished
        },
        popTransitionSpec = {
            EnterTransition.None togetherWith fadeOut(motion.defaultEffectsSpec())
        },
        entryProvider = { page -> NavEntry(page) { content(page) } },
    )
}

// What a page shows. One that has just been closed is still seen for a moment, and shows what it showed last.
@Composable
fun <T : Any> whileOpen(shown: T?): T? {
    val last = remember { arrayOfNulls<Any>(1) }
    if (shown != null) last[0] = shown

    @Suppress("UNCHECKED_CAST")
    return last[0] as T?
}
