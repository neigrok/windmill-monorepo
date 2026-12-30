package works.windmill.roadmap.folders

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.pages.whileOpen
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.design.words.number
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.Middle
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.Folder
import works.windmill.roadmap.kept.ListedFolder
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.filed
import works.windmill.roadmap.lists.RoadmapRow

// What is open of folders goes on with the folders as they stand now, and closes with one that was deleted elsewhere. Only
// whoever was typing its name, or was asked about its end, is told of that.
@Composable
internal fun FoldersInSight(roadmaps: Roadmaps, work: RoadmapWork, pages: RoadmapPages, tell: (String) -> Unit) {
    val gone = stringResource(R.string.folder_deleted_elsewhere)

    LaunchedEffect(roadmaps) {
        val renamed = pages.open.list?.naming?.folder
        val asked = work.asked
        pages.follow(roadmaps)
        work.follow(roadmaps)

        val hasClosed = (renamed != null && pages.open.list?.naming == null) || (asked != null && work.asked == null)
        if (hasClosed) tell(gone)
    }
}

// The roadmaps of one folder, and at the foot a new one that is made in it.
@Composable
internal fun FolderPage(
    seen: Folder?,
    roadmaps: Roadmaps,
    open: String?,
    work: RoadmapWork,
    pages: RoadmapPages,
    onNew: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val standing = remember(roadmaps, seen) { seen?.let(roadmaps::standing)?.let { it to roadmaps.filed(it) } }
    val (folder, filed) = whileOpen(standing) ?: return
    val scroll = rememberLazyListState()

    RoomPage(
        bar = { TopBar(folder.name, lead = { BackButton(pages::closeFolder) }) { FolderMenu(folder, work, pages) } },
        foot = {
            Foot { Button(stringResource(R.string.new_roadmap), onNew, Modifier.fillMaxWidth(), symbol = Design.drawable.add) }
        },
        snackbar = snackbar,
    ) { inside ->
        if (filed.isEmpty()) {
            Middle(inside) {
                StatePage(
                    Design.drawable.folder,
                    stringResource(R.string.no_roadmaps_here_yet),
                    words = stringResource(R.string.make_or_move_one_here),
                )
            }
            return@RoomPage
        }

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            itemsIndexed(filed, key = { _, listing -> listing.id }) { at, listing ->
                RoadmapRow(listing, RowPlace.at(at, filed.size), isOpen = listing.id == open, work, pages, Modifier.animateItem())
            }
        }
    }
}

@Composable
private fun FolderMenu(folder: Folder, work: RoadmapWork, pages: RoadmapPages) {
    var isOpen by rememberSaveable { mutableStateOf(false) }

    Box {
        IconButton(Design.drawable.more_vert, stringResource(R.string.open_menu), onClick = { isOpen = true })
        FolderMenu(folder, isOpen, onClose = { isOpen = false }, work, pages)
    }
}

// The same from the folder's page and from its row.
@Composable
private fun FolderMenu(folder: Folder, isOpen: Boolean, onClose: () -> Unit, work: RoadmapWork, pages: RoadmapPages) {
    val pick = { act: () -> Unit ->
        onClose()
        act()
    }

    Menu(isOpen, onDismiss = onClose, atEnd = true) {
        MenuItem(stringResource(R.string.rename), onClick = { pick { pages.nameFolder(FolderNaming(folder)) } }, Design.drawable.edit)
        MenuItem(stringResource(R.string.guide), onClick = { pick { pages.openGuide(folder) } }, Design.drawable.book_2)

        MenuDivider()
        MenuItem(
            stringResource(R.string.delete_folder),
            onClick = { pick { work.askAboutFolder(folder) } },
            symbol = Design.drawable.delete,
            destroys = true,
        )
    }
}

// A folder among the roadmaps, with how many it holds. TalkBack says that as a sentence.
@Composable
internal fun FolderRow(listed: ListedFolder, place: RowPlace, work: RoadmapWork, pages: RoadmapPages, modifier: Modifier) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val folder = listed.folder
    val says = "${folder.name}, ${counted(R.plurals.count_of_roadmaps, listed.roadmaps)}"
    val rename = stringResource(R.string.rename)
    val guide = stringResource(R.string.guide)
    val delete = stringResource(R.string.delete_folder)

    Box(modifier) {
        ListRow(
            RowWords(folder.name, meta = number(listed.roadmaps), shortened = true),
            Modifier.semantics {
                contentDescription = says
                customActions = listOf(
                    CustomAccessibilityAction(rename) { pages.nameFolder(FolderNaming(folder)); true },
                    CustomAccessibilityAction(guide) { pages.openGuide(folder); true },
                    CustomAccessibilityAction(delete) { work.askAboutFolder(folder); true },
                )
            },
            voice = RowVoice.Body,
            place = place,
            acts = RowActs(
                onTap = { pages.openFolder(folder) },
                holdSays = stringResource(R.string.open_menu),
                onHold = { isMenuOpen = true },
                tapSays = stringResource(R.string.open),
            ),
            lead = { Icon(painterResource(Design.drawable.folder), contentDescription = null, tint = MaterialTheme.colorScheme.primary) },
            trail = { Icon(painterResource(Design.drawable.chevron_right), contentDescription = null, Modifier.size(20.dp)) },
        )

        FolderMenu(folder, isMenuOpen, onClose = { isMenuOpen = false }, work, pages)
    }
}
