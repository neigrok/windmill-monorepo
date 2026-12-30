package works.windmill.journal.talk

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.RESTING
import works.windmill.design.theme.largeText
import works.windmill.journal.R
import works.windmill.design.R as Design

// Talk is pressed as a finger touches it. One that stays holds it, and as one lifts from a hold the take ends. TalkBack and
// a key press it as a tap does, and so does everybody in large text, where the line stands in the place of the lock.
@Composable
internal fun TalkKey(talk: Talk, finger: TalkFinger, enabled: Boolean, onPress: () -> Unit) {
    val colours = MaterialTheme.colorScheme
    val press by rememberUpdatedState(onPress)
    val says = stringResource(R.string.talk) + ". " + stringResource(R.string.talk_writes)
    val takesHold = enabled && !largeText
    val ink = if (finger.stand == TalkFinger.Stand.Away) colours.onSurface else colours.primary

    Box(
        Modifier
            .size(KeySize)
            .alpha(if (enabled) 1f else RESTING)
            .clip(CircleShape)
            .background(colours.secondaryContainer)
            .clickable(enabled = enabled, role = Role.Button, onClick = onPress)
            .semantics { contentDescription = says }
            .pointerInput(talk, finger, takesHold) {
                if (takesHold) awaitEachGesture { followFinger(talk, finger, onTouch = { press() }) }
            },
        contentAlignment = Alignment.Center,
    ) { Icon(painterResource(Design.drawable.mic), contentDescription = null, tint = ink) }
}

// Until the finger lifts, or the system takes it away, which is a lift too. The system does so for its question about the
// microphone, and a hold goes on without a finger then.
private suspend fun AwaitPointerEventScope.followFinger(talk: Talk, finger: TalkFinger, onTouch: () -> Unit) {
    val down = awaitFirstDown()
    down.consume()
    finger.touch()
    onTouch()

    try {
        val isLifted = withTimeoutOrNull(HOLD_AFTER_MS) { followToLift(down.id) { } }
        if (isLifted != null) return

        finger.hold()
        talk.held()
        followToLift(down.id) { y ->
            val isLocked = finger.stand == TalkFinger.Stand.Locked
            finger.rise((down.position.y - y) / LockTravel.toPx())
            if (!isLocked && finger.stand == TalkFinger.Stand.Locked) talk.locked()
        }
    } finally {
        if (finger.lift() && !talk.isAsking) talk.end()
    }
}

private suspend fun AwaitPointerEventScope.followToLift(finger: PointerId, onMove: (y: Float) -> Unit) {
    while (true) {
        val change = awaitPointerEvent().changes.find { it.id == finger } ?: return
        if (!change.pressed) return

        change.consume()
        onMove(change.position.y)
    }
}

internal val KeySize = 56.dp
private val LockTravel = 64.dp
private const val HOLD_AFTER_MS = 500L
