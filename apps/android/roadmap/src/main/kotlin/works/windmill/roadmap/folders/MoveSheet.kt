package works.windmill.roadmap.folders

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import works.windmill.design.R as Design
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.SheetHead
import works.windmill.design.pages.whileOpen
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.chosenGround
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.listing

// Where a roadmap goes: into one of the folders, or into none, with the one it is in ticked. A tap moves it at once, and
// asks nothing, since it is moved back as easily.
@Composable
internal fun MoveSheet(roadmaps: Roadmaps, work: RoadmapWork, pages: RoadmapPages) {
    val moving = pages.open.list?.moving?.let(roadmaps::listing)
    val listing = whileOpen(moving) ?: return

    val file = { folder: String? ->
        pages.closeMoving()
        if (folder != listing.folder) work.file(listing.id, folder)
    }

    BottomSheet(isOpen = moving != null, onClose = pages::closeMoving) {
        SheetHead(stringResource(R.string.move_to_folder))

        LazyColumn(
            Modifier.weight(1f, fill = false),
            contentPadding = PaddingValues(start = Space.close, end = Space.close, bottom = Space.close),
        ) {
            items(roadmaps.folders, key = { it.folder.id }) { (folder) ->
                FolderChoice(folder.name, Design.drawable.folder, isChosen = folder.id == listing.folder) { file(folder.id) }
            }
            item("none") {
                FolderChoice(stringResource(R.string.no_folder), Design.drawable.inbox, isChosen = listing.folder == null) { file(null) }
            }
            item("new") {
                ListRow(
                    RowWords(stringResource(R.string.new_folder_and_more)),
                    Modifier.padding(top = Space.close),
                    voice = RowVoice.Body,
                    place = RowPlace.Bare,
                    acts = RowActs(onTap = { pages.nameFolder(FolderNaming(roadmap = listing.id)) }),
                    lead = { FolderSymbol(Design.drawable.create_new_folder) },
                )
            }
        }
    }
}

@Composable
private fun FolderChoice(name: String, @DrawableRes symbol: Int, isChosen: Boolean, onTap: () -> Unit) {
    ListRow(
        RowWords(name),
        Modifier.semantics {
            role = Role.RadioButton
            selected = isChosen
        },
        voice = RowVoice.Body,
        place = RowPlace.Bare,
        acts = RowActs(onTap),
        ground = chosenGround(isChosen),
        lead = { FolderSymbol(symbol) },
        trail = if (isChosen) ({ FolderSymbol(Design.drawable.check) }) else null,
    )
}

@Composable
private fun FolderSymbol(@DrawableRes symbol: Int) {
    Icon(painterResource(symbol), contentDescription = null, tint = MaterialTheme.colorScheme.primary)
}
