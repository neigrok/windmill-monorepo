package works.windmill.design.state

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay
import works.windmill.design.R
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.theme.Space

// Why there is nothing to show. A room that has nothing yet gives a symbol of its own.
object StateSymbol {
    @DrawableRes val Unread = R.drawable.warning
    @DrawableRes val Offline = R.drawable.wifi_off
    @DrawableRes val Gone = R.drawable.history
}

// A page that loads: nothing at first, so that what comes at once never flashes, and then a ring in the middle.
// `says` what it waits for, where that may take long.
@Composable
fun LoadingPage(modifier: Modifier = Modifier, says: String? = null) {
    var late by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        delay(300.milliseconds)
        late = true
    }

    Column(modifier.fillMaxSize(), Arrangement.spacedBy(Space.line, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        if (!late) return@Column

        Progress(ProgressSize.Page)
        says?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium) }
    }
}

// A page or a list with nothing to show, in the middle of the free space. The title has no full stop, the words are one
// sentence that says what is true, and the button is neutral.
@Composable
fun StatePage(
    @DrawableRes symbol: Int,
    title: String,
    modifier: Modifier = Modifier,
    words: String? = null,
    button: (@Composable () -> Unit)? = null,
) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(Space.part),
        verticalArrangement = Arrangement.spacedBy(Space.line),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(
            painterResource(symbol),
            contentDescription = null,
            modifier = Modifier.size(40.dp),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.hair),
        ) {
            Text(
                title,
                modifier = Modifier.semantics { heading() },
                color = MaterialTheme.colorScheme.onSurface,
                textAlign = TextAlign.Center,
                style = MaterialTheme.typography.titleLargeEmphasized,
            )
            words?.let {
                Text(
                    it,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }

        button?.invoke()
    }
}

// Something is there and could not be read. Whoever wants to tries once more.
@Composable
fun UnreadPage(words: String, onAgain: () -> Unit) {
    StatePage(StateSymbol.Unread, words) { Button(stringResource(R.string.try_again), onAgain, size = ButtonSize.Small) }
}
