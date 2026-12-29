package works.windmill.roadmap.details

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.navigationBarsPadding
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import works.windmill.design.R as Design
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.over.SheetHead
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.roadmap.AboutPage
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.BoardOrder
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapWork

// What a person seldom asks of a roadmap: its name, its guide and its kinds, the order of its steps, steps from elsewhere
// and a file of it, and its end. One that a step owns is named and deleted where that step stands.
@Composable
internal fun RoadmapDetails(
    roadmap: OpenRoadmap,
    about: RoadmapAbout,
    work: RoadmapWork,
    pages: RoadmapPages,
    onPaste: () -> Unit,
) {
    val open = pages.open
    val isOpen = open.about != null && open.about.page == null && open.details == null
    val export = roadmapExport(roadmap, work, onPlaced = pages::closeAbout)

    BottomSheet(isOpen, onClose = pages::closeAbout) {
        SheetHead(stringResource(R.string.roadmap_details))

        Column(Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding().padding(bottom = Space.side)) {
            if (!about.isOwned) {
                NameRow(roadmap.title.orEmpty(), work.store.limits.roadmapTitle) { name, onEnd ->
                    work.change(roadmap.id, RoadmapChange.Rename(name), onEnd)
                }
            }

            GuideRow(about.above.size) { pages.openAbout(AboutPage.Guide) }
            ActRow(R.string.kinds, Design.drawable.palette, leads = true) { pages.openAbout(AboutPage.Kinds) }
            OrderRow(open.order, pages::arrange)
            ActRow(R.string.paste_steps, Design.drawable.content_paste) {
                pages.closeAbout()
                onPaste()
            }
            ActRow(R.string.export, Design.drawable.upload_file, onTap = export)
            if (!about.isOwned) {
                ActRow(R.string.delete_roadmap, Design.drawable.delete, destroys = true) { work.askAboutRoadmap(roadmap.id) }
            }
        }
    }
}

@Composable
private fun NameRow(name: String, longest: Int, onWrite: WriteWords) {
    val focus = LocalFocusManager.current
    val label = @Composable { Text(stringResource(R.string.name), style = MaterialTheme.typography.bodyLarge) }
    val field = @Composable { modifier: Modifier, align: TextAlign ->
        WrittenField(
            name,
            stringResource(R.string.untitled_roadmap),
            MaterialTheme.typography.bodyLarge.copy(textAlign = align),
            longest,
            modifier,
            mayBeBlank = false,
            onNext = KeyboardActionHandler { focus.clearFocus() },
            onWrite = onWrite,
        )
    }

    ListRow(RowPlace.Bare, voice = RowVoice.Body) {
        if (largeText) {
            Column {
                label()
                field(Modifier, TextAlign.Start)
            }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.side), verticalAlignment = Alignment.CenterVertically) {
                label()
                field(Modifier.weight(1f), TextAlign.End)
            }
        }
    }
}

// The guides of the roadmaps above hold here too, which TalkBack counts.
@Composable
private fun GuideRow(above: Int, onTap: () -> Unit) {
    if (above == 0) return ActRow(R.string.guide, Design.drawable.book_2, leads = true, onTap = onTap)

    val says = counted(R.plurals.guides_and_from_above, above)
    ActRow(R.string.guides, Design.drawable.book_2, Modifier.semantics { contentDescription = says }, leads = true, onTap = onTap)
}

@Composable
private fun ActRow(
    title: Int,
    @DrawableRes symbol: Int,
    modifier: Modifier = Modifier,
    leads: Boolean = false,
    destroys: Boolean = false,
    onTap: () -> Unit,
) {
    val ink = if (destroys) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary

    ListRow(
        RowPlace.Bare,
        modifier,
        voice = RowVoice.Body,
        acts = RowActs(onTap),
        lead = { Icon(painterResource(symbol), contentDescription = null, tint = ink) },
        trail = if (leads) ({ Icon(painterResource(Design.drawable.chevron_right), contentDescription = null) }) else null,
    ) {
        Text(
            stringResource(title),
            color = if (destroys) ink else LocalContentColor.current,
            style = MaterialTheme.typography.bodyLarge,
        )
    }
}

@Composable
private fun OrderRow(order: BoardOrder, onPick: (BoardOrder) -> Unit) {
    var isOpen by rememberSaveable { mutableStateOf(false) }

    Box {
        ListRow(
            RowWords(stringResource(R.string.order), meta = stringResource(orderName(order))),
            voice = RowVoice.Body,
            place = RowPlace.Bare,
            acts = RowActs(onTap = { isOpen = true }),
            trail = { Icon(painterResource(Design.drawable.unfold_more), contentDescription = null) },
        )

        Menu(isOpen, onDismiss = { isOpen = false }, atEnd = true) {
            for (each in BoardOrder.entries) {
                MenuChoice(
                    stringResource(orderName(each)),
                    chosen = each == order,
                    onClick = {
                        isOpen = false
                        onPick(each)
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
