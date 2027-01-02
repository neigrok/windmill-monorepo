package works.windmill.design.over

import android.view.WindowManager.LayoutParams
import androidx.annotation.DrawableRes
import androidx.collection.intListOf
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenuGroup
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.DropdownMenuPopup
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorPosition
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.SelectableDropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.takeOrElse
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import works.windmill.design.R
import works.windmill.design.theme.RESTING
import works.windmill.design.theme.Space

// Opens under what stands around it: a title, three dots, a row held. The choices of a row open under its end.
@Composable
fun Menu(
    open: Boolean,
    onDismiss: () -> Unit,
    minWidth: Dp = 224.dp,
    atEnd: Boolean = false,
    items: @Composable ColumnScope.() -> Unit,
) {
    val place = if (atEnd) UnderTheEnd else MenuAnchorPosition.Below

    if (open) Glass(onTap = onDismiss)

    DropdownMenuPopup(
        open,
        onDismiss,
        Modifier.widthIn(min = minWidth),
        MenuDefaults.rememberDropdownMenuPopupPositionProvider(place),
        OverGlass,
    ) {
        DropdownMenuGroup(
            shapes = MenuDefaults.groupShapes(MaterialTheme.shapes.medium, MaterialTheme.shapes.medium),
            containerColor = MaterialTheme.colorScheme.surfaceContainer,
            contentPadding = PaddingValues(vertical = Space.hair),
        ) {
            // One that is longer than the window scrolls.
            Column(Modifier.verticalScroll(rememberScrollState()), content = items)
        }
    }
}

// Material's own would open to the right of a row's end, where a wide window has room for it.
private val UnderTheEnd = MenuAnchorPosition.Custom(
    xCandidates = { intListOf(anchorBounds.right - menuSize.width) },
    yCandidates = { intListOf(anchorBounds.bottom, anchorBounds.top - menuSize.height) },
)

// Material's menu closes as soon as a finger comes down beside it. Where that finger begins the gesture of Back, no menu
// is left for it to close: it takes the page away too, and on Android 17 the app crashes. So the menu leaves alone what
// is beside it, and glass under it waits there for a whole tap.
private val OverGlass = PopupProperties(flags = LayoutParams.FLAG_NOT_TOUCH_MODAL, dismissOnClickOutside = false)

@Composable
private fun Glass(onTap: () -> Unit) {
    val tapped by rememberUpdatedState(onTap)

    Popup(OverTheWholeWindow) {
        Box(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { tapped() } })
    }
}

private object OverTheWholeWindow : PopupPositionProvider {
    override fun calculatePosition(
        anchorBounds: IntRect,
        windowSize: IntSize,
        layoutDirection: LayoutDirection,
        popupContentSize: IntSize,
    ) = IntOffset.Zero
}

// Something to do. Its symbol may have a colour of its own, where the choice is a colour. What destroys stands last, after a MenuDivider where the menu is long.
@Composable
fun MenuItem(
    words: String,
    onClick: () -> Unit,
    @DrawableRes symbol: Int? = null,
    line: String? = null,
    destroys: Boolean = false,
    enabled: Boolean = true,
    tint: Color = Color.Unspecified,
) {
    val ink = if (destroys) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface

    DropdownMenuItem(
        onClick = onClick,
        text = { Label(words) },
        shape = MaterialTheme.shapes.small,
        modifier = Modifier.alpha(if (enabled) 1f else RESTING),
        enabled = enabled,
        leadingIcon = symbol?.let { { Icon(painterResource(it), contentDescription = null) } },
        supportingText = line?.let { { Line(it) } },
        colors = MenuDefaults.itemColors(
            textColor = ink,
            leadingIconColor = tint.takeOrElse { ink },
            disabledTextColor = ink,
            disabledLeadingIconColor = ink,
        ),
        contentPadding = itemPadding(line),
    )
}

// One of several, of which one holds. It is lit and ticked, so that colour never says it alone, and a long menu opens on it.
@Composable
fun MenuChoice(
    words: String,
    chosen: Boolean,
    onClick: () -> Unit,
    @DrawableRes symbol: Int? = null,
    line: String? = null,
    tint: Color = Color.Unspecified,
) {
    val ink = MaterialTheme.colorScheme.onSurface
    val shape = MaterialTheme.shapes.small
    val place = remember { BringIntoViewRequester() }

    LaunchedEffect(Unit) { if (chosen) place.bringIntoView() }

    SelectableDropdownMenuItem(
        selected = chosen,
        onClick = onClick,
        modifier = Modifier.bringIntoViewRequester(place),
        text = { Label(words) },
        shapes = MenuDefaults.itemShapes(shape, shape),
        leadingIcon = symbol?.let { { Icon(painterResource(it), contentDescription = null) } },
        trailingContent = if (chosen) ({ Tick() }) else null,
        supportingText = line?.let { { Line(it) } },
        colors = MenuDefaults.selectableItemColors(
            textColor = ink,
            leadingIconColor = tint.takeOrElse { ink },
            containerColor = Color.Transparent,
            selectedTextColor = ink,
            selectedLeadingIconColor = tint.takeOrElse { ink },
            selectedTrailingContentColor = ink,
            selectedContainerColor = MaterialTheme.colorScheme.primaryContainer,
        ),
        contentPadding = itemPadding(line),
    )
}

// What the choices beneath it are about.
@Composable
fun MenuHead(words: String) {
    Text(
        words,
        modifier = Modifier.padding(horizontal = Space.side, vertical = Space.line).semantics { heading() },
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.labelLarge,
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
