package works.windmill.design.bars

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationItemColors
import androidx.compose.material3.ShortNavigationBar
import androidx.compose.material3.ShortNavigationBarItem
import androidx.compose.material3.Text
import androidx.compose.material3.WideNavigationRail
import androidx.compose.material3.WideNavigationRailItem
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.RESTING
import works.windmill.design.theme.Space

// One of a room's few places. Its symbol is filled while one is there.
@Immutable
class Tab(
    val name: String,
    @DrawableRes val symbol: Int,
    @DrawableRes val filledSymbol: Int,
    val badge: TabBadge? = null,
)

// How many things wait there, and how TalkBack says it.
@Immutable
class TabBadge(val count: Int, val says: String)

// At the foot of a window that is not a wide one.
@Composable
fun TabBar(tabs: List<Tab>, chosen: Int, onChoose: (Int) -> Unit, modifier: Modifier = Modifier) {
    val names = barNames(tabs)

    ShortNavigationBar(modifier, containerColor = MaterialTheme.colorScheme.surface) {
        tabs.forEachIndexed { index, tab ->
            ShortNavigationBarItem(
                selected = index == chosen,
                onClick = { onChoose(index) },
                icon = { TabSymbol(tab, lit = index == chosen) },
                label = { Text(tab.name, textAlign = TextAlign.Center, style = names) },
                colors = tabColours(),
            )
        }
    }
}

// At the side of a wide one, with the room's own symbol over it, on the line of the bar beside it.
@Composable
fun TabRail(
    tabs: List<Tab>,
    chosen: Int,
    onChoose: (Int) -> Unit,
    modifier: Modifier = Modifier,
    header: @Composable () -> Unit,
) {
    val width = railWidth(tabs)

    WideNavigationRail(
        modifier = modifier.widthIn(min = width),
        header = { Box(Modifier.size(width, 56.dp), Alignment.Center) { header() } },
        contentPadding = PaddingValues(top = Space.hair),
    ) {
        tabs.forEachIndexed { index, tab ->
            WideNavigationRailItem(
                selected = index == chosen,
                onClick = { onChoose(index) },
                icon = { TabSymbol(tab, lit = index == chosen) },
                label = {
                    Text(tab.name, Modifier.width(ItemWidth).wrapContentWidth(unbounded = true), softWrap = false)
                },
                railExpanded = false,
                modifier = Modifier.width(width),
                colors = tabColours(),
            )
        }
    }
}

// Each has an equal part of the window. A name breaks at a space alone, and where large text leaves no room for the
// longest word, all of them grow a little less, though never under what they are without it.
@Composable
private fun barNames(tabs: List<Tab>): TextStyle {
    val density = LocalDensity.current
    val ruler = rememberTextMeasurer()
    val style = MaterialTheme.typography.labelMedium
    val widest = tabs.flatMap { it.name.split(' ') }.maxOf { ruler.measure(it, style).size.width }
    val place = LocalWindowInfo.current.containerDpSize.width / tabs.size - Space.close
    val scale = with(density) { place.toPx() / widest }.coerceIn(minOf(1f, 1 / density.fontScale), 1f)

    return style.copy(fontSize = style.fontSize * scale, letterSpacing = style.letterSpacing * scale)
}

private val ItemWidth = 96.dp

// Material's rail and each of its items are as wide. A longer name stands out of its item, and ours widens to hold it.
@Composable
private fun railWidth(tabs: List<Tab>): Dp {
    val ruler = rememberTextMeasurer()
    val style = MaterialTheme.typography.labelMedium
    val widest = tabs.maxOf { ruler.measure(it.name, style).size.width }

    return maxOf(ItemWidth, with(LocalDensity.current) { widest.toDp() } + Space.close)
}

@Composable
private fun TabSymbol(tab: Tab, lit: Boolean) {
    BadgedBox(
        badge = {
            tab.badge?.let { badge ->
                Badge(Modifier.semantics { contentDescription = badge.says }) { Text(badge.count.toString()) }
            }
        },
    ) {
        Icon(painterResource(if (lit) tab.filledSymbol else tab.symbol), contentDescription = null)
    }
}

@Composable
private fun tabColours(): NavigationItemColors {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    return NavigationItemColors(
        selectedIconColor = MaterialTheme.colorScheme.primary,
        selectedTextColorTopIconPosition = MaterialTheme.colorScheme.onSurface,
        selectedTextColorStartIconPosition = MaterialTheme.colorScheme.onSurface,
        selectedIndicatorColor = MaterialTheme.colorScheme.primaryContainer,
        unselectedIconColor = quiet,
        unselectedTextColor = quiet,
        disabledIconColor = quiet.copy(alpha = RESTING),
        disabledTextColor = quiet.copy(alpha = RESTING),
    )
}
