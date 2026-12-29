package works.windmill.design.acts

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonColors
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.RESTING

// Plain in a bar, Neutral at the foot beside a large button, Main there in its place, Small in a card, and Send in the
// composer alone.
enum class IconButtonStyle(internal val size: Dp) { Plain(40.dp), Neutral(56.dp), Main(56.dp), Small(40.dp), Send(40.dp) }

// What a held finger does, in the words of TalkBack, since nothing on the button shows it.
class Hold(val says: String, val act: () -> Unit)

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
    hold: Hold? = null,
) {
    val ground = when (style) {
        IconButtonStyle.Plain -> Color.Transparent
        IconButtonStyle.Neutral, IconButtonStyle.Small -> MaterialTheme.colorScheme.secondaryContainer
        IconButtonStyle.Main, IconButtonStyle.Send -> MaterialTheme.colorScheme.primary
    }
    val ink = when (style) {
        IconButtonStyle.Plain, IconButtonStyle.Neutral, IconButtonStyle.Small -> MaterialTheme.colorScheme.onSurface
        IconButtonStyle.Main, IconButtonStyle.Send -> MaterialTheme.colorScheme.onPrimary
    }

    if (hold != null) {
        Box(
            modifier = modifier
                .minimumInteractiveComponentSize()
                .size(style.size)
                .alpha(if (enabled) 1f else RESTING)
                .clip(CircleShape)
                .background(ground)
                .combinedClickable(
                    enabled = enabled,
                    role = Role.Button,
                    onLongClickLabel = hold.says,
                    onLongClick = hold.act,
                    onClick = onClick,
                ),
            contentAlignment = Alignment.Center,
        ) { Icon(painterResource(symbol), contentDescription = says, tint = ink) }
        return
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
