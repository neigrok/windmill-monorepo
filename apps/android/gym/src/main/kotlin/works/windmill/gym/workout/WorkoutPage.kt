package works.windmill.gym.workout

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.ceil
import kotlin.math.floor
import kotlinx.coroutines.flow.drop
import works.windmill.coach.R as OfCoach
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.state.UnreadPage
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.isTablet
import works.windmill.design.theme.onItsSide
import works.windmill.gym.R
import works.windmill.gym.routines.Loading
import works.windmill.gym.routines.ProgramRules
import works.windmill.gym.routines.equipmentSymbol
import works.windmill.gym.routines.numbers

// What the page of a workout has to show.
internal sealed interface Shown {
    data class Open(val workout: Workout) : Shown

    data object Over : Shown

    data object Unread : Shown
}

// What a person does on the page beyond the rack.
internal class WorkoutActs(
    val onList: () -> Unit,
    val onFinish: () -> Unit,
    val onHide: () -> Unit,
    val onCoach: (() -> Unit)?,
    val onDiscard: () -> Unit,
    val onReadAgain: () -> Unit,
    val onMovement: MovementActs,
    val onTurn: (movement: String) -> Unit,
    val onFix: (movement: String, LoggedSet) -> Unit,
    val onRack: (movement: String, RackDraft?) -> Unit,
    val onLog: (WorkoutMovement, RackDraft) -> Unit,
)

internal class MovementActs(
    val onEditSets: (WorkoutMovement, set: Int?) -> Unit,
    val onSwap: (WorkoutMovement) -> Unit,
    val onAdd: () -> Unit,
    val onEdit: (WorkoutMovement) -> Unit,
)

// The rules that stand behind what is typed on the rack.
internal class RackRules(val program: ProgramRules, val workout: WorkoutRules)

// The workout that is under way: a page for each movement, with its sets, and under them all the rack for the next one. On
// a phone on its side the rack stands beside the sets.
@Composable
internal fun WorkoutPage(
    shown: Shown,
    inFront: String?,
    racks: Map<String, RackDraft>,
    isFinishing: Boolean,
    rules: RackRules,
    acts: WorkoutActs,
    notice: WorkoutNotice?,
    snackbar: @Composable () -> Unit,
) {
    when (shown) {
        is Shown.Open -> OpenPage(shown.workout, inFront, racks, isFinishing, rules, acts, notice, snackbar)
        Shown.Over -> ClosedPage(acts.onHide) {
            StatePage(StateSymbol.Gone, stringResource(R.string.workout_no_longer_open))
        }
        Shown.Unread -> ClosedPage(acts.onHide) {
            NotRead(acts.onReadAgain)
        }
    }
}

@Composable
internal fun NotRead(onAgain: () -> Unit) = UnreadPage(stringResource(gymNotRead), onAgain)

@get:StringRes
internal val gymNotRead: Int
    @Composable get() = if (isTablet) R.string.gym_not_read_on_device else R.string.gym_not_read

// A page that has nothing of the workout to show.
@Composable
internal fun ClosedPage(onBack: () -> Unit, state: @Composable () -> Unit) {
    Surface(Modifier.fillMaxSize()) {
        Column(Modifier.wrapContentWidth().widthIn(max = ColumnWidth)) {
            TopBar(stringResource(R.string.workout), lead = { BackButton(onBack) })
            Box(Modifier.weight(1f).fillMaxWidth(), Alignment.Center) { state() }
        }
    }
}

@Composable
private fun OpenPage(
    workout: Workout,
    inFront: String?,
    racks: Map<String, RackDraft>,
    isFinishing: Boolean,
    rules: RackRules,
    acts: WorkoutActs,
    notice: WorkoutNotice?,
    snackbar: @Composable () -> Unit,
) {
    val question: (@Composable () -> Unit)? = notice?.takeIf { it.isAsked }?.let { asked ->
        { NoticeQuestion(asked, Modifier.padding(horizontal = Space.side).padding(bottom = Space.close)) }
    }
    val beside = onItsSide
    val width = if (beside) Modifier else Modifier.wrapContentWidth().widthIn(max = ColumnWidth)

    Surface(Modifier.fillMaxSize()) {
        Column(width.imePadding()) {
            WorkoutBar(workout, isFinishing, acts)

            if (workout.movements.isEmpty()) {
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    FirstMovement(acts.onMovement.onAdd, Modifier.align(Alignment.Center))
                    Column(Modifier.align(Alignment.BottomCenter).navigationBarsPadding()) {
                        snackbar()
                        question?.invoke()
                    }
                }
            } else {
                Movements(workout, inFront, racks, rules, acts, beside, question, snackbar)
            }
        }
    }
}

// The name is the workout's own menu, and Finish never gives way to it.
@Composable
private fun WorkoutBar(workout: Workout, isFinishing: Boolean, acts: WorkoutActs) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val closing = { act: () -> Unit ->
        {
            isMenuOpen = false
            act()
        }
    }

    Box {
        // The rack needs the height.
        TopBar(workout.routine ?: stringResource(R.string.free_workout), onTitle = { isMenuOpen = true }, ownLines = 1) {
            acts.onCoach?.let { IconButton(Design.drawable.forum, stringResource(OfCoach.string.coach), it) }
            IconButton(Design.drawable.assignment, stringResource(R.string.this_workout), acts.onList)
            Button(
                stringResource(R.string.finish),
                acts.onFinish,
                style = ButtonStyle.Text,
                size = ButtonSize.Small,
                state = if (isFinishing) ButtonState.Working else ButtonState.Enabled,
            )
        }

        Box(Modifier.align(Alignment.BottomStart).padding(start = Space.side)) {
            Menu(isMenuOpen, onDismiss = { isMenuOpen = false }) {
                MenuItem(stringResource(R.string.hide_workout), closing(acts.onHide), Design.drawable.keyboard_arrow_down)
                MenuItem(stringResource(R.string.discard_workout), closing(acts.onDiscard), Design.drawable.delete, destroys = true)
            }
        }
    }
}

@Composable
private fun FirstMovement(onAdd: () -> Unit, modifier: Modifier = Modifier) {
    Column(modifier.padding(Space.part), Arrangement.spacedBy(Space.group), Alignment.CenterHorizontally) {
        Text(
            stringResource(R.string.choose_first_movement),
            Modifier.semantics { heading() },
            color = MaterialTheme.colorScheme.onSurface,
            textAlign = TextAlign.Center,
            style = MaterialTheme.typography.titleLargeEmphasized,
        )
        Button(stringResource(R.string.add_movement), onAdd, style = ButtonStyle.Filled, symbol = Design.drawable.add)
    }
}

@Composable
private fun Movements(
    workout: Workout,
    inFront: String?,
    racks: Map<String, RackDraft>,
    rules: RackRules,
    acts: WorkoutActs,
    beside: Boolean,
    question: (@Composable () -> Unit)?,
    snackbar: @Composable () -> Unit,
) {
    val movements = workout.movements
    val pager = rememberPagerState(movements.indexOfFirst { it.id == inFront }.coerceAtLeast(0)) { movements.size }
    Turning(pager, movements, inFront, acts.onTurn)

    val movement = movements[pager.currentPage.coerceAtMost(movements.lastIndex)]
    RestTouch(workout.lastSetAt, movement.restSeconds, rules.workout)

    val touches = remember { RackTouches(MutableInteractionSource(), MutableInteractionSource()) }
    val isTypingLoad by touches.load.collectIsFocusedAsState()
    val isTypingReps by touches.reps.collectIsFocusedAsState()
    val isTyping = isTypingLoad || isTypingReps
    val focus = LocalFocusManager.current
    val isLow = LocalWindowInfo.current.containerDpSize.height < 700.dp
    val room = when {
        !isTyping -> RackRoom.Whole
        beside -> RackRoom.OneRow
        isLow -> RackRoom.NumberAndLog
        else -> RackRoom.Whole
    }

    // While a number is typed, a tap on the sets puts the keyboard away and opens nothing. A finger turns the page as ever.
    val closesKeyboard = Modifier.pointerInput(Unit) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, PointerEventPass.Initial)
            val tap = waitForUpOrCancellation(PointerEventPass.Initial) ?: return@awaitEachGesture
            tap.consume()
            focus.clearFocus()
        }
    }

    val sets = @Composable { modifier: Modifier ->
        Box(modifier) {
            HorizontalPager(pager, Modifier.fillMaxSize().then(if (isTyping) closesKeyboard else Modifier), key = { movements[it].id }) { at ->
                MovementSets(workout, movements[at], at, rules, acts, Modifier.padding(horizontal = Space.side))
            }
            Box(Modifier.align(Alignment.BottomCenter)) { snackbar() }
        }
    }
    val rack = @Composable { modifier: Modifier ->
        MovementRack(
            movement,
            racks[movement.id],
            rules,
            acts,
            room,
            isTyping,
            isTypingReps,
            touches,
            // A finger that turns the page may mean either movement.
            canLog = !pager.isScrollInProgress,
            modifier,
        )
    }

    if (beside) {
        Row(Modifier.fillMaxSize()) {
            if (!isTyping) {
                Column(Modifier.weight(1f).fillMaxHeight()) {
                    sets(Modifier.weight(1f))
                    question?.let { Box(Modifier.navigationBarsPadding().padding(top = Space.close)) { it() } }
                }
            }
            rack(Modifier.weight(1f).fillMaxHeight())
        }
    } else {
        Column(Modifier.fillMaxSize()) {
            sets(Modifier.weight(1f).fillMaxWidth().padding(bottom = Space.close))
            // While the keyboard is up the sets need the room.
            if (!isTyping) question?.invoke()
            rack(Modifier)
        }
    }
}

// The pages follow the movement in front, and the movement in front follows a finger that turns them.
@Composable
private fun Turning(pager: PagerState, movements: List<WorkoutMovement>, inFront: String?, onTurn: (String) -> Unit) {
    val ids = movements.map { it.id }
    val walk by rememberUpdatedState(ids)
    val turn by rememberUpdatedState(onTurn)

    LaunchedEffect(inFront, ids) {
        val wanted = ids.indexOf(inFront)
        if (wanted >= 0 && wanted != pager.currentPage) pager.animateScrollToPage(wanted)
    }
    LaunchedEffect(pager) {
        snapshotFlow { pager.settledPage }.drop(1).collect { page -> walk.getOrNull(page)?.let(turn) }
    }
}

// One movement: its name, which place it has, the clocks and its sets. Where the keyboard leaves little room the places go
// first, then the clocks, and the sets that are over go under the name.
@Composable
private fun MovementSets(
    workout: Workout,
    movement: WorkoutMovement,
    at: Int,
    rules: RackRules,
    acts: WorkoutActs,
    modifier: Modifier = Modifier,
) {
    val numbers = numbers(rules.program.limits)
    val ledger = LedgerActs(
        onLogged = { acts.onFix(movement.id, it) },
        onAhead = if (movement.mayChange) ({ acts.onMovement.onEditSets(movement, it.number - 1) }) else null,
    )

    BoxWithConstraints(modifier) {
        val hasPlaces = maxHeight >= 190.dp
        val hasClocks = maxHeight >= 140.dp

        Column(Modifier.fillMaxSize()) {
            MovementName(movement, acts.onMovement)
            if (hasPlaces) Places(at, workout.movements.size, onTurn = { acts.onTurn(workout.movements[it].id) })
            if (hasClocks) Clocks(workout, movement.restSeconds, rules.workout)
            Ledger(movement, numbers, ledger, Modifier.weight(1f, fill = false))
        }
    }
}

@Composable
private fun MovementName(movement: WorkoutMovement, acts: MovementActs) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val closing = { act: () -> Unit ->
        {
            isMenuOpen = false
            act()
        }
    }

    Box(Modifier.fillMaxWidth(), Alignment.Center) {
        Box {
            Row(
                Modifier
                    .clip(MaterialTheme.shapes.medium)
                    .clickable(onClickLabel = stringResource(R.string.movement_options), role = Role.Button) { isMenuOpen = true }
                    .semantics { heading() }
                    .heightIn(min = 48.dp)
                    .padding(horizontal = Space.hair),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(painterResource(equipmentSymbol(movement.movement.equipment)), contentDescription = null)
                Text(
                    movement.movement.name,
                    Modifier.weight(1f, fill = false).padding(start = Space.close, end = Space.hair),
                    overflow = TextOverflow.Ellipsis,
                    maxLines = 2,
                    style = MaterialTheme.typography.titleLargeEmphasized,
                )
                Icon(
                    painterResource(Design.drawable.keyboard_arrow_down),
                    contentDescription = null,
                    Modifier.size(20.dp),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            Menu(isMenuOpen, onDismiss = { isMenuOpen = false }) {
                if (movement.mayChange) {
                    MenuItem(stringResource(R.string.edit_sets), closing { acts.onEditSets(movement, null) }, Design.drawable.tune)
                    MenuItem(stringResource(R.string.swap_movement), closing { acts.onSwap(movement) }, Design.drawable.sync)
                    MenuDivider()
                }
                MenuItem(stringResource(R.string.add_movement), closing(acts.onAdd), Design.drawable.library_add)
                MenuItem(stringResource(R.string.edit_movement), closing { acts.onEdit(movement) }, Design.drawable.edit)
            }
        }
    }
}

// A dot for each movement, as many as there is room for around the one in front. A tap at either side turns to the next one
// there, and so does TalkBack's swipe up or down. Each side has a thumb's width and no more, for the clocks stand close by.
@Composable
private fun Places(at: Int, count: Int, onTurn: (place: Int) -> Unit) {
    val movements = stringResource(R.string.movements)
    val says = stringResource(R.string.one_of_all, "${at + 1}", "$count")
    val first = (at - MostPlaces / 2).coerceIn(0, maxOf(count - MostPlaces, 0))
    val turn by rememberUpdatedState { place: Int -> if (place in 0 until count) onTurn(place) }

    Row(
        Modifier
            .fillMaxWidth()
            .wrapContentWidth()
            .pointerInput(at) { detectTapGestures { tap -> turn(if (tap.x < size.width / 2) at - 1 else at + 1) } }
            .sizeIn(minWidth = 96.dp, minHeight = 24.dp)
            .semantics {
                contentDescription = movements
                stateDescription = says
                progressBarRangeInfo = ProgressBarRangeInfo(at.toFloat(), 0f..count - 1f, steps = maxOf(count - 2, 0))
                setProgress { wanted ->
                    turn((if (wanted < at) floor(wanted) else ceil(wanted)).toInt())
                    true
                }
            }
            .padding(horizontal = Space.side),
        horizontalArrangement = Arrangement.spacedBy(Space.close, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (place in first until minOf(first + MostPlaces, count)) {
            val colour = if (place == at) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
            Box(Modifier.size(8.dp).background(colour, CircleShape))
        }
    }
}

private const val MostPlaces = 15

@Composable
private fun MovementRack(
    movement: WorkoutMovement,
    changed: RackDraft?,
    rules: RackRules,
    acts: WorkoutActs,
    room: RackRoom,
    isTyping: Boolean,
    isTypingReps: Boolean,
    touches: RackTouches,
    canLog: Boolean,
    modifier: Modifier = Modifier,
) {
    val lifted = movement.movement
    val number = movement.current.number
    val offered = RackDraft(number, movement.offer)
    val draft = changed?.takeIf { it.number == number } ?: offered
    val focus = LocalFocusManager.current
    val isWhole = draft.lift != null
    val square = CornerSize(0.dp)

    // A field that is left empty has the number again that it was offered.
    LaunchedEffect(isTyping, isWhole) {
        if (isTyping || isWhole) return@LaunchedEffect

        val offer = movement.offer
        acts.onRack(movement.id, RackDraft(number, draft.loadKg ?: offer.loadKg, draft.reps ?: offer.reps))
    }

    Rack(
        draft,
        onDraft = { acts.onRack(movement.id, it) },
        steps = rules.workout.loadSteps(draft.loadKg ?: 0.0),
        loading = Loading(lifted.equipment, lifted.isPair, rules.program.takesAssistance(lifted.equipment, lifted.isPair)),
        limits = rules.program.limits,
        mostReps = rules.workout.limits.reps,
        room = room,
        isTypingReps = isTypingReps,
        touches = touches,
        shape = MaterialTheme.shapes.large.copy(bottomStart = square, bottomEnd = square),
        onLog = {
            focus.clearFocus()
            if (canLog) acts.onLog(movement, draft)
        },
        modifier = modifier,
    )
}
