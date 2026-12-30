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
import works.windmill.design.rows.chosenGround
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.folders.FolderNaming
import works.windmill.roadmap.folders.FolderRow
import works.windmill.roadmap.kept.Folder
import works.windmill.roadmap.kept.Listing
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.areComing
import works.windmill.roadmap.kept.filed
import works.windmill.roadmap.progress
import works.windmill.roadmap.roadmapTitle

// Past this many the foot has a search.
private const val FIND_IS_NEEDED = 8

// Nothing that is here goes by the words, which is no answer while others `areComing`.
@Composable
internal fun NoneFound(words: String, areComing: Boolean) {
    val says = if (areComing) stringResource(R.string.still_syncing) else stringResource(R.string.no_roadmaps_match, words)
    StatePage(Design.drawable.search, says)
}

// The folders by name, and then the roadmaps in none, the last changed first, with the one that is open ticked. Whoever
// looks for a roadmap finds it in every folder, and reads which one it is in.
@Composable
internal fun RoadmapListPage(
    roadmaps: Roadmaps,
    open: String?,
    work: RoadmapWork,
    pages: RoadmapPages,
    onNew: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val words = pages.open.list?.words.orEmpty()
    val scroll = rememberLazyListState()
    val hasSearch = roadmaps.listed.size > FIND_IS_NEEDED
    val looksFor = if (hasSearch) words.trim() else ""

    val folders = if (looksFor.isEmpty()) roadmaps.folders else emptyList()
    val found = remember(roadmaps, looksFor) { if (looksFor.isEmpty()) roadmaps.filed(null) else roadmaps.find(looksFor) }

    RoomPage(
        bar = {
            TopBar(stringResource(R.string.all_roadmaps), lead = { BackButton(pages::closeList) }) {
                IconButton(
                    Design.drawable.create_new_folder,
                    stringResource(R.string.new_folder),
                    onClick = { pages.nameFolder(FolderNaming()) },
                )
            }
        },
        foot = {
            Foot {
                if (hasSearch) {
                    FindRoadmap(words, onFind = pages::findInList, onNew)
                } else {
                    Button(stringResource(R.string.new_roadmap), onNew, Modifier.fillMaxWidth(), symbol = Design.drawable.add)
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
            itemsIndexed(folders, key = { _, listed -> listed.folder.id }) { at, listed ->
                FolderRow(listed, RowPlace.at(at, folders.size), work, pages, Modifier.animateItem())
            }
            itemsIndexed(found, key = { _, listing -> listing.id }) { at, listing ->
                val apart = if (at == 0 && folders.isNotEmpty()) Modifier.padding(top = Space.side - RowGap) else Modifier
                val foundIn = if (looksFor.isEmpty()) null else roadmaps.folders.find { it.folder.id == listing.folder }

                RoadmapRow(
                    listing,
                    RowPlace.at(at, found.size),
                    isOpen = listing.id == open,
                    work,
                    pages,
                    Modifier.animateItem().then(apart),
                    foundIn?.folder,
                )
            }
        }
    }
}

// While something is looked for, a cross stands where the plus was, and ends it.
@Composable
private fun FindRoadmap(words: String, onFind: (String) -> Unit, onNew: () -> Unit) {
    val typed = rememberTextFieldState(words)
    val find by rememberUpdatedState(onFind)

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
            IconButton(Design.drawable.add, stringResource(R.string.new_roadmap), onNew, style = IconButtonStyle.Neutral)
        } else {
            val end = {
                typed.clearText()
                focus.clearFocus()
            }
            IconButton(Design.drawable.close, stringResource(Design.string.close), end, style = IconButtonStyle.Neutral)
        }
    }
}

// `foundIn` is the folder that the row says it is in, where nothing else on the page does.
@Composable
internal fun RoadmapRow(
    listing: Listing,
    place: RowPlace,
    isOpen: Boolean,
    work: RoadmapWork,
    pages: RoadmapPages,
    modifier: Modifier,
    foundIn: Folder? = null,
) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val counts = listing.counts?.let { progress(it) }
    val move = stringResource(R.string.move_to_folder)
    val chooseFolder = { pages.move(listing.id) }
    val delete = stringResource(R.string.delete_roadmap)
    val askToDelete = { work.askAboutRoadmap(listing.id) }

    Box(modifier) {
        SwipedRow(
            place,
            fromStart = Swipe(stringResource(R.string.move), Design.drawable.folder, act = chooseFolder),
            fromEnd = Swipe(stringResource(R.string.delete), Design.drawable.delete, destroys = true, act = askToDelete),
        ) {
            ListRow(
                RowWords(
                    roadmapTitle(listing.title, listing.isOnItsWay),
                    second = listOfNotNull(foundIn?.name, counts).joinToString(" · ").ifEmpty { null },
                    shortened = true,
                    secondWhole = foundIn != null,
                ),
                Modifier.heightIn(min = 72.dp).semantics {
                    selected = isOpen
                    customActions = listOf(
                        CustomAccessibilityAction(move) { chooseFolder(); true },
                        CustomAccessibilityAction(delete) { askToDelete(); true },
                    )
                },
                voice = RowVoice.Body,
                place = place,
                acts = RowActs(
                    onTap = {
                        pages.show(listing.id)
                        work.remember(listing.id)
                    },
                    holdSays = stringResource(R.string.open_menu),
                    onHold = { isMenuOpen = true },
                ),
                ground = chosenGround(isOpen),
                trail = if (isOpen) ({ OpenTick() }) else null,
            )
        }

        Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, atEnd = true) {
            MenuItem(
                move,
                onClick = {
                    isMenuOpen = false
                    chooseFolder()
                },
                symbol = Design.drawable.folder,
            )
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
