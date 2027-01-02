package works.windmill.roadmap.details

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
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
import works.windmill.design.theme.Space
import works.windmill.roadmap.AboutPage
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.BoardOrder
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapWork

// What a person seldom asks of a roadmap: its name and its folder, once there is one, its guide, its kinds and what happened
// in it, the order of its steps, steps from elsewhere and a file of it, and its end. One that a step owns is named and
// deleted where that step stands, and is wherever its roadmap is.
@Composable
internal fun RoadmapDetails(
    roadmap: OpenRoadmap,
    about: RoadmapAbout,
    work: RoadmapWork,
    pages: RoadmapPages,
    onPaste: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val focus = LocalFocusManager.current
    val scroll = rememberScrollState()
    val export = roadmapExport(roadmap, work)

    RoomPage(bar = { TopBar(stringResource(R.string.roadmap_details), lead = { BackButton(pages::closeAboutPage) }) }, snackbar = snackbar) { inside ->
        Column(
            Modifier.fillMaxSize().padding(inside).verticalScroll(scroll).padding(Space.side, Space.close, Space.side, Space.side),
            Arrangement.spacedBy(Space.side),
        ) {
            if (!about.isOwned) {
                WrittenField(
                    roadmap.title.orEmpty(),
                    stringResource(R.string.name),
                    work.store.limits.roadmapTitle,
                    mayBeBlank = false,
                    onNext = KeyboardActionHandler { focus.clearFocus() },
                ) { name, onEnd -> work.change(roadmap.id, RoadmapChange.Rename(name), onEnd) }
            }

            if (about.folders.isNotEmpty()) {
                ChoiceRow(
                    R.string.folder,
                    choices = about.folders.map { it.id to it.name } + (null to stringResource(R.string.no_folder)),
                    chosen = about.folder,
                ) { work.change(roadmap.id, RoadmapChange.File(it)) }
            }

            Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
                GuideRow(about.above.size) { pages.openAbout(AboutPage.Guide) }
                ActRow(R.string.kinds, Design.drawable.palette, RowPlace.Middle) { pages.openAbout(AboutPage.Kinds) }
                ActRow(R.string.activity, Design.drawable.history, RowPlace.Bottom) { pages.openAbout(AboutPage.Activity) }
            }

            ChoiceRow(R.string.order, BoardOrder.entries.map { it to stringResource(orderName(it)) }, pages.open.order, pages::arrange)

            Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
                ActRow(R.string.paste_steps, Design.drawable.content_paste, RowPlace.Top) {
                    pages.closeAbout()
                    onPaste()
                }
                ActRow(R.string.export, Design.drawable.upload_file, RowPlace.Bottom, onTap = export)
            }

            if (!about.isOwned) {
                ActRow(R.string.delete_roadmap, Design.drawable.delete, RowPlace.Alone, destroys = true) {
                    work.askAboutRoadmap(roadmap.id)
                }
            }
        }
    }
}

// The guides of the roadmaps above hold here too, which TalkBack counts.
@Composable
private fun GuideRow(above: Int, onTap: () -> Unit) {
    if (above == 0) return ActRow(R.string.guide, Design.drawable.book_2, RowPlace.Top, onTap = onTap)

    val says = counted(R.plurals.guides_and_from_above, above)
    ActRow(R.string.guides, Design.drawable.book_2, RowPlace.Top, Modifier.semantics { contentDescription = says }, onTap = onTap)
}

@Composable
private fun ActRow(
    title: Int,
    @DrawableRes symbol: Int,
    place: RowPlace,
    modifier: Modifier = Modifier,
    destroys: Boolean = false,
    onTap: () -> Unit,
) {
    val colours = MaterialTheme.colorScheme

    ListRow(
        place,
        modifier,
        voice = RowVoice.Body,
        acts = RowActs(onTap),
        lead = {
            Icon(painterResource(symbol), contentDescription = null, tint = if (destroys) colours.error else colours.onSurfaceVariant)
        },
    ) {
        Text(
            stringResource(title),
            color = if (destroys) colours.error else LocalContentColor.current,
            style = MaterialTheme.typography.bodyLarge,
        )
    }
}

// Says what is chosen, and opens on all there is to choose from.
@Composable
private fun <T> ChoiceRow(title: Int, choices: List<Pair<T, String>>, chosen: T, onPick: (T) -> Unit) {
    var isOpen by rememberSaveable { mutableStateOf(false) }

    Box {
        ListRow(
            RowWords(stringResource(title), second = choices.find { (choice) -> choice == chosen }?.second),
            voice = RowVoice.Body,
            place = RowPlace.Alone,
            acts = RowActs(onTap = { isOpen = true }),
            trail = { Icon(painterResource(Design.drawable.unfold_more), contentDescription = null) },
        )

        Menu(isOpen, onDismiss = { isOpen = false }, minWidth = 216.dp, atEnd = true) {
            for ((choice, name) in choices) {
                MenuChoice(
                    name,
                    chosen = choice == chosen,
                    onClick = {
                        isOpen = false
                        if (choice != chosen) onPick(choice)
                    },
                )
            }
        }
    }
}

private fun orderName(order: BoardOrder): Int = when (order) {
    BoardOrder.Nearest -> R.string.roadmap_order
    BoardOrder.Newest -> R.string.newest_first
    BoardOrder.Oldest -> R.string.oldest_first
}
