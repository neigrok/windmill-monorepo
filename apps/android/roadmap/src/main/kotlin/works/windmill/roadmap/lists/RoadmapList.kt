package works.windmill.roadmap.lists

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.acts.SearchField
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.Swipe
import works.windmill.design.rows.SwipedRow
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.kept.Listing
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.areComing
import works.windmill.roadmap.progress
import works.windmill.roadmap.roadmapTitle

// Past this many the foot has a search.
private const val FIND_IS_NEEDED = 8

// What a person does with the list of all roadmaps.
class ListActs(
    val onOpen: (roadmap: String) -> Unit,
    val onNew: () -> Unit,
    val onDelete: (roadmap: String) -> Unit,
    val onFind: (String) -> Unit,
    val onBack: () -> Unit,
)

// Nothing that is here goes by the words, which is no answer while others `areComing`.
@Composable
internal fun NoneFound(words: String, areComing: Boolean) {
    val says = if (areComing) stringResource(R.string.still_syncing) else stringResource(R.string.no_roadmaps_match, words)
    StatePage(Design.drawable.search, says)
}

// Every roadmap, the last changed first, with the one that is open ticked.
@Composable
fun RoadmapListPage(roadmaps: Roadmaps, open: String?, words: String, acts: ListActs, snackbar: @Composable () -> Unit) {
    val scroll = rememberLazyListState()
    val hasSearch = roadmaps.listed.size > FIND_IS_NEEDED
    val looksFor = if (hasSearch) words.trim() else ""
    val found = remember(roadmaps, looksFor) { if (looksFor.isEmpty()) roadmaps.listed else roadmaps.find(looksFor) }

    RoomPage(
        bar = { TopBar(stringResource(R.string.all_roadmaps), lead = { BackButton(acts.onBack) }) },
        foot = {
            Foot {
                if (hasSearch) {
                    FindRoadmap(words, acts)
                } else {
                    Button(stringResource(R.string.new_roadmap), acts.onNew, Modifier.fillMaxWidth(), symbol = Design.drawable.add)
                }
            }
        },
        snackbar = snackbar,
    ) { inside ->
        if (found.isEmpty() && looksFor.isNotEmpty()) {
            Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) { NoneFound(looksFor, roadmaps.areComing) }
            return@RoomPage
        }

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            itemsIndexed(found, key = { _, listing -> listing.id }) { at, listing ->
                RoadmapRow(listing, RowPlace.at(at, found.size), isOpen = listing.id == open, acts, Modifier.animateItem())
            }
        }
    }
}

// While something is looked for, a cross stands where the plus was, and ends it.
@Composable
private fun FindRoadmap(words: String, acts: ListActs) {
    val typed = rememberTextFieldState(words)
    val find by rememberUpdatedState(acts.onFind)

    val focus = LocalFocusManager.current
    var isTyping by remember { mutableStateOf(false) }

    LaunchedEffect(typed) { snapshotFlow { typed.text.toString() }.collect { find(it) } }

    Row(horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
        SearchField(
            typed,
            stringResource(R.string.find_a_roadmap),
            Modifier.weight(1f).onFocusChanged { isTyping = it.hasFocus },
            clearSymbol = Design.drawable.cancel_filled,
        )
        if (typed.text.isEmpty() && !isTyping) {
            IconButton(Design.drawable.add, stringResource(R.string.new_roadmap), acts.onNew, style = IconButtonStyle.Neutral)
        } else {
            val end = {
                typed.clearText()
                focus.clearFocus()
            }
            IconButton(Design.drawable.close, stringResource(Design.string.close), end, style = IconButtonStyle.Neutral)
        }
    }
}

@Composable
private fun RoadmapRow(listing: Listing, place: RowPlace, isOpen: Boolean, acts: ListActs, modifier: Modifier) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val delete = stringResource(R.string.delete_roadmap)
    val askToDelete = { acts.onDelete(listing.id) }

    Box(modifier) {
        SwipedRow(
            place,
            fromStart = null,
            fromEnd = Swipe(stringResource(R.string.delete), Design.drawable.delete, destroys = true, act = askToDelete),
        ) {
            ListRow(
                RowWords(roadmapTitle(listing.title, listing.isOnItsWay), second = listing.counts?.let { progress(it) }, shortened = true),
                Modifier.heightIn(min = 72.dp).semantics {
                    selected = isOpen
                    customActions = listOf(CustomAccessibilityAction(delete) { askToDelete(); true })
                },
                voice = RowVoice.Body,
                place = place,
                acts = RowActs(
                    onTap = { acts.onOpen(listing.id) },
                    holdSays = stringResource(R.string.open_menu),
                    onHold = { isMenuOpen = true },
                ),
                ground = if (isOpen) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainerLow,
                trail = if (isOpen) ({ OpenTick() }) else null,
            )
        }

        Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, atEnd = true) {
            MenuItem(
                delete,
                onClick = {
                    isMenuOpen = false
                    askToDelete()
                },
                symbol = Design.drawable.delete,
                destroys = true,
            )
        }
    }
}

@Composable
private fun OpenTick() {
    Icon(painterResource(Design.drawable.check), contentDescription = null, tint = MaterialTheme.colorScheme.primary)
}
