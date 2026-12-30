package works.windmill.gallery

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import works.windmill.design.R
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.over.MenuDivider
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

// Every sheet on a phone, to be looked at and touched, in any room's colours, by day and by night. The probe holds it
// and no release does, so its words are for us and stand in English alone.
class GalleryActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { Gallery() }
    }
}

@Composable
private fun Gallery() {
    var palette by remember { mutableStateOf(Palette.Shell) }
    var dark by remember { mutableStateOf(false) }
    var shown by remember { mutableStateOf<Sheet?>(null) }

    BackHandler(shown != null) { shown = null }

    WindmillTheme(palette, dark) {
        Scaffold(
            Modifier.imePadding(),
            topBar = {
                val back: (@Composable () -> Unit)? = shown?.let { { BackButton { shown = null } } }

                TopBar(shown?.name ?: "Gallery", line = palette.name, lead = back) {
                    Colours(palette, dark, onPalette = { palette = it }, onDark = { dark = it })
                }
            },
        ) { edges ->
            val takesWindow = shown?.window != null
            val page = if (takesWindow) {
                Modifier.padding(top = edges.calculateTopPadding())
            } else {
                Modifier.verticalScroll(rememberScrollState()).padding(edges)
            }

            Column(page) {
                shown?.content() ?: InColumn { Contents { shown = it } }
            }
        }
    }
}

@Composable
private fun Contents(onShow: (Sheet) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        sheets.forEachIndexed { index, sheet ->
            ListRow(
                RowWords(sheet.name),
                place = RowPlace.at(index, sheets.size),
                acts = RowActs(onTap = { onShow(sheet) }),
            )
        }
    }
}

@Composable
private fun Colours(palette: Palette, dark: Boolean, onPalette: (Palette) -> Unit, onDark: (Boolean) -> Unit) {
    var open by remember { mutableStateOf(false) }

    Box {
        IconButton(R.drawable.more_vert, "Colours", { open = true })

        Menu(open, onDismiss = { open = false }) {
            for (choice in Palette.entries) {
                MenuChoice(choice.name, chosen = choice == palette, onClick = { onPalette(choice) })
            }
            MenuDivider()
            MenuChoice("Day", chosen = !dark, onClick = { onDark(false) })
            MenuChoice("Night", chosen = dark, onClick = { onDark(true) })
        }
    }
}
