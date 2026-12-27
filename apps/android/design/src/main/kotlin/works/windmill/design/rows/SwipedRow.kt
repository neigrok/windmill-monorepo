package works.windmill.design.rows

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import kotlinx.coroutines.launch
import works.windmill.design.R
import works.windmill.design.theme.Space

// A row that a swipe to the left takes away, or asks about first, and then `comesBack`. No swipe is seen or told by
// TalkBack: the row's own menu holds the same act.
@Composable
fun SwipedRow(
    place: RowPlace,
    onAway: () -> Unit,
    modifier: Modifier = Modifier,
    comesBack: Boolean = false,
    row: @Composable () -> Unit,
) {
    val swiped = rememberSwipeToDismissBoxState()
    val scope = rememberCoroutineScope()

    SwipeToDismissBox(
        state = swiped,
        modifier = modifier,
        enableDismissFromStartToEnd = false,
        onDismiss = {
            onAway()
            if (comesBack) scope.launch { swiped.reset() }
        },
        backgroundContent = {
            if (swiped.dismissDirection == SwipeToDismissBoxValue.EndToStart) {
                Box(
                    Modifier.fillMaxSize().background(MaterialTheme.colorScheme.error, place.shape).padding(Space.group),
                    Alignment.CenterEnd,
                ) {
                    Icon(painterResource(R.drawable.delete), contentDescription = null, tint = MaterialTheme.colorScheme.onError)
                }
            }
        },
    ) { row() }
}
