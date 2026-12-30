package works.windmill.gym.coach

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

// A part says in its head what became of it, which is so high.
private val HEAD = 64.dp

// A conversation is drawn again as the page over it goes, and by then its parts are there. On a slow phone they may come later: the foot then says it as well, which does no harm.
private val COMES_BACK = 300.milliseconds

// What a product has in a conversation and one sees, so that nothing says again what a card in sight says itself.
@Stable
class PartsInSight<P : AnswerPart> {
    private var parts by mutableStateOf(emptyList<P>())

    suspend fun has(isIt: (P) -> Boolean): Boolean =
        withTimeoutOrNull(COMES_BACK) { snapshotFlow { parts.any(isIt) }.first { it } } ?: false

    // Follows a conversation for as long as it is drawn.
    @Composable
    internal fun Follow(items: List<TalkItem<P>>, scroll: LazyListState) {
        val head = with(LocalDensity.current) { HEAD.roundToPx() }

        LaunchedEffect(items, scroll) {
            snapshotFlow {
                val shown = scroll.layoutInfo
                val isSeen = shown.viewportStartOffset..shown.viewportEndOffset - head
                shown.visibleItemsInfo.filter { it.offset in isSeen }.mapNotNull { (items.getOrNull(it.index) as? TalkItem.Part)?.part }
            }.collect { parts = it }
        }
        DisposableEffect(Unit) { onDispose { parts = emptyList() } }
    }
}
