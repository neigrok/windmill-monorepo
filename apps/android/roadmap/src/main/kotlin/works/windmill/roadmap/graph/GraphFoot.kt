package works.windmill.roadmap.graph

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Hold
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.bars.Foot
import works.windmill.design.bars.WideAct
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuHead
import works.windmill.design.over.MenuItem
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.roadmap.R
import works.windmill.roadmap.board.MenuWidth
import works.windmill.roadmap.board.Plus
import works.windmill.roadmap.board.RestingFoot
import works.windmill.roadmap.board.RowMenuItems
import works.windmill.roadmap.board.StateSymbol
import works.windmill.roadmap.board.StepActs
import works.windmill.roadmap.board.rowMenu
import works.windmill.roadmap.colour
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.Graph
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.stepTitle

// How many steps the menu of Next lists. The Board has them all.
private const val LISTED = 50

// What the foot offers where the map rests: the way to a step that can be done, where none is in sight, or else the whole
// roadmap, where a part of it is not.
internal enum class Offer { Next, Fit }

internal fun offer(graph: Graph, stage: Stage, view: MapView): Offer? {
    val camera = view.resting ?: return null
    val seats = graph.seats
    var isNextSeen = false
    var isNextAway = false
    var isAllSeen = true

    for (step in 0 until seats.count) {
        val isSeen = stage.isFree(stage.across(camera, seats.across[step].toDouble()), stage.down(camera, seats.down[step].toDouble()))
        val isNext = graph.state(step) == StepState.UpNext
        isNextSeen = isNextSeen || (isNext && isSeen)
        isNextAway = isNextAway || (isNext && !isSeen)
        isAllSeen = isAllSeen && isSeen
    }

    return when {
        isNextAway && !isNextSeen -> Offer.Next
        !isAllSeen && camera != stage.framing.whole -> Offer.Fit
        else -> null
    }
}

// The foot while no step is selected.
@Composable
internal fun MapFoot(
    graph: Graph,
    offer: Offer?,
    onCoach: (() -> Unit)?,
    onStep: (StepRow) -> Unit,
    onFit: () -> Unit,
    onNew: () -> Unit,
    onPaste: () -> Unit,
) = RestingFoot(onCoach) {
    // What has gone is still seen while it leaves.
    val last = remember { arrayOf(Offer.Fit) }
    if (offer != null) last[0] = offer

    AnimatedVisibility(offer != null, enter = fadeIn() + scaleIn(), exit = fadeOut() + scaleOut()) {
        when (last[0]) {
            Offer.Next -> NextButton(graph, onStep)
            Offer.Fit -> IconButton(Design.drawable.fit_screen, stringResource(R.string.fit), onFit, style = IconButtonStyle.Neutral)
        }
    }
    Plus(onNew, onPaste)
}

// Leads to the first step that can be done, in the roadmap's order, and to any of them when a finger is held on it.
@Composable
private fun NextButton(graph: Graph, onStep: (StepRow) -> Unit) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val places = remember(graph) { (0 until graph.seats.count).filter { graph.state(it) == StepState.UpNext } }
    val rows = remember(graph) { graph.steps(places.take(LISTED)) }

    Box {
        IconButton(
            Design.drawable.my_location,
            stringResource(R.string.next_steps),
            onClick = { rows.firstOrNull()?.let(onStep) },
            style = IconButtonStyle.Neutral,
            hold = Hold(stringResource(R.string.open_menu)) { isMenuOpen = true },
        )
        Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, Modifier.widthIn(min = MenuWidth), atEnd = true) {
            MenuHead(counted(R.plurals.count_up_next, places.size))
            for (row in rows) {
                MenuItem(
                    stepTitle(row.title),
                    onClick = {
                        isMenuOpen = false
                        onStep(row)
                    },
                    symbol = Design.drawable.step_ring,
                    tint = row.kind.hue.colour,
                )
            }
        }
    }
}

// The foot while a step is selected: the step, which opens at a tap, and Coach beside it.
@Composable
internal fun ChosenFoot(row: StepRow, state: StepState, acts: StepActs) {
    if (acts.doors.onCoach == null) {
        Foot { StepButton(row, state, acts, Modifier.fillMaxWidth()) }
        return
    }

    Foot {
        WideAct({ StepButton(row, state, acts) }) {
            IconButton(
                Design.drawable.forum,
                stringResource(R.string.ask_coach),
                onClick = { acts.askCoach(row.id) },
                style = IconButtonStyle.Neutral,
            )
        }
    }
}

@Composable
private fun StepButton(row: StepRow, state: StepState, acts: StepActs, modifier: Modifier = Modifier) {
    var isMenuOpen by rememberSaveable(row.id) { mutableStateOf(false) }
    val menu = rowMenu(row, state, acts.work.mark(row.id), acts)
    val said = saidOf(row, state)
    val openMenu = { isMenuOpen = menu.all.isNotEmpty() }

    Box(modifier) {
        Row(
            Modifier
                .fillMaxWidth()
                .clip(CircleShape)
                .background(MaterialTheme.colorScheme.secondaryContainer)
                .combinedClickable(
                    role = Role.Button,
                    onLongClickLabel = stringResource(R.string.open_menu),
                    onLongClick = openMenu,
                    onClick = { if (acts.doors.onStep != null) acts.open(row.id) else openMenu() },
                )
                .semantics { contentDescription = said }
                .heightIn(min = 56.dp)
                .padding(horizontal = Space.group, vertical = Space.close),
            horizontalArrangement = Arrangement.spacedBy(Space.close),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            StateSymbol(state, row.kind.hue.colour, Modifier.size(24.dp))
            Text(
                stepTitle(row.title),
                Modifier.weight(1f).clearAndSetSemantics { },
                color = MaterialTheme.colorScheme.onSurface,
                overflow = TextOverflow.Ellipsis,
                maxLines = if (largeText) 2 else 1,
                style = MaterialTheme.typography.titleMedium,
            )
            Icon(
                painterResource(Design.drawable.chevron_right),
                contentDescription = null,
                Modifier.size(20.dp),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        Box(Modifier.align(Alignment.TopEnd)) {
            Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, Modifier.widthIn(min = MenuWidth), atEnd = true) {
                RowMenuItems(menu, onPicked = { isMenuOpen = false })
            }
        }
    }
}
