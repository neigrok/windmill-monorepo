package works.windmill.gym.workout

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.time.Duration
import java.time.Instant
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay
import works.windmill.design.R as Design
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.routines.clock
import works.windmill.gym.routines.spokenClock

private const val SECOND = 1_000L

// The time now, told anew at each full second since `beat` while the app is seen. It only says when to draw: every clock
// counts from the instant that it began.
@Composable
internal fun rememberNow(rules: WorkoutRules, beat: Instant): State<Instant> {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val now = remember(rules) { mutableStateOf(rules.now()) }

    LaunchedEffect(rules, beat, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                now.value = rules.now()
                val sinceBeat = Duration.between(beat, now.value).toMillis()
                delay((SECOND - Math.floorMod(sinceBeat, SECOND)).milliseconds)
            }
        }
    }
    return now
}

internal fun secondsBetween(from: Instant, to: Instant): Int = Duration.between(from, to).seconds.coerceAtLeast(0).toInt()

// How long the workout has been going, and at the end the rest since its last set, before the one that was aimed at.
@Composable
internal fun Clocks(workout: Workout, restSeconds: Int?, rules: WorkoutRules, modifier: Modifier = Modifier) {
    val now by rememberNow(rules, workout.lastSetAt ?: workout.startedAt)
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val length = secondsBetween(workout.startedAt, now)

    FlowRow(
        modifier.fillMaxWidth().padding(horizontal = Space.side),
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Clock(Design.drawable.schedule, says = "${stringResource(R.string.workout_time)}, ${spokenClock(length)}", ink = quiet) {
            Text(clock(length), color = quiet, style = MaterialTheme.typography.bodyMedium)
        }

        workout.lastSetAt?.let { RestClock(secondsBetween(it, now), restSeconds) }
    }
}

// The same clock alone, where the workout is one line.
@Composable
internal fun WorkoutTime(workout: Workout, rules: WorkoutRules) {
    val now by rememberNow(rules, workout.startedAt)
    val length = secondsBetween(workout.startedAt, now)
    val says = "${stringResource(R.string.workout_time)}, ${spokenClock(length)}"

    Text(
        clock(length),
        Modifier.semantics { contentDescription = says },
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyLarge,
    )
}

@Composable
private fun RestClock(seconds: Int, target: Int?) {
    val isOver = target != null && seconds >= target
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val accent = MaterialTheme.colorScheme.primary
    val spoken = spokenClock(seconds)
    val spokenRest = if (target == null) spoken else stringResource(R.string.time_with_target, spoken, spokenClock(target))

    Clock(
        Design.drawable.timer,
        says = "${stringResource(R.string.since_last_set)}, $spokenRest",
        ink = if (isOver) accent else quiet,
    ) {
        Text(
            clock(seconds),
            color = if (isOver) accent else MaterialTheme.colorScheme.onSurface,
            style = MaterialTheme.typography.labelLarge,
        )
        target?.let { Text("/ ${clock(it)}", color = quiet, style = MaterialTheme.typography.bodyMedium) }
    }
}

@Composable
private fun Clock(symbol: Int, says: String, ink: Color, reading: @Composable () -> Unit) {
    Row(
        Modifier.heightIn(min = 32.dp).clearAndSetSemantics { contentDescription = says },
        horizontalArrangement = Arrangement.spacedBy(Space.close),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(symbol), contentDescription = null, Modifier.size(20.dp), tint = ink)
        Row(horizontalArrangement = Arrangement.spacedBy(Space.hair)) { reading() }
    }
}

// One light touch as the rest is reached, while the app is in front. One that was reached meanwhile is not told late, and
// none is told twice.
@Composable
internal fun RestTouch(lastSetAt: Instant?, restSeconds: Int?, rules: WorkoutRules) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val haptics by rememberUpdatedState(LocalHapticFeedback.current)
    var toldAfter by rememberSaveable { mutableStateOf<Long?>(null) }

    LaunchedEffect(lastSetAt, restSeconds, rules, lifecycle) {
        if (lastSetAt == null || restSeconds == null) return@LaunchedEffect
        val reachedAt = lastSetAt.plusSeconds(restSeconds.toLong())

        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            val left = Duration.between(rules.now(), reachedAt).toMillis()
            if (left <= 0 || toldAfter == lastSetAt.toEpochMilli()) return@repeatOnLifecycle

            delay(left.milliseconds)
            haptics.performHapticFeedback(HapticFeedbackType.ContextClick)
            toldAfter = lastSetAt.toEpochMilli()
        }
    }
}
