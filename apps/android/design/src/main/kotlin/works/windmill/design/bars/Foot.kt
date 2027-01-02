package works.windmill.design.bars

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

// What a page can do, in the thumb's reach: on the page's own colour, over the system's bar, no wider than the page.
@Composable
fun Foot(modifier: Modifier = Modifier, controls: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surface)
            .navigationBarsPadding()
            .wrapContentWidth()
            .widthIn(max = ColumnWidth)
            .fillMaxWidth()
            .padding(start = Space.side, end = Space.side, bottom = Space.line),
        verticalArrangement = Arrangement.spacedBy(Space.close),
        content = controls,
    )
}

// The page's one wide button with what is round at its right, or under it where a word of the button would break.
@Composable
fun WideAct(wide: @Composable () -> Unit, modifier: Modifier = Modifier, round: @Composable RowScope.() -> Unit) {
    Layout(
        content = {
            wide()
            Row(horizontalArrangement = Arrangement.spacedBy(Space.close), content = round)
        },
        modifier = modifier,
    ) { (act, beside), constraints ->
        val rounds = beside.measure(Constraints(maxWidth = constraints.maxWidth))
        val gap = if (rounds.width == 0) 0 else Space.close.roundToPx()
        val left = constraints.maxWidth - gap - rounds.width
        val breaks = act.minIntrinsicWidth(Constraints.Infinity) > left

        val button = act.measure(Constraints.fixedWidth(if (breaks) constraints.maxWidth else left))
        val top = if (breaks) button.height + gap else (button.height - rounds.height) / 2

        layout(constraints.maxWidth, maxOf(button.height, top + rounds.height)) {
            button.placeRelative(0, 0)
            rounds.placeRelative(constraints.maxWidth - rounds.width, top)
        }
    }
}

// Two answers as wide as each other, the yes at the thumb. In large text, or where a word would break, it stands above.
@Composable
fun TwoAnswers(no: @Composable () -> Unit, yes: @Composable () -> Unit, modifier: Modifier = Modifier) {
    val large = largeText

    Layout(
        content = {
            no()
            yes()
        },
        modifier = modifier,
    ) { answers, constraints ->
        val gap = Space.close.roundToPx()
        val half = (constraints.maxWidth - gap) / 2
        val stacked = large || answers.any { it.minIntrinsicWidth(Constraints.Infinity) > half }

        if (stacked) {
            val (refusal, consent) = answers.map { it.measure(Constraints.fixedWidth(constraints.maxWidth)) }

            return@Layout layout(constraints.maxWidth, consent.height + gap + refusal.height) {
                consent.placeRelative(0, 0)
                refusal.placeRelative(0, consent.height + gap)
            }
        }

        // Only the lower of two is stretched: a small button is lower than the room it has for a finger.
        val height = answers.maxOf { it.maxIntrinsicHeight(half) }
        val (refusal, consent) = answers.map {
            val isLower = it.maxIntrinsicHeight(half) < height
            it.measure(Constraints(minWidth = half, maxWidth = half, minHeight = if (isLower) height else 0))
        }

        layout(constraints.maxWidth, height) {
            refusal.placeRelative(0, 0)
            consent.placeRelative(half + gap, 0)
        }
    }
}
