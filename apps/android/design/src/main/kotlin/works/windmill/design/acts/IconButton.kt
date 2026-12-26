package works.windmill.design.acts

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.size
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonColors
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.RESTING

// Plain in a bar, Neutral at the foot beside a large button, Small in a card, and Send in the composer alone.
enum class IconButtonStyle(internal val size: Dp) { Plain(40.dp), Neutral(56.dp), Small(40.dp), Send(40.dp) }

// `says` is what TalkBack reads, since a symbol has no words of its own. A finger has 48 dp at least, and the button
// takes that much room, however much of it is drawn: two beside each other never share a place.
@Composable
fun IconButton(
    @DrawableRes symbol: Int,
    says: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    style: IconButtonStyle = IconButtonStyle.Plain,
    enabled: Boolean = true,
) {
    val ground = when (style) {
        IconButtonStyle.Plain -> Color.Transparent
        IconButtonStyle.Neutral, IconButtonStyle.Small -> MaterialTheme.colorScheme.secondaryContainer
        IconButtonStyle.Send -> MaterialTheme.colorScheme.primary
    }
    val ink = when (style) {
        IconButtonStyle.Plain, IconButtonStyle.Neutral, IconButtonStyle.Small -> MaterialTheme.colorScheme.onSurface
        IconButtonStyle.Send -> MaterialTheme.colorScheme.onPrimary
    }

    FilledIconButton(
        onClick = onClick,
        shapes = IconButtonDefaults.shapes(),
        modifier = modifier
            .minimumInteractiveComponentSize()
            .size(style.size)
            .alpha(if (enabled) 1f else RESTING),
        enabled = enabled,
        colors = IconButtonColors(
            containerColor = ground,
            contentColor = ink,
            disabledContainerColor = ground,
            disabledContentColor = ink,
        ),
    ) {
        Icon(painterResource(symbol), contentDescription = says)
    }
}
