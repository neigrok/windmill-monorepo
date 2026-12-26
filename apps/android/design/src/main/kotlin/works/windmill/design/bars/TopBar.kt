package works.windmill.design.bars

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import works.windmill.design.R
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

// Material's own bar has one height, and cuts words that outgrow it. This one has the same measures and grows.
// The name is what gives way when there is no room, never an action, and in large text it has a second line first. A
// name that opens a list wears a small arrow, and a page that has none is known by what leads the bar.
@Composable
fun TopBar(
    title: String? = null,
    modifier: Modifier = Modifier,
    line: String? = null,
    onTitle: (() -> Unit)? = null,
    lead: (@Composable () -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surface)
            .semantics { isTraversalGroup = true }
            .windowInsetsPadding(TopAppBarDefaults.windowInsets)
            .heightIn(min = 64.dp)
            .padding(Space.hair),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        lead?.invoke()

        Box(
            Modifier
                .weight(1f)
                .padding(start = if (lead == null) Space.line else Space.hair, end = Space.close),
        ) {
            if (title != null) Title(title, line, onTitle)
        }

        actions()
    }
}

@Composable
private fun Title(title: String, line: String?, onTitle: (() -> Unit)?) {
    val lines = if (largeText) 2 else 1

    Column(
        verticalArrangement = Arrangement.Center,
        modifier = Modifier
            .fillMaxWidth()
            .then(if (onTitle == null) Modifier else Modifier.opening(onTitle))
            .semantics(mergeDescendants = true) { heading() },
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                title,
                modifier = Modifier.weight(1f, fill = false),
                color = MaterialTheme.colorScheme.onSurface,
                overflow = TextOverflow.Ellipsis,
                maxLines = lines,
                style = MaterialTheme.typography.titleLarge,
            )
            if (onTitle != null) {
                Icon(
                    painterResource(R.drawable.keyboard_arrow_down),
                    contentDescription = null,
                    modifier = Modifier.size(20.dp),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        if (line != null) {
            Text(
                line,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                overflow = TextOverflow.Ellipsis,
                maxLines = lines,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

@Composable
private fun Modifier.opening(onClick: () -> Unit): Modifier = this
    .clip(MaterialTheme.shapes.medium)
    .clickable(role = Role.Button, onClick = onClick)
    .heightIn(min = 48.dp)

// The ways out of a page that are not the system's: back to the page beneath, and closed without an answer.
@Composable
fun BackButton(onClick: () -> Unit) = IconButton(R.drawable.arrow_back, stringResource(R.string.back), onClick)

@Composable
fun CloseButton(onClick: () -> Unit) = IconButton(R.drawable.close, stringResource(R.string.close), onClick)
