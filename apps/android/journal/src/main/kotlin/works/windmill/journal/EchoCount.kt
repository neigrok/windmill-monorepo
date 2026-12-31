package works.windmill.journal

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import works.windmill.design.rows.reachingOver
import works.windmill.design.theme.Space

// How many echoes a page has, at the end of its date line. One that `isNew` stands brighter until it was in front of
// somebody for a while, which goes on counting when they come back, and TalkBack says it once.
@Composable
fun EchoCount(count: Int, isOpen: Boolean, isNew: Boolean, onSeen: () -> Unit, onPress: () -> Unit) {
    val colours = MaterialTheme.colorScheme
    val seen by rememberUpdatedState(onSeen)
    val ground by animateColorAsState(
        if (isNew) colours.primary.copy(alpha = 0.4f) else colours.primaryContainer,
        if (isNew) snap() else tween(SETTLES_IN_MS),
    )
    val heard = pluralStringResource(R.plurals.passages_written_before, count, count.toString())
    val state = stringResource(if (isOpen) R.string.echoes_open else R.string.echoes_closed)

    var stoodInFront by remember(isNew) { mutableStateOf(Duration.ZERO) }
    if (isNew) WhileInFront {
        while (stoodInFront < StandsBrighter) {
            delay(1.seconds)
            stoodInFront += 1.seconds
        }
        seen()
    }

    Surface(
        onClick = onPress,
        modifier = Modifier
            .reachingOver()
            // The circle ends where the page's words do, and what a finger can press goes on.
            .offset(x = Space.line)
            .semantics {
                role = Role.Button
                contentDescription = heard
                stateDescription = state
                if (isNew) liveRegion = LiveRegionMode.Polite
            },
        shape = CircleShape,
        color = ground,
        contentColor = colours.onSurface,
    ) {
        Box(Modifier.defaultMinSize(24.dp, 24.dp).padding(horizontal = 7.dp), Alignment.Center) {
            Text(count.toString(), Modifier.clearAndSetSemantics { }, style = MaterialTheme.typography.labelMedium)
        }
    }
}

private val StandsBrighter = 3.seconds
private const val SETTLES_IN_MS = 1_200
