package works.windmill.gym

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.material3.Scaffold
import androidx.compose.material3.ShortNavigationBarDefaults
import androidx.compose.material3.WideNavigationRailDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.design.bars.Tab
import works.windmill.design.bars.TabBar
import works.windmill.design.bars.TabRail
import works.windmill.design.bars.TopBar
import works.windmill.design.pages.PageStack
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.wideWindow

private enum class GymTab(@StringRes val title: Int, @DrawableRes val symbol: Int, @DrawableRes val filledSymbol: Int) {
    Routines(R.string.routines, Design.drawable.list_alt, Design.drawable.list_alt_filled),
    Log(R.string.the_log, Design.drawable.calendar_month, Design.drawable.calendar_month_filled),
    Coach(R.string.coach, Design.drawable.forum, Design.drawable.forum_filled),
}

// Three places, named at the foot, or at the side of a wide window. The routines are the first: Back leads to them from
// the other two, and from them out of the room. What stands in each comes with steps 10, 13 and 27 of android.md §12.
@Composable
fun GymRoom(menu: @Composable () -> Unit) {
    var chosen by rememberSaveable { mutableIntStateOf(GymTab.Routines.ordinal) }
    val tabs = GymTab.entries.map { Tab(stringResource(it.title), it.symbol, it.filledSymbol) }
    val wide = wideWindow

    Row {
        if (wide) TabRail(tabs, chosen, onChoose = { chosen = it }, header = menu)

        Column(Modifier.weight(1f)) {
            val besideTabs = if (wide) {
                WideNavigationRailDefaults.windowInsets.only(WindowInsetsSides.Start)
            } else {
                ShortNavigationBarDefaults.windowInsets.only(WindowInsetsSides.Bottom)
            }

            PageStack(
                pages = listOf(GymTab.Routines, GymTab.entries[chosen]).distinct(),
                onBack = { chosen = GymTab.Routines.ordinal },
                modifier = Modifier.weight(1f).consumeWindowInsets(besideTabs),
            ) { tab ->
                Scaffold(
                    modifier = Modifier.wrapContentWidth().widthIn(max = ColumnWidth),
                    topBar = { TopBar(stringResource(tab.title), lead = if (wide) null else menu) },
                ) { }
            }

            if (!wide) TabBar(tabs, chosen, onChoose = { chosen = it })
        }
    }
}
