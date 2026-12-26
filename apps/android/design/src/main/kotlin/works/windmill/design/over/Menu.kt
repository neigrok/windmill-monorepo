package works.windmill.design.over

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.DropdownMenuGroup
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.DropdownMenuPopup
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.SelectableDropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import works.windmill.design.R
import works.windmill.design.theme.Space

// Opens under what stands around it: a title, three dots, a row held.
@Composable
fun Menu(
    open: Boolean,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    items: @Composable ColumnScope.() -> Unit,
) {
    DropdownMenuPopup(open, onDismiss, modifier) {
        DropdownMenuGroup(
            shapes = MenuDefaults.groupShapes(MaterialTheme.shapes.medium, MaterialTheme.shapes.medium),
            containerColor = MaterialTheme.colorScheme.surfaceContainer,
            contentPadding = PaddingValues(vertical = Space.hair),
            content = items,
        )
    }
}

// Something to do. What destroys stands last, after a MenuDivider where the menu is long.
@Composable
fun MenuItem(
    words: String,
    onClick: () -> Unit,
    @DrawableRes symbol: Int? = null,
    line: String? = null,
    destroys: Boolean = false,
) {
    val ink = if (destroys) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface

    DropdownMenuItem(
        onClick = onClick,
        text = { Label(words) },
        shape = MaterialTheme.shapes.small,
        leadingIcon = symbol?.let { { Icon(painterResource(it), contentDescription = null) } },
        supportingText = line?.let { { Line(it) } },
        colors = MenuDefaults.itemColors(textColor = ink, leadingIconColor = ink),
        contentPadding = itemPadding(line),
    )
}

// One of several, of which one holds. It is lit and ticked, so that colour never says it alone.
@Composable
fun MenuChoice(
    words: String,
    chosen: Boolean,
    onClick: () -> Unit,
    @DrawableRes symbol: Int? = null,
    line: String? = null,
) {
    val ink = MaterialTheme.colorScheme.onSurface
    val shape = MaterialTheme.shapes.small

    SelectableDropdownMenuItem(
        selected = chosen,
        onClick = onClick,
        text = { Label(words) },
        shapes = MenuDefaults.itemShapes(shape, shape),
        leadingIcon = symbol?.let { { Icon(painterResource(it), contentDescription = null) } },
        trailingContent = if (chosen) ({ Tick() }) else null,
        supportingText = line?.let { { Line(it) } },
        colors = MenuDefaults.selectableItemColors(
            textColor = ink,
            leadingIconColor = ink,
            containerColor = Color.Transparent,
            selectedTextColor = ink,
            selectedLeadingIconColor = ink,
            selectedTrailingContentColor = ink,
            selectedContainerColor = MaterialTheme.colorScheme.primaryContainer,
        ),
        contentPadding = itemPadding(line),
    )
}

@Composable
fun MenuDivider() = HorizontalDivider(Modifier.padding(horizontal = Space.side, vertical = Space.close))

@Composable
private fun Label(words: String) = Text(words, style = MaterialTheme.typography.bodyLarge)

@Composable
private fun Line(words: String) {
    Text(words, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
}

@Composable
private fun Tick() = Icon(painterResource(R.drawable.check), contentDescription = null, Modifier.size(20.dp))

// 48 dp with one line and 56 with two, of which Material adds 4 around the second.
private fun itemPadding(line: String?) = PaddingValues(
    horizontal = Space.line,
    vertical = if (line == null) 12.dp else 6.dp,
)
