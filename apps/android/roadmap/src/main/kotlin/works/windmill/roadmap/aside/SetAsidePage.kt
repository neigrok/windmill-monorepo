package works.windmill.roadmap.aside

import android.content.ClipData
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.counted
import works.windmill.roadmap.isPhone
import works.windmill.roadmap.kept.AsideChange
import works.windmill.roadmap.kept.AsideDeed
import works.windmill.roadmap.kept.AsideGroup
import works.windmill.roadmap.kept.AsideReason
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.roadmapTitle

// Changes that a person is asked about, as the list showed them then. What comes to one of them meanwhile is not discarded.
private class Asked(val roadmaps: Roadmaps, val changes: Set<String>)

// What a person wrote that no roadmap holds, by its roadmap and why, to be copied out or discarded. It closes once nothing
// is left in it.
@Composable
internal fun SetAsidePage(roadmaps: Roadmaps, work: RoadmapWork, onClose: () -> Unit, snackbar: @Composable () -> Unit) {
    val scroll = rememberLazyListState()
    var asked by remember { mutableStateOf<Asked?>(null) }
    val groups = roadmaps.setAside

    LaunchedEffect(groups.isEmpty()) { if (groups.isEmpty()) onClose() }

    RoomPage(
        bar = { TopBar(stringResource(R.string.set_aside_title), lead = { CloseButton(onClose) }) },
        snackbar = snackbar,
    ) { inside ->
        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.group),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            for (group in groups) group(group, onDiscard = { asked = Asked(roadmaps, setOf(it)) })
            if (groups.isNotEmpty()) {
                item("discard all") {
                    DiscardAll { asked = Asked(roadmaps, groups.flatMap(AsideGroup::changes).map(AsideChange::id).toSet()) }
                }
            }
        }
    }

    asked?.let { about ->
        val isOne = about.changes.size == 1
        val leaves = when {
            isOne && isPhone() -> R.string.one_removed_from_phone
            isOne -> R.string.one_removed_from_device
            isPhone() -> R.string.removed_from_phone
            else -> R.string.removed_from_device
        }

        Dialog(
            title = counted(R.plurals.discard_set_aside_question, about.changes.size),
            yes = Answer(stringResource(if (isOne) R.string.discard_change else R.string.discard_all), destroys = true) {
                asked = null
                work.discard(about.roadmaps, about.changes)
            },
            onNo = { asked = null },
            text = stringResource(leaves),
            no = stringResource(Design.string.cancel),
        )
    }
}

private fun LazyListScope.group(group: AsideGroup, onDiscard: (change: String) -> Unit) {
    val first = group.changes.first().id

    item("$first head") {
        val name = group.roadmap
        if (name == null) Spacer(Modifier.height(Space.side)) else SectionHead(roadmapTitle(name.ifBlank { null }), voice = HeadVoice.Quiet)
    }
    itemsIndexed(group.changes, key = { _, change -> change.id }) { at, change ->
        ChangeRow(change, RowPlace.at(at, group.changes.size), onDiscard = { onDiscard(change.id) }, Modifier.animateItem())
    }
    item("$first reason") { Why(group.reason) }
}

@Composable
private fun ChangeRow(change: AsideChange, place: RowPlace, onDiscard: () -> Unit, modifier: Modifier) {
    ListRow(
        RowWords(change.title, second = words(change.deed)),
        modifier,
        voice = RowVoice.Body,
        place = place,
        trail = { ChangeMenu(change, onDiscard) },
    )
}

@Composable
private fun ChangeMenu(change: AsideChange, onDiscard: () -> Unit) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var isOpen by rememberSaveable { mutableStateOf(false) }

    Box {
        IconButton(Design.drawable.more_vert, stringResource(R.string.more), onClick = { isOpen = true })

        Menu(isOpen, onDismiss = { isOpen = false }, atEnd = true) {
            MenuItem(
                stringResource(R.string.copy_change),
                onClick = {
                    isOpen = false
                    scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", change.words))) }
                },
                symbol = Design.drawable.content_copy,
            )
            MenuItem(
                stringResource(R.string.discard_change),
                onClick = {
                    isOpen = false
                    onDiscard()
                },
                symbol = Design.drawable.delete,
                destroys = true,
            )
        }
    }
}

@Composable
private fun DiscardAll(onTap: () -> Unit) {
    ListRow(RowPlace.Alone, Modifier.padding(top = Space.side), voice = RowVoice.Body, acts = RowActs(onTap)) {
        Text(stringResource(R.string.discard_all), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyLarge)
    }
}

@Composable
private fun Why(reason: AsideReason) {
    val says = when (reason) {
        AsideReason.RoadmapDeleted -> R.string.deleted_elsewhere
        AsideReason.RoadmapFull -> R.string.reached_its_limit
        AsideReason.AccessEnded -> R.string.access_ended
        AsideReason.NoteTooLong -> R.string.combined_note_too_long
        AsideReason.StepDeleted -> R.string.step_deleted_elsewhere
    }

    Text(
        stringResource(says),
        Modifier.padding(horizontal = Space.side, vertical = Space.close),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodySmall,
    )
}

@Composable
private fun words(deed: AsideDeed): String = stringResource(
    when (deed) {
        AsideDeed.NewStep -> R.string.new_step
        AsideDeed.StepEdited -> R.string.step_edited
        AsideDeed.NewKind -> R.string.new_kind
        AsideDeed.KindEdited -> R.string.kind_edited
        AsideDeed.RoadmapRenamed -> R.string.roadmap_renamed
        AsideDeed.GuideEdited -> R.string.guide_edited
        AsideDeed.NewSubtask -> R.string.new_subtask
        AsideDeed.SubtaskEdited -> R.string.subtask_edited
        AsideDeed.NewLink -> R.string.new_link
        AsideDeed.LinkEdited -> R.string.link_edited
        AsideDeed.NoteEdited -> R.string.note_edited
    },
)
