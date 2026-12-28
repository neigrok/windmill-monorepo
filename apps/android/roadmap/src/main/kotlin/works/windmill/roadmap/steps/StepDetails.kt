package works.windmill.roadmap.steps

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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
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
import works.windmill.roadmap.StepList
import works.windmill.roadmap.board.openedLine
import works.windmill.roadmap.colour
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.PlacedStep
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepEdit
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kindName
import works.windmill.roadmap.number
import works.windmill.roadmap.roadmapTitle
import works.windmill.roadmap.stepTitle

// What a step is, apart from its texts: its name, its kind, the steps on both of its sides and its links. What is picked is
// written at once. The name waits for the tick, or stays unsaved on the step's page.
@Composable
fun StepDetails(step: String, roadmap: OpenRoadmap, work: RoadmapWork, pages: RoadmapPages) {
    val edit = openStep(roadmap, step, work, onGone = { pages.forgetStep(step) })
    val details = pages.open.details
    val isOpen = details != null && details.list == null && pages.open.about == null
    var closesWhenSaved by remember { mutableStateOf(false) }

    LaunchedEffect(closesWhenSaved, edit.isSaving) {
        if (!closesWhenSaved || edit.isSaving) return@LaunchedEffect
        closesWhenSaved = false
        if (!edit.isUnsaved) pages.closeDetails()
    }

    val save = {
        if (edit.name.text.isBlank()) edit.name.letGo()
        edit.saveName()
        closesWhenSaved = true
    }

    BottomSheet(isOpen, onClose = pages::closeDetails) {
        SheetHead(stringResource(R.string.details)) {
            IconButton(Design.drawable.check, stringResource(R.string.save_words), save, enabled = !edit.isSaving)
        }

        Column(Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding().padding(bottom = Space.side)) {
            val page = edit.page ?: return@Column

            NameRow(edit, work.store.limits.stepTitle, onNext = save)
            KindRow(page, roadmap, onKinds = { pages.openAbout(AboutPage.Kinds) }) { work.change(roadmap.id, step, it) }
            if (roadmap.counts.total > 1) {
                DoorRow(R.string.requires, under = names(page.requires)) { pages.openList(StepList.Requires) }
                DoorRow(R.string.opens, under = names(page.opens)) { pages.openList(StepList.Opens) }
            }
            RoadmapRow(page) { pages.openList(StepList.Roadmap) }
            DoorRow(R.string.links, atEnd = number(page.links.size + page.beside.links.size)) { pages.openList(StepList.Links) }
        }
    }
}

@Composable
private fun names(steps: List<PlacedStep>): String {
    if (steps.isEmpty()) return stringResource(R.string.none)

    val names = steps.take(NAMED).map { stepTitle(it.row.title) }.joinToString()
    return if (steps.size > NAMED) "$names +${number(steps.size - NAMED)}" else names
}

private const val NAMED = 2

@Composable
private fun NameRow(edit: StepEdit, longest: Int, onNext: () -> Unit) {
    val label = @Composable { Text(stringResource(R.string.name), style = MaterialTheme.typography.bodyLarge) }
    val field = @Composable { modifier: Modifier, align: TextAlign ->
        OpenField(
            edit.name.field,
            stringResource(R.string.name_this_step),
            MaterialTheme.typography.bodyLarge.copy(textAlign = align),
            longest,
            modifier,
            isName = true,
            onNext = KeyboardActionHandler { onNext() },
        )
    }

    ListRow(RowPlace.Bare, voice = RowVoice.Body) {
        Column {
            if (largeText) {
                label()
                field(Modifier, TextAlign.Start)
            } else {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.side), verticalAlignment = Alignment.CenterVertically) {
                    label()
                    field(Modifier.weight(1f), TextAlign.End)
                }
            }
            edit.nameNow?.let { OvertakenLine(it) }
            if (edit.isUnsaved) RefusalLine(stringResource(R.string.words_not_saved))
        }
    }
}

@Composable
private fun KindRow(page: StepPage, roadmap: OpenRoadmap, onKinds: () -> Unit, onChange: (StepChange) -> Unit) {
    var isOpen by rememberSaveable { mutableStateOf(false) }
    val worn = page.step.row.kind

    Box {
        ListRow(
            RowWords(stringResource(R.string.kind), meta = kindName(worn)),
            voice = RowVoice.Body,
            place = RowPlace.Bare,
            acts = RowActs(onTap = { isOpen = true }),
            trail = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(painterResource(Design.drawable.disc), contentDescription = null, tint = worn.hue.colour)
                    Icon(painterResource(Design.drawable.unfold_more), contentDescription = null)
                }
            },
        )

        Menu(isOpen, onDismiss = { isOpen = false }, atEnd = true) {
            for (kind in roadmap.kinds) {
                MenuChoice(
                    kindName(kind),
                    chosen = kind.hue == worn.hue,
                    onClick = {
                        isOpen = false
                        if (kind.hue != worn.hue) onChange(StepChange.Recolour(kind.hue))
                    },
                    symbol = Design.drawable.disc,
                    tint = kind.hue.colour,
                )
            }
            MenuDivider()
            MenuItem(
                stringResource(R.string.edit_kinds),
                onClick = {
                    isOpen = false
                    onKinds()
                },
                symbol = Design.drawable.palette,
            )
        }
    }
}

// One that the step owns stays its own.
@Composable
private fun RoadmapRow(page: StepPage, onTap: () -> Unit) {
    val opened = page.step.row.opens
    val name = when {
        opened == null -> stringResource(R.string.none)
        opened.isOwned -> stepTitle(page.step.row.title)
        opened.state == OpenedState.OnItsWay -> roadmapTitle(opened.title, isOnItsWay = true)
        else -> opened.title ?: openedLine(opened)
    }

    if (opened?.isOwned == true) {
        ListRow(RowWords(stringResource(R.string.opened_roadmap), second = name), voice = RowVoice.Body, place = RowPlace.Bare)
        return
    }

    DoorRow(R.string.opened_roadmap, under = name, onTap = onTap)
}

// Names go under the title, since one long one would leave it no room beside them.
@Composable
private fun DoorRow(title: Int, under: String? = null, atEnd: String? = null, onTap: () -> Unit) {
    ListRow(
        RowWords(stringResource(title), second = under, meta = atEnd),
        voice = RowVoice.Body,
        place = RowPlace.Bare,
        acts = RowActs(onTap),
        trail = { Icon(painterResource(Design.drawable.chevron_right), contentDescription = null) },
    )
}
