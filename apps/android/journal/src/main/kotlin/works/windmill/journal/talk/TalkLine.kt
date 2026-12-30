package works.windmill.journal.talk

import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.Locale
import kotlinx.coroutines.delay
import works.windmill.core.TalkListening
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.theme.Space
import works.windmill.journal.R
import works.windmill.design.R as Design

// How a take stands, beside the thumb: while the microphone is open the level and the time, and otherwise a ring alone.
// TalkBack is told the state, which is written nowhere. It says a new description or state aloud, and would say each second
// into the open microphone, so while Talk listens both are a text, which is read only to whoever touches it.
@Composable
internal fun TalkLine(stage: TalkStage, listening: TalkListening?, now: () -> ULong, modifier: Modifier = Modifier) {
    val colours = MaterialTheme.colorScheme
    val time = listening?.let { rememberTakeTime(it, now) }
    val language = LocalConfiguration.current.locales[0]
    val left = time?.takeIf { it.isLeft }?.let { stringResource(R.string.time_left, it.spoken(language)) }
    val state = stringResource(
        when {
            listening != null -> R.string.talk_listens
            stage == TalkStage.Ends -> R.string.talk_finishes
            else -> R.string.talk_connects
        },
    )

    Surface(
        modifier.clearAndSetSemantics {
            if (time == null) contentDescription = state else text = AnnotatedString("$state, ${left ?: time.spoken(language)}")
        },
        shape = CircleShape,
        color = colours.secondaryContainer,
        contentColor = colours.onSurface,
    ) {
        Row(
            Modifier.defaultMinSize(minHeight = KeySize).padding(horizontal = Space.side, vertical = Space.close),
            horizontalArrangement = if (time == null) Arrangement.Center else Arrangement.spacedBy(Space.line),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (listening == null || time == null) return@Row Progress(ProgressSize.Line)

            val ink = if (stage == TalkStage.Bridges) colours.onSurfaceVariant else colours.primary
            val words = if (time.isLeft) stringResource(R.string.time_left, time.shown) else time.shown
            Icon(
                painterResource(Design.drawable.mic_filled),
                contentDescription = null,
                modifier = Modifier.size(with(LocalDensity.current) { 24.sp.toDp() }),
                tint = ink,
            )
            TalkLevel(listening, isFlat = stage == TalkStage.Bridges, ink, Modifier.weight(1f))
            Text(words, style = MaterialTheme.typography.bodyLarge.copy(fontFeatureSettings = "tnum"), maxLines = 1)
        }
    }
}

// What the microphone has just heard, the newest at the end. Only real sounds move it, so it is the proof that Talk
// listens. While nothing gets through, dots stand in the place of its bars.
@Composable
private fun TalkLevel(listening: TalkListening, isFlat: Boolean, ink: Color, modifier: Modifier) {
    val heard = remember(listening.sinceMs) { mutableStateListOf<Float>() }
    val slid = remember { Animatable(0f) }
    LaunchedEffect(listening.sounds) {
        if (listening.sounds == 0UL) return@LaunchedEffect

        heard += listening.loudness.toInt() / 100f
        if (heard.size > MOST_BARS) heard.removeAt(0)
        slid.snapTo(1f)
        slid.animateTo(0f, tween(SOUND_MS, easing = LinearEasing))
    }

    Canvas(modifier.height(Tallest).clipToBounds()) {
        val bar = Bar.toPx()
        val step = Step.toPx()

        for ((age, loudness) in heard.asReversed().withIndex()) {
            val x = size.width - (age + 1) * step + if (isFlat) 0f else slid.value * step
            if (x < 0) break
            val height = if (isFlat) bar else (loudness * size.height).coerceAtLeast(bar)
            drawRoundRect(ink, Offset(x, (size.height - height) / 2), Size(bar, height), CornerRadius(bar / 2))
        }
    }
}

// How long somebody has talked, and in the last minute how long they still may.
internal data class TakeTime(val seconds: Long, val isLeft: Boolean) {
    val shown get() = "%d:%02d".format(Locale.ROOT, seconds / 60, seconds % 60)

    fun spoken(language: Locale): String {
        val latin = Locale.Builder().setLocale(language).setUnicodeLocaleKeyword("nu", "latn").build()
        val minutes = Measure(seconds / 60, MeasureUnit.MINUTE).takeIf { seconds >= 60 }
        val rest = Measure(seconds % 60, MeasureUnit.SECOND).takeIf { seconds % 60 > 0 || minutes == null }

        return MeasureFormat.getInstance(latin, MeasureFormat.FormatWidth.WIDE)
            .formatMeasures(*listOfNotNull(minutes, rest).toTypedArray())
    }

    companion object {
        fun at(now: ULong, listening: TalkListening): TakeTime {
            if (now < listening.lastMinuteAtMs) return TakeTime((now - listening.sinceMs.coerceAtMost(now)).toLong() / 1_000, isLeft = false)

            val left = listening.endsAtMs.coerceAtLeast(now) - now
            return TakeTime((left.toLong() + 999) / 1_000, isLeft = true)
        }
    }
}

// It turns with the clock, and a hand feels the last minute begin.
@Composable
private fun rememberTakeTime(listening: TalkListening, now: () -> ULong): TakeTime {
    var at by remember { mutableLongStateOf(now().toLong()) }
    val haptics = LocalHapticFeedback.current
    val time = TakeTime.at(at.toULong(), listening)

    LaunchedEffect(listening.sinceMs) {
        while (true) {
            val wasLeft = TakeTime.at(at.toULong(), listening).isLeft
            delay(UNTIL_NEXT_LOOK_MS)
            at = now().toLong()
            if (!wasLeft && TakeTime.at(at.toULong(), listening).isLeft) haptics.performHapticFeedback(HapticFeedbackType.KeyboardTap)
        }
    }

    return time
}

private val Bar = 3.dp
private val Step = 5.dp
private val Tallest = 28.dp

// As many as the widest line has room for.
private const val MOST_BARS = 120
private const val SOUND_MS = 100
private const val UNTIL_NEXT_LOOK_MS = 250L
