package works.windmill.design.acts

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.ButtonColors
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.RESTING
import works.windmill.design.theme.Space

// One Filled on a screen. Text stands in bars and dialogs, Quiet is a way past what the page is for, and a Danger
// destroys: it is Neutral where a question still follows, and Filled where none does.
// An Offer is one of a few things to begin with, right on the page.
enum class ButtonStyle { Filled, Neutral, Text, Quiet, Danger, NeutralDanger, FilledDanger, Offer }

// Large at the foot of a page, Small in a card, a bar and a dialog.
enum class ButtonSize(internal val height: Dp, internal val padding: PaddingValues, internal val ring: ProgressSize) {
    Large(height = 56.dp, padding = PaddingValues(horizontal = 24.dp, vertical = 16.dp), ring = ProgressSize.Line),
    Small(height = 40.dp, padding = PaddingValues(horizontal = 16.dp, vertical = 10.dp), ring = ProgressSize.SmallLine),
}

// A Working button keeps its colours, turns its ring and takes no second tap. Its words say what it does: "Saving…".
enum class ButtonState { Enabled, Disabled, Working }

@Composable
fun Button(
    words: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    style: ButtonStyle = ButtonStyle.Neutral,
    size: ButtonSize = ButtonSize.Large,
    state: ButtonState = ButtonState.Enabled,
    textAlign: TextAlign = TextAlign.Center,
    @DrawableRes symbol: Int? = null,
) {
    val ground = style.ground
    val ink = style.ink

    androidx.compose.material3.Button(
        onClick = onClick,
        shapes = ButtonDefaults.shapesFor(size.height),
        modifier = modifier
            .heightIn(min = size.height)
            .alpha(if (state == ButtonState.Disabled) RESTING else 1f),
        enabled = state == ButtonState.Enabled,
        colors = ButtonColors(
            containerColor = ground,
            contentColor = ink,
            disabledContainerColor = ground,
            disabledContentColor = ink,
        ),
        elevation = null,
        contentPadding = size.padding,
    ) {
        if (state == ButtonState.Working) {
            Progress(size.ring, colour = ink)
            Spacer(Modifier.width(Space.close))
        } else if (symbol != null) {
            Icon(painterResource(symbol), contentDescription = null)
            Spacer(Modifier.width(Space.close))
        }

        Text(words, textAlign = textAlign, style = size.type)
    }
}

// The wide way at the foot into something larger, a chat or a search. It invites, so its words are quiet and stand at the
// start, as those of an empty field do.
@Composable
fun DoorButton(words: String, @DrawableRes symbol: Int, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    androidx.compose.material3.Button(
        onClick = onClick,
        shapes = ButtonDefaults.shapesFor(ButtonSize.Large.height),
        modifier = modifier.heightIn(min = ButtonSize.Large.height),
        colors = ButtonDefaults.buttonColors(MaterialTheme.colorScheme.secondaryContainer, quiet),
        elevation = null,
        contentPadding = PaddingValues(horizontal = Space.group, vertical = 16.dp),
    ) {
        Icon(painterResource(symbol), contentDescription = null)
        Spacer(Modifier.width(Space.close))
        Text(words, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
    }
}

private val ButtonStyle.ground: Color
    @Composable get() = when (this) {
        ButtonStyle.Filled -> MaterialTheme.colorScheme.primary
        ButtonStyle.Neutral, ButtonStyle.NeutralDanger -> MaterialTheme.colorScheme.secondaryContainer
        ButtonStyle.Text, ButtonStyle.Quiet, ButtonStyle.Danger -> Color.Transparent
        ButtonStyle.FilledDanger -> MaterialTheme.colorScheme.error
        ButtonStyle.Offer -> MaterialTheme.colorScheme.surfaceContainerLow
    }

private val ButtonStyle.ink: Color
    @Composable get() = when (this) {
        ButtonStyle.Filled -> MaterialTheme.colorScheme.onPrimary
        ButtonStyle.Neutral, ButtonStyle.Quiet -> MaterialTheme.colorScheme.onSurface
        ButtonStyle.Text, ButtonStyle.Offer -> MaterialTheme.colorScheme.primary
        ButtonStyle.Danger, ButtonStyle.NeutralDanger -> MaterialTheme.colorScheme.error
        ButtonStyle.FilledDanger -> MaterialTheme.colorScheme.onError
    }

private val ButtonSize.type: TextStyle
    @Composable get() = when (this) {
        ButtonSize.Large -> MaterialTheme.typography.titleMedium
        ButtonSize.Small -> MaterialTheme.typography.labelLarge
    }
