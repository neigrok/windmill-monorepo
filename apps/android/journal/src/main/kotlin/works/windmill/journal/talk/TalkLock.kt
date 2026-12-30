package works.windmill.journal.talk

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.layout
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.Space
import works.windmill.design.R as Design

// Stands over Talk while a finger holds it, and its ring fills as the finger rises. Once it is locked it falls into the
// foot, where Stop is. It takes no touch of its own, and TalkBack is offered none.
@Composable
internal fun TalkLock(finger: TalkFinger, modifier: Modifier = Modifier) {
    val colours = MaterialTheme.colorScheme
    val isLocked = finger.stand == TalkFinger.Stand.Locked

    AnimatedVisibility(
        visible = finger.stand == TalkFinger.Stand.Holds,
        modifier = modifier.standingOver(),
        enter = fadeIn() + scaleIn(initialScale = 0.8f),
        exit = if (isLocked) fadeOut(tween(FALLS_IN_MS)) + slideOutVertically(tween(FALLS_IN_MS)) { it } else fadeOut(),
    ) {
        Surface(shape = CircleShape, color = colours.surfaceContainerHigh, contentColor = colours.onSurface) {
            Column(
                Modifier.padding(horizontal = Space.close, vertical = Space.line),
                verticalArrangement = Arrangement.spacedBy(Space.hair),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                val lamp = colours.primary
                val line = 2.dp
                Box(
                    // The ring's line lies half outside of what it is drawn on. A window may have no width for a moment, and room that is laid out is never less than nothing.
                    Modifier.size(32.dp).padding(line / 2).drawBehind {
                        drawArc(lamp, -90f, 360 * finger.risen, useCenter = false, style = Stroke(line.toPx()))
                    },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        painterResource(if (isLocked) Design.drawable.lock_filled else Design.drawable.lock_open),
                        contentDescription = null,
                        modifier = Modifier.size(20.dp),
                        tint = if (isLocked) lamp else colours.onSurface,
                    )
                }
                Icon(
                    painterResource(Design.drawable.keyboard_arrow_down),
                    contentDescription = null,
                    modifier = Modifier.size(20.dp).rotate(180f),
                    tint = colours.onSurfaceVariant,
                )
            }
        }
    }
}

// It is no part of the foot's height, and lies over the page.
private fun Modifier.standingOver() = layout { measurable, constraints ->
    val lock = measurable.measure(constraints.copy(minWidth = 0, minHeight = 0, maxHeight = Constraints.Infinity))

    layout(lock.width, 0) { lock.place(0, -lock.height - Space.close.roundToPx()) }
}

private const val FALLS_IN_MS = 250
