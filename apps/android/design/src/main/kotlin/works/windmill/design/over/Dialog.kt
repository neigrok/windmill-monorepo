package works.windmill.design.over

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BasicAlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

// Material lets a dialog be from 280 to 560 dp wide, and ours is this wide on every window.
private val DialogWidth = 312.dp

// An answer to a question. Its words name the act, "Discard" and never "Yes", and what is gone for good is red. One that
// waits for something to be typed is disabled.
class Answer(val words: String, val destroys: Boolean = false, val state: ButtonState = ButtonState.Enabled, val act: () -> Unit)

// A question that has to be answered first. Its title asks in full and its text says what cannot be undone. A tap
// beside it and the system's Back say no. What is asked for in words has a `field`.
@Composable
fun Dialog(
    title: String,
    yes: Answer,
    onNo: () -> Unit,
    modifier: Modifier = Modifier,
    text: String? = null,
    no: String? = null,
    other: Answer? = null,
    field: (@Composable () -> Unit)? = null,
) {
    BasicAlertDialog(onNo, modifier.width(DialogWidth)) {
        Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainerHigh) {
            Column {
                Column(
                    modifier = Modifier
                        .weight(1f, fill = false)
                        .verticalScroll(rememberScrollState())
                        .padding(start = Space.group, top = Space.group, end = Space.group),
                    verticalArrangement = Arrangement.spacedBy(Space.side),
                ) {
                    Text(
                        title,
                        modifier = Modifier.semantics { heading() },
                        color = MaterialTheme.colorScheme.onSurface,
                        style = MaterialTheme.typography.titleLargeEmphasized,
                    )
                    text?.let {
                        Text(
                            it,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    field?.invoke()
                }

                Answers(listOfNotNull(yes, other, no?.let { Answer(it, act = onNo) }))
            }
        }
    }
}

// The yes stands at the end of one line. Three answers stand under one another, as two do where they do not fit, and
// then the yes is above, and one that breaks ends at the edge where the others do.
@Composable
private fun Answers(answers: List<Answer>) {
    val large = largeText

    Layout(
        content = {
            for (answer in answers) {
                val style = if (answer.destroys) ButtonStyle.Danger else ButtonStyle.Text
                Button(answer.words, answer.act, style = style, size = ButtonSize.Small, state = answer.state, textAlign = TextAlign.End)
            }
        },
        modifier = Modifier.padding(horizontal = Space.group),
    ) { buttons, constraints ->
        val gap = Space.close.roundToPx()
        val wide = buttons.sumOf { it.maxIntrinsicWidth(Constraints.Infinity) } + gap * (buttons.size - 1)
        val stacked = large || buttons.size > 2 || wide > constraints.maxWidth
        val placed = buttons.map { it.measure(Constraints(maxWidth = constraints.maxWidth)) }
        val edge = (if (stacked) Space.side else 20.dp).roundToPx()
        val high = if (stacked) placed.sumOf { it.height } else placed.maxOf { it.height }

        layout(constraints.maxWidth, high + edge * 2) {
            var end = constraints.maxWidth
            var top = edge

            for (button in placed) {
                button.placeRelative(end - button.width, top)
                if (stacked) top += button.height else end -= button.width + gap
            }
        }
    }
}
