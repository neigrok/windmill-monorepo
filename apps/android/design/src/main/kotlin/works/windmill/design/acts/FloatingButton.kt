package works.windmill.design.acts

import androidx.annotation.DrawableRes
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FloatingActionButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

// The one act of a list, over its end. It says its words while the list stands at its top, and is a symbol further down,
// where TalkBack hears them still.
@Composable
fun FloatingButton(words: String, @DrawableRes symbol: Int, isUnfolded: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    ExtendedFloatingActionButton(
        text = { Text(words, style = MaterialTheme.typography.titleMedium) },
        icon = { Icon(painterResource(symbol), contentDescription = null) },
        onClick = onClick,
        modifier = modifier.semantics { contentDescription = words },
        expanded = isUnfolded,
        shape = MaterialTheme.shapes.large,
        containerColor = MaterialTheme.colorScheme.secondaryContainer,
        contentColor = MaterialTheme.colorScheme.onSurface,
        elevation = FloatingActionButtonDefaults.elevation(0.dp, 0.dp, 0.dp, 0.dp),
    )
}
