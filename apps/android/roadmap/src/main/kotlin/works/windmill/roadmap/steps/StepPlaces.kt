package works.windmill.roadmap.steps

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.semantics
import works.windmill.design.R as Design
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.RESTING
import works.windmill.design.theme.Space
import works.windmill.design.words.number
import works.windmill.roadmap.R
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.StepList
import works.windmill.roadmap.board.openedLine
import works.windmill.roadmap.colour
import works.windmill.roadmap.kept.LinkedSide
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.PlacedStep
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.StepPage
import works.windmill.roadmap.kindName
import works.windmill.roadmap.roadmapTitle
import works.windmill.roadmap.stepTitle

// The rows that say where a step stands: its kind, the steps on both of its sides, the roadmap that it opens, and its links.
@Composable
internal fun StepPlaces(
    page: StepPage,
    roadmap: OpenRoadmap,
    hasOthers: Boolean,
    onList: (StepList) -> Unit,
    onKinds: () -> Unit,
    onChange: (StepChange) -> Unit,
) {
    KindRow(page, roadmap, onKinds, onChange)
    PlaceRow(R.string.requires, names(page.requires), rests = !hasOthers) { onList(StepList.Requires) }
    PlaceRow(R.string.opens, names(page.opens), rests = !hasOthers) { onList(StepList.Opens) }
    RoadmapRow(page) { onList(StepList.Roadmap) }

    val links = page.links.size + page.beside.links.size
    PlaceRow(R.string.links, if (links == 0) stringResource(R.string.none) else number(links)) { onList(StepList.Links) }
}

// The list that one of the rows leads to.
@Composable
internal fun StepListPage(
    list: StepList,
    step: ListedStep,
    roadmap: OpenRoadmap,
    room: Roadmap,
    onBack: () -> Unit,
    snackbar: @Composable () -> Unit,
) = when (list) {
    StepList.Requires -> LinkedSteps(step, LinkedSide.Requires, roadmap, onBack, snackbar)
    StepList.Opens -> LinkedSteps(step, LinkedSide.Opens, roadmap, onBack, snackbar)
    StepList.Links -> StepLinks(step, roadmap, room.work, onBack, snackbar)
    StepList.Roadmap -> AttachRoadmap(step, roadmap, room, onBack, snackbar)
}

@Composable
private fun names(steps: List<PlacedStep>): String {
    if (steps.isEmpty()) return stringResource(R.string.none)

    val names = steps.take(NAMED).map { stepTitle(it.row.title) }.joinToString()
    return if (steps.size > NAMED) "$names +${number(steps.size - NAMED)}" else names
}

private const val NAMED = 2

@Composable
private fun KindRow(page: StepPage, roadmap: OpenRoadmap, onKinds: () -> Unit, onChange: (StepChange) -> Unit) {
    var isOpen by rememberSaveable { mutableStateOf(false) }
    val worn = page.step.row.kind

    Box {
        PlaceRow(
            R.string.kind,
            kindName(worn),
            trail = { Icon(painterResource(Design.drawable.disc), contentDescription = null, tint = worn.hue.colour) },
        ) { isOpen = true }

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

    PlaceRow(R.string.opened_roadmap, name, onTap = onTap.takeUnless { opened?.isOwned == true })
}

// What is chosen stands under its name in one line, since the list behind the row says all of it. A row rests where there is
// nothing to choose from.
@Composable
private fun PlaceRow(
    title: Int,
    chosen: String,
    trail: (@Composable () -> Unit)? = null,
    rests: Boolean = false,
    onTap: (() -> Unit)?,
) {
    ListRow(
        RowWords(stringResource(title), second = chosen, shortened = true),
        if (rests) Modifier.alpha(RESTING).semantics { disabled() } else Modifier,
        voice = RowVoice.Body,
        place = RowPlace.Bare,
        acts = onTap?.takeUnless { rests }?.let { RowActs(it) },
        padding = PaddingValues(horizontal = Space.group, vertical = Space.line),
        trail = trail,
    )
}
