package works.windmill.design.acts

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import works.windmill.design.R
import works.windmill.design.theme.Space
import works.windmill.design.theme.isTablet

// Where a person's first work lies, and the way to an account that keeps it.
@Composable
fun KeepLine(onKeep: () -> Unit, modifier: Modifier = Modifier) {
    val here = stringResource(R.string.only_here)
    // Two short words stay together at the end of a line. Where a language needs more of them, they break as they like.
    val said = stringResource(R.string.keep_it)
    val keep = if (said.count { it == ' ' } == 1) said.replace(' ', '\u00A0') else said
    val accent = SpanStyle(MaterialTheme.colorScheme.primary, fontWeight = MaterialTheme.typography.labelLarge.fontWeight)
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    Row(
        modifier
            .clip(MaterialTheme.shapes.medium)
            .clickable(role = Role.Button, onClick = onKeep)
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.line),
        Arrangement.spacedBy(Space.close),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(if (isTablet) R.drawable.tablet_android else R.drawable.smartphone), null, tint = quiet)
        Text(
            buildAnnotatedString {
                append("$here · ")
                withStyle(accent) { append(keep) }
            },
            color = quiet,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}
