package works.windmill.roadmap.details

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.Swipe
import works.windmill.design.rows.SwipedRow
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.colour
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.KindKey
import works.windmill.roadmap.kept.LegendKind
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kindName
import works.windmill.roadmap.number
import works.windmill.roadmap.roadmapTitle

// The kinds of a roadmap, each with how many steps wear it, and a page of its own. One that no step wears can be deleted,
// by a swipe or while the list is edited.
@Composable
internal fun KindsPage(roadmap: OpenRoadmap, about: RoadmapAbout, work: RoadmapWork, pages: RoadmapPages, snackbar: @Composable () -> Unit) {
    val scroll = rememberLazyListState()
    var isEditing by rememberSaveable { mutableStateOf(false) }
    var asked by remember { mutableStateOf<LegendKind?>(null) }

    val add = { hue: Hue ->
        work.change(roadmap.id, RoadmapChange.MakeKind(hue)) { isMade ->
            if (isMade) pages.openKind(KindKey(id = null, hue), isNew = true)
        }
    }

    RoomPage(
        bar = {
            TopBar(stringResource(R.string.kinds), line = roadmapTitle(roadmap.title), lead = { BackButton(pages::closeAboutPage) }) {
                if (isEditing) {
                    IconButton(Design.drawable.check, stringResource(R.string.stop_editing), onClick = { isEditing = false })
                } else {
                    Button(stringResource(R.string.edit_kinds_list), { isEditing = true }, style = ButtonStyle.Text, size = ButtonSize.Small)
                }
            }
        },
        snackbar = snackbar,
    ) { inside ->
        val rows = about.kinds.size + if (about.nextHue == null) 0 else 1

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            itemsIndexed(about.kinds, key = { _, kind -> kind.id ?: kind.kind.hue }) { at, kind ->
                KindRow(
                    kind,
                    RowPlace.at(at, rows),
                    isEditing,
                    onOpen = { pages.openKind(kind.key) },
                    onDelete = { asked = kind }.takeIf { kind.isRemovable },
                )
            }
            about.nextHue?.let { hue -> item("add") { AddRow(RowPlace.at(rows - 1, rows), onTap = { add(hue) }) } }

            val rule = when {
                isEditing && about.kinds.any { !it.isRemovable } -> R.string.worn_kinds_stay
                about.nextHue == null -> R.string.up_to_six_kinds
                else -> null
            }
            rule?.let { item("rule") { Rule(stringResource(it)) } }
        }
    }

    asked?.let { kind ->
        DeletionOfKind(
            kindName(kind.kind),
            onNo = { asked = null },
            onYes = {
                asked = null
                kind.id?.let { work.change(roadmap.id, RoadmapChange.DeleteKind(it)) }
            },
        )
    }
}

@Composable
private fun KindRow(kind: LegendKind, place: RowPlace, isEditing: Boolean, onOpen: () -> Unit, onDelete: (() -> Unit)?) {
    val delete = stringResource(R.string.delete_kind)

    SwipedRow(place, fromStart = null, fromEnd = onDelete?.let { Swipe(delete, Design.drawable.delete, destroys = true, act = it) }) {
        ListRow(
            RowWords(kindName(kind.kind), second = kind.description.ifEmpty { null }, meta = number(kind.steps)),
            Modifier.semantics { customActions = listOfNotNull(onDelete?.let { CustomAccessibilityAction(delete) { it(); true } }) },
            voice = RowVoice.Body,
            place = place,
            acts = RowActs(onOpen),
            lead = { Icon(painterResource(Design.drawable.disc), contentDescription = null, tint = kind.kind.hue.colour) },
            trail = {
                if (isEditing && onDelete != null) {
                    IconButton(Design.drawable.delete, stringResource(R.string.delete_question, kindName(kind.kind)), onDelete)
                } else {
                    Icon(painterResource(Design.drawable.chevron_right), contentDescription = null)
                }
            },
        )
    }
}

@Composable
private fun AddRow(place: RowPlace, onTap: () -> Unit) {
    val ink = MaterialTheme.colorScheme.primary

    ListRow(
        place,
        voice = RowVoice.Body,
        acts = RowActs(onTap),
        lead = { Icon(painterResource(Design.drawable.add), contentDescription = null, tint = ink) },
    ) { Text(stringResource(R.string.add_kind), color = ink, style = MaterialTheme.typography.bodyLarge) }
}

@Composable
private fun Rule(words: String) {
    Text(
        words,
        Modifier.padding(horizontal = Space.side, vertical = Space.close),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodySmall,
    )
}

@Composable
private fun DeletionOfKind(name: String, onNo: () -> Unit, onYes: () -> Unit) {
    Dialog(
        title = stringResource(R.string.delete_question, name),
        yes = Answer(stringResource(R.string.delete_kind), destroys = true, act = onYes),
        onNo = onNo,
        text = stringResource(R.string.deletion_is_final),
        no = stringResource(R.string.leave_it),
    )
}
