package works.windmill.roadmap.board

import androidx.annotation.StringRes
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import works.windmill.design.R as Design
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.Swipe
import works.windmill.design.rows.SwipedRow
import works.windmill.design.theme.Space
import works.windmill.design.words.Dates
import works.windmill.design.words.number
import works.windmill.roadmap.R
import works.windmill.roadmap.colour
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.StepRow
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kindName
import works.windmill.roadmap.progress
import works.windmill.roadmap.stepTitle

private const val LIGHT_FADES = 1_200
internal val MenuWidth = 224.dp

// An act on a step, which its menu shows, TalkBack offers on the row, and a swipe does where it is the main one.
internal class RowAct(val words: String, val symbol: Int, val destroys: Boolean = false, val act: () -> Unit)

// All that can be done to a step as it stands, from the main act down to the one that destroys.
internal class RowMenu(val main: RowAct?, others: List<RowAct>, val deletion: RowAct?) {
    val all = listOfNotNull(main) + others + listOfNotNull(deletion)
}

// A step on the Board, or on the page of its group. A tap opens it, its ring ticks it off, a swipe to the right does the good
// deed, one to the left asks to delete it, and a held finger opens the menu of them all.
@Composable
internal fun BoardRow(row: StepRow, state: StepState, place: RowPlace, acts: StepActs, dates: Dates, modifier: Modifier = Modifier) {
    val ticked = acts.work.mark(row.id)
    val menu = rowMenu(row, state, ticked, acts)
    val main = menu.main
    val all = menu.all

    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    var pressed by remember { mutableStateOf<IntOffset?>(null) }
    val done = stringResource(R.string.steps_done)

    Box(modifier.notingPress { pressed = it }) {
        SwipedRow(
            place,
            fromStart = main?.takeIf { ticked == null }?.let {
                val word = if (row.opens != null) stringResource(R.string.open) else it.words
                Swipe(word, it.symbol, act = it.act)
            },
            fromEnd = menu.deletion?.let { Swipe(stringResource(R.string.delete), it.symbol, destroys = true, act = it.act) },
        ) {
            ListRow(
                RowWords(
                    stepTitle(row.title),
                    second = secondLine(row, state),
                    meta = row.meta(state, dates),
                    shortened = true,
                    marked = row.found?.found,
                ),
                modifier = Modifier.semantics {
                    if (ticked == true) stateDescription = done
                    customActions = all.map { CustomAccessibilityAction(it.words) { it.act(); true } }
                },
                voice = when (state) {
                    StepState.UpNext -> if (ticked == true) RowVoice.Past else RowVoice.Name
                    StepState.Locked, StepState.Done -> RowVoice.Quiet
                },
                place = place,
                acts = RowActs(
                    onTap = { acts.open(row.id) },
                    holdSays = stringResource(R.string.open_menu),
                    onHold = { isMenuOpen = all.isNotEmpty() },
                ),
                ground = rowGround(state, isLit = row.id in acts.work.lit),
                lead = { StepSymbol(row, state, ticked == true, onRing = main?.takeIf { row.opens == null }?.act) },
            )
        }

        val press = pressed
        Box(if (press == null) Modifier.align(Alignment.BottomEnd) else Modifier.offset { press }) {
            Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, Modifier.widthIn(min = MenuWidth), atEnd = press == null) {
                RowMenuItems(menu, onPicked = { isMenuOpen = false })
            }
        }
    }
}

@Composable
internal fun RowMenuItems(menu: RowMenu, onPicked: () -> Unit) {
    for (act in menu.all) {
        if (act.destroys && menu.all.size > 1) MenuDivider()
        MenuItem(
            act.words,
            onClick = {
                onPicked()
                act.act()
            },
            symbol = act.symbol,
            destroys = act.destroys,
        )
    }
}

@Composable
internal fun rowMenu(row: StepRow, state: StepState, ticked: Boolean?, acts: StepActs): RowMenu {
    val main = mainAct(row, state, ticked, acts)
    if (state == StepState.Done || ticked != null) return RowMenu(main, others = emptyList(), deletion = null)

    val deletion = RowAct(stringResource(R.string.delete_step), Design.drawable.delete, destroys = true) { acts.askToDelete(row.id) }
    return RowMenu(main, otherActs(row, acts), deletion.takeIf { row.canBeDeleted })
}

// What the ring does, and the swipe to the right.
@Composable
private fun mainAct(row: StepRow, state: StepState, ticked: Boolean?, acts: StepActs): RowAct? {
    val opened = row.opens
    val reset = stringResource(R.string.reset)

    if (ticked != null) return RowAct(reset, Design.drawable.replay) { acts.takeBack(row.id) }
    if (opened != null) {
        if (!acts.leadsInto(opened)) return null

        return RowAct(stringResource(openWords(opened)), Design.drawable.stacks) { acts.goInto(opened.id) }
    }

    return when (state) {
        StepState.UpNext -> RowAct(stringResource(R.string.complete), Design.drawable.check) { acts.complete(row.id) }
        StepState.Locked -> null
        StepState.Done -> RowAct(reset, Design.drawable.replay) { acts.reset(row.id) }
    }
}

@StringRes
internal fun openWords(opened: OpenedRoadmap) = if (opened.isOwned) R.string.open_subtree else R.string.open_roadmap

@Composable
private fun otherActs(row: StepRow, acts: StepActs): List<RowAct> {
    val doors = acts.doors

    return listOfNotNull(
        RowAct(stringResource(R.string.add_next_step), Design.drawable.add) { acts.begin(after = row.id) },
        RowAct(stringResource(R.string.ask_coach), Design.drawable.forum) { acts.askCoach(row.id) }.takeIf { doors.onCoach != null },
        RowAct(stringResource(R.string.edit_step), Design.drawable.edit) { acts.edit(row.id) },
        RowAct(stringResource(R.string.open_in_graph), Design.drawable.graph_3) { acts.openInGraph(row.id) }
            .takeIf { acts.leadsToGraph },
        RowAct(stringResource(R.string.select), Design.drawable.check_circle) { acts.choose(row.id) },
    )
}

// The same step while several are being chosen: a tap ticks it, and nothing else is offered.
@Composable
internal fun ChoiceRow(
    row: StepRow,
    state: StepState,
    place: RowPlace,
    isChosen: Boolean,
    onToggle: () -> Unit,
    dates: Dates,
    modifier: Modifier = Modifier,
) {
    ListRow(
        RowWords(stepTitle(row.title), secondLine(row, state), row.meta(state, dates), marked = row.found?.found),
        modifier = modifier.semantics {
            role = Role.Checkbox
            toggleableState = ToggleableState(isChosen)
        },
        voice = if (state == StepState.UpNext) RowVoice.Name else RowVoice.Quiet,
        place = place,
        acts = RowActs(onToggle),
        ground = rowGround(state, isLit = false),
        lead = {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.side), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(24.dp), Alignment.Center) { Checkbox(isChosen, onCheckedChange = null) }
                KindDot(row)
            }
        },
    )
}

@Composable
private fun KindDot(row: StepRow) {
    val name = kindName(row.kind)

    Box(Modifier.size(24.dp).semantics { contentDescription = name }, Alignment.Center) {
        Box(Modifier.size(12.dp).background(row.kind.hue.colour, CircleShape))
    }
}

// A step's state by its shape, in the colour of its kind. TalkBack hears the kind, and finds what the ring does on the row.
@Composable
internal fun StepSymbol(row: StepRow, state: StepState, isTicked: Boolean, onRing: (() -> Unit)?) {
    val kind = kindName(row.kind)
    val said = Modifier.clearAndSetSemantics { contentDescription = kind }

    if (state == StepState.UpNext && row.opens != null) {
        Icon(painterResource(Design.drawable.stacks), contentDescription = null, said, tint = row.kind.hue.colour)
        return
    }
    if (state != StepState.UpNext) {
        StateSymbol(state, row.kind.hue.colour, said)
        return
    }

    val touch = remember { MutableInteractionSource() }
    val target = if (onRing == null) Modifier else Modifier.clickable(touch, ripple(bounded = false, radius = 24.dp), onClick = onRing)

    // A finger has 48 dp here, over the row's own insets and without making the row taller.
    Box(said.size(24.dp), Alignment.Center) {
        Box(Modifier.requiredSize(48.dp).then(target), Alignment.Center) {
            StateSymbol(if (isTicked) StepState.Done else state, row.kind.hue.colour, Modifier.size(24.dp))
        }
    }
}

@Composable
internal fun StateSymbol(state: StepState, colour: Color, modifier: Modifier = Modifier) {
    when (state) {
        StepState.UpNext -> Icon(painterResource(Design.drawable.step_ring), contentDescription = null, modifier, tint = colour)
        StepState.Locked -> Icon(
            painterResource(Design.drawable.lock_filled),
            contentDescription = null,
            modifier,
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        StepState.Done -> Icon(painterResource(Design.drawable.check_circle_filled), contentDescription = null, modifier, tint = colour)
    }
}

// What was searched for, where the name does not say it, or what a step that can be done now leads to.
@Composable
private fun secondLine(row: StepRow, state: StepState): String? {
    row.found?.let { return it.words }
    if (state != StepState.UpNext) return null
    row.opens?.let { opened -> return openedLine(opened).ifEmpty { null } }

    val unlocks = row.unlocks ?: return null
    val first = stepTitle(unlocks.title)
    if (unlocks.more == 0) return stringResource(R.string.unlocks, first)
    return stringResource(R.string.unlocks_and_more, first, number(unlocks.more))
}

@Composable
internal fun openedLine(opened: OpenedRoadmap): String = when (opened.state) {
    OpenedState.Readable -> {
        val counts = opened.counts
        when {
            counts == null -> opened.title.orEmpty()
            opened.title == null -> progress(counts)
            counts.total == 0 -> stringResource(R.string.title_and_no_steps, opened.title)
            opened.hasNamesake && opened.home != null ->
                stringResource(R.string.home_title_and_counts, opened.home, opened.title, number(counts.done), number(counts.total))
            else -> stringResource(R.string.title_and_counts, opened.title, number(counts.done), number(counts.total))
        }
    }
    OpenedState.LoopsBack -> stringResource(R.string.loops_back)
    OpenedState.Missing -> stringResource(R.string.not_found)
    OpenedState.OnItsWay -> opened.title.orEmpty()
}

@Composable
private fun StepRow.meta(state: StepState, dates: Dates): String? = when (state) {
    StepState.UpNext -> null
    StepState.Locked -> toGo?.let { counted(R.plurals.to_go, it) }
    StepState.Done -> doneAt?.let { dates.spoken(dates.day(it)) }
}

// A light comes on at once and goes out slowly. A row that stands on the page has the page's colour, and not none, since a
// swipe draws it over what is beneath.
@Composable
private fun rowGround(state: StepState, isLit: Boolean): Color {
    val colours = MaterialTheme.colorScheme
    val own = when (state) {
        StepState.UpNext -> colours.surfaceContainerLow
        StepState.Locked, StepState.Done -> colours.surface
    }
    val ground by animateColorAsState(
        targetValue = if (isLit) colours.primaryContainer.compositeOver(colours.surface) else own,
        animationSpec = if (isLit) snap() else tween(LIGHT_FADES, easing = LinearOutSlowInEasing),
        label = "the row's light",
    )

    return ground
}

// Where the finger came down, for a menu to open there. It takes nothing from the row's own gestures.
private fun Modifier.notingPress(onPress: (IntOffset) -> Unit): Modifier = pointerInput(Unit) {
    awaitEachGesture {
        onPress(awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial).position.round())
    }
}
