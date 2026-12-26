package works.windmill.shell

import androidx.annotation.StringRes
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

// How light a person wants the app to be. The rooms keep their own colours in each.
enum class Appearance(@StringRes internal val words: Int) {
    Light(R.string.light),
    Dark(R.string.dark),
    System(R.string.system);

    val dark: Boolean
        @Composable get() = when (this) {
            Light -> false
            Dark -> true
            System -> isSystemInDarkTheme()
        }
}

// What is the person's and belongs to no room. A row comes with the step that gives it something to do. `kept` counts
// what this phone alone holds for a person who has not signed in.
@Composable
fun YouPage(
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    onAbout: () -> Unit,
    onBack: () -> Unit,
    kept: String? = null,
) {
    Scaffold(topBar = { TopBar(stringResource(R.string.you), lead = { BackButton(onBack) }) }) { bars ->
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(bars)
                .padding(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group)
                .wrapContentWidth()
                .widthIn(max = ColumnWidth)
                .fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            ThisPhone(kept)

            Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
                AppearanceRow(appearance, onAppearance)
                ListRow(
                    RowWords(stringResource(R.string.about_windmill)),
                    voice = RowVoice.Body,
                    place = RowPlace.Bottom,
                    acts = RowActs(onAbout),
                )
            }
        }
    }
}

// Whose rooms these are, as long as nobody has signed in: the phone's. In large text its picture goes, and the words
// have the whole width.
@Composable
private fun ThisPhone(kept: String?) {
    val tablet = LocalConfiguration.current.smallestScreenWidthDp >= 600
    val title = when {
        kept == null -> R.string.not_signed_in
        tablet -> R.string.only_on_this_device
        else -> R.string.only_on_this_phone
    }
    val picture = if (tablet) Design.drawable.tablet_android else Design.drawable.smartphone

    Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainerLow) {
        Row(
            Modifier
                .fillMaxWidth()
                .semantics(mergeDescendants = true) { }
                .padding(horizontal = Space.side, vertical = Space.line)
                .heightIn(min = 48.dp),
            horizontalArrangement = Arrangement.spacedBy(Space.side),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (!largeText) {
                Box(Modifier.size(48.dp), Alignment.Center) {
                    Icon(
                        painterResource(picture),
                        contentDescription = null,
                        Modifier.size(40.dp),
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            Column {
                Text(
                    stringResource(title),
                    color = MaterialTheme.colorScheme.onSurface,
                    style = MaterialTheme.typography.titleMedium,
                )
                kept?.let {
                    Text(
                        it,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }
        }
    }
}

@Composable
private fun AppearanceRow(appearance: Appearance, onAppearance: (Appearance) -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }

    Box {
        ListRow(
            RowWords(stringResource(R.string.appearance), second = stringResource(appearance.words)),
            voice = RowVoice.Body,
            place = RowPlace.Top,
            acts = RowActs(onTap = { open = true }),
            trail = {
                Icon(painterResource(Design.drawable.unfold_more), contentDescription = null, Modifier.size(20.dp))
            },
        )

        Box(Modifier.align(Alignment.BottomEnd).padding(end = Space.close, bottom = Space.hair)) {
            Menu(open, onDismiss = { open = false }, Modifier.widthIn(min = 160.dp), atEnd = true) {
                for (choice in Appearance.entries) {
                    MenuChoice(
                        stringResource(choice.words),
                        chosen = choice == appearance,
                        onClick = {
                            open = false
                            onAppearance(choice)
                        },
                    )
                }
            }
        }
    }
}
