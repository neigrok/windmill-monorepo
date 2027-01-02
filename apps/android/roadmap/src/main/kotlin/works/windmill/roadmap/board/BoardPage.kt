package works.windmill.roadmap.board

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.unit.dp
import java.time.Clock
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.pages.whileOpen
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.theme.Space
import works.windmill.design.theme.widest
import works.windmill.design.words.number
import works.windmill.roadmap.BoardGroup
import works.windmill.roadmap.Finding
import works.windmill.roadmap.ListInSight
import works.windmill.roadmap.R
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.colour
import works.windmill.roadmap.counted
import works.windmill.roadmap.dates
import works.windmill.roadmap.graph.GraphPage
import works.windmill.roadmap.isPhone
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.Choice
import works.windmill.roadmap.kept.Chosen
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.Listing
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.StepState
import works.windmill.roadmap.kept.asideCount
import works.windmill.roadmap.kindName
import works.windmill.roadmap.landed.LandedFoot
import works.windmill.roadmap.landed.telling
import works.windmill.roadmap.progress
import works.windmill.roadmap.roadmapTitle

// Past this many steps the foot has a search. The title's menu always has it.
internal const val FIND_IS_NEEDED = 30

// What stands around a Board: the ways out of it, and what the room says over its foot.
class BoardFrame(
    val menu: @Composable () -> Unit,
    val snackbar: @Composable () -> Unit,
    // The roadmaps that lead to this one, the outermost first.
    val above: (roadmap: String) -> List<Listing>,
    val onList: () -> Unit,
    val onSetAside: () -> Unit,
    val onPaste: (roadmap: String) -> Unit,
)

// A roadmap's steps: what can be done now, what waits, and the way to what is done, or all of them as a map. The bar and the foot turn with what a
// person does there, who may look for a step or choose several.
@Composable
fun BoardPage(id: String, depth: Int, reading: BoardReading, room: Roadmap, pages: RoadmapPages, frame: BoardFrame) {
    val open = whileOpen(pages.at(id)) ?: return
    val isOnTop = open == pages.open
    val finding = open.finding
    val choice = open.choice
    val lead = @Composable { if (depth > 0) BackButton(pages::goOut) else frame.menu() }

    // Each search begins at its top, and the Board is where it was once the search is closed.
    val own = rememberLazyListState()
    val ofSearch = rememberSaveable(finding, saver = LazyListState.Saver) { LazyListState() }
    val scroll = if (finding?.looksForNothing == false) ofSearch else own

    val opened = when (val opening = reading.opening) {
        is Opening.Read -> opening.roadmap
        is Opening.OnItsWay -> {
            ClosedBoard(id, room, pages, frame, lead) { OnItsWay(opening.awaits, isOneRoadmap = true) }
            return
        }
        Opening.Unread -> {
            ClosedBoard(id, room, pages, frame, lead) { Unread(reading::tryAgain) }
            return
        }
        Opening.Gone, null -> null
    }
    val drawn = reading.board(room.roadmaps, stands = room.work.isSettling || scroll.isScrollInProgress)

    if (opened == null || drawn == null) {
        RoomPage(bar = { TopBar(lead = lead) }) { inside -> LoadingPage(Modifier.padding(inside)) }
        return
    }

    val landings = reading.landings
    val acts = stepActs(opened, pages, room, told = landings.inFoot?.step)
    val telling = landings.telling(acts, selected = open.selected.takeIf { open.isGraph })
    val plus = @Composable { Plus(onNew = { acts.begin() }, onPaste = { frame.onPaste(id) }) }
    if (open.isGraph && opened.counts.total > 0) {
        val bar = @Composable { BoardBar(opened, open.isGraph, room, pages, frame, acts, lead) }
        val select = { step: String? ->
            landings.makeWay(step)
            pages.select(step)
        }
        GraphPage(reading.map.drawn, open, acts, pages, bar, plus, frame.snackbar, telling, select)
        return
    }

    val chosen = remember(drawn, choice) { choice?.let(drawn.board::chosen) }
    val layout = remember(drawn, choice == null, finding == null) {
        BoardLayout(drawn, isWhole = choice != null || finding?.looksForNothing == false)
    }

    // The first Back puts the keyboard away by itself.
    BackHandler(enabled = isOnTop && finding != null, onBack = pages::closeFinding)
    BackHandler(enabled = isOnTop && choice != null, onBack = pages::closeChoice)
    ShowMade(drawn, layout, scroll, room, pages)

    RoomPage(
        bar = {
            if (choice != null && chosen != null) {
                ChoiceBar(chosen, onClose = pages::closeChoice, onAll = { pages.choose(Choice(isAllBut = !chosen.isEverything)) })
            } else {
                BoardBar(opened, open.isGraph, room, pages, frame, acts, lead)
            }
        },
        foot = {
            when {
                chosen != null -> ChoiceFoot(
                    chosen,
                    opened.kinds,
                    isBusy = room.work.isBusy,
                    onRecolour = { room.work.recolour(id, chosen, it) },
                    onDelete = { room.work.askAboutSteps(id, chosen) },
                )
                finding != null -> FindFoot(finding, opened.kindsInUse, pages::find, pages::closeFinding)
                telling != null -> LandedFoot(telling, acts.door)
                else -> BoardFoot(
                    acts.coach,
                    onFind = { pages.find(Finding()) }.takeIf { opened.counts.total > FIND_IS_NEEDED },
                    plus,
                )
            }
        },
        snackbar = frame.snackbar,
    ) { inside ->
        val board = drawn.board
        val isEmpty = board.upNext.count + board.locked.count + board.done.count == 0

        when {
            finding?.looksForNothing == true && opened.kindsInUse.size > 1 ->
                Kinds(opened.kindsInUse, inside, onPick = { pages.find(finding.copy(kind = it)) })
            isEmpty && finding?.looksForNothing == false -> Middle(inside) { NothingFound(finding, onNew = { acts.begin(title = it) }) }
            isEmpty -> Middle(inside) { FirstStep(onNew = { acts.begin() }) }
            else -> {
                val use = BoardUse(acts, dates(room.clock), choice, pages::choose)
                val onShare = { room.work.beginSharing(id) }.takeIf { opened.sharing != null }
                BoardList(drawn, layout, use, pages::openGroup, onShare, scroll, inside)
            }
        }
    }
}

// A step that has just been made is brought into sight and lit. One that the search would hide ends the search.
@Composable
private fun ShowMade(drawn: DrawnBoard, layout: BoardLayout, scroll: LazyListState, room: Roadmap, pages: RoadmapPages) {
    val made = room.work.made

    LaunchedEffect(drawn, made) {
        val first = made.firstOrNull() ?: return@LaunchedEffect
        if (drawn.query.revealed != first) return@LaunchedEffect
        if (drawn.board.hidesRevealed) {
            pages.closeFinding()
            return@LaunchedEffect
        }

        val place = layout.place(first) ?: return@LaunchedEffect
        room.work.lightMade()
        val seen = scroll.layoutInfo.visibleItemsInfo
        val isInSight = seen.any { it.index == place } && seen.last().index != place
        if (!isInSight) scroll.animateScrollToItem((place - 1).coerceAtLeast(0))
    }
}

@Composable
private fun BoardBar(
    roadmap: OpenRoadmap,
    isGraph: Boolean,
    room: Roadmap,
    pages: RoadmapPages,
    frame: BoardFrame,
    acts: OwnStepActs,
    lead: @Composable () -> Unit,
) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val hasSteps = roadmap.counts.total > 0
    val done = progress(roadmap.counts)
    val line = if (room.sharing.isOffline) stringResource(R.string.progress_and_offline, done) else done

    Box {
        TopBar(roadmapTitle(roadmap.title), line = line, onTitle = { isMenuOpen = true }, lead = lead) {
            OtherView(isGraph, hasSteps, acts::showBoard, onGraph = { pages.showGraph() })
        }

        Box(Modifier.align(Alignment.BottomStart).padding(start = 52.dp)) {
            TitleMenu(isMenuOpen, onDismiss = { isMenuOpen = false }, roadmap.id, room, pages, frame) {
                MenuDivider()
                FindAStep(hasSteps) {
                    isMenuOpen = false
                    pages.find(Finding())
                }
                MenuItem(
                    stringResource(R.string.select_steps),
                    onClick = {
                        isMenuOpen = false
                        room.work.settle()
                        pages.choose()
                    },
                    symbol = Design.drawable.check_circle,
                    enabled = hasSteps,
                )

                MenuDivider()
                if (roadmap.sharing != null) {
                    MenuItem(
                        stringResource(R.string.share),
                        onClick = {
                            isMenuOpen = false
                            room.work.settle()
                            room.work.beginSharing(roadmap.id)
                        },
                        symbol = Design.drawable.share,
                    )
                }
                MenuItem(
                    stringResource(R.string.roadmap_details),
                    onClick = {
                        isMenuOpen = false
                        room.work.settle()
                        pages.openAbout()
                    },
                    symbol = Design.drawable.info,
                )
            }
        }
    }
}

// The same steps as a map, or as a list again.
@Composable
internal fun OtherView(isGraph: Boolean, hasSteps: Boolean, onBoard: () -> Unit, onGraph: () -> Unit) {
    if (isGraph && hasSteps) {
        IconButton(Design.drawable.format_list_bulleted, stringResource(R.string.show_board), onBoard)
    } else {
        IconButton(Design.drawable.graph_3, stringResource(R.string.show_graph), onGraph, enabled = hasSteps)
    }
}

@Composable
internal fun FindAStep(hasSteps: Boolean, onClick: () -> Unit) =
    MenuItem(stringResource(R.string.find_a_step), onClick, symbol = Design.drawable.search, enabled = hasSteps)

// The way here, where another roadmap leads to this one. Else the other roadmaps, the last two at once and all of them a tap
// further, and what a sync has set aside, which takes the place of the second.
@Composable
private fun TitleMenu(
    isOpen: Boolean,
    onDismiss: () -> Unit,
    current: String,
    room: Roadmap,
    pages: RoadmapPages,
    frame: BoardFrame,
    ofThisRoadmap: @Composable () -> Unit,
) {
    val above = frame.above(current)
    val setAside = room.roadmaps.asideCount
    val near = room.roadmaps.listed.take(3).filter { it.id != current }.take(if (setAside == 0) 2 else 1)

    if (isOpen) ListInSight(room)

    Menu(isOpen, onDismiss, minWidth = 232.dp) {
        if (above.isEmpty()) {
            for (roadmap in near) {
                MenuItem(
                    roadmapTitle(roadmap.title, roadmap.isOnItsWay),
                    onClick = {
                        onDismiss()
                        pages.show(roadmap.id)
                        room.work.remember(roadmap.id)
                    },
                )
            }
            MenuItem(
                stringResource(R.string.all_roadmaps_and_more),
                onClick = {
                    onDismiss()
                    frame.onList()
                },
            )

            if (setAside > 0) {
                MenuDivider()
                MenuItem(
                    counted(R.plurals.set_aside, setAside),
                    onClick = {
                        onDismiss()
                        room.work.settle()
                        frame.onSetAside()
                    },
                    symbol = Design.drawable.inbox,
                )
            }
        } else {
            for (roadmap in above) {
                MenuItem(
                    roadmapTitle(roadmap.title),
                    onClick = {
                        onDismiss()
                        room.work.settle()
                        pages.goOutTo(roadmap.id)
                    },
                    symbol = Design.drawable.stacks,
                    line = roadmap.counts?.let { progress(it) },
                )
            }
        }

        ofThisRoadmap()
    }
}

// The count gives way to its number alone where both do not fit.
@Composable
private fun ChoiceBar(chosen: Chosen, onClose: () -> Unit, onAll: () -> Unit) {
    val said = counted(R.plurals.selected, chosen.count)
    val all = stringResource(if (chosen.isEverything && chosen.count > 0) R.string.deselect_all else R.string.select_all)
    val taken = widest(listOf(said), MaterialTheme.typography.titleLarge) + widest(listOf(all), MaterialTheme.typography.labelLarge)

    BoxWithConstraints {
        // The cross has 48 dp, and the button 16 at both of its sides.
        val fits = taken + 48.dp + 32.dp + Space.group <= maxWidth

        TopBar(if (fits) said else number(chosen.count), lead = { CloseButton(onClose) }) {
            Button(all, onAll, style = ButtonStyle.Text, size = ButtonSize.Small)
        }
    }
}

// The kinds that steps wear, to look for before anything is typed.
@Composable
internal fun Kinds(kinds: List<Kind>, inside: PaddingValues, onPick: (Hue) -> Unit) {
    val scroll = rememberLazyListState()

    LazyColumn(
        Modifier.fillMaxSize().padding(inside).fade(scroll),
        scroll,
        contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
        verticalArrangement = Arrangement.spacedBy(RowGap),
    ) {
        itemsIndexed(kinds, key = { _, kind -> kind.hue }) { at, kind ->
            ListRow(
                RowWords(kindName(kind)),
                voice = RowVoice.Body,
                place = RowPlace.at(at, kinds.size),
                acts = RowActs(onTap = { onPick(kind.hue) }),
                lead = { Icon(painterResource(Design.drawable.disc), contentDescription = null, tint = kind.hue.colour) },
            )
        }
    }
}

@Composable
internal fun NothingFound(finding: Finding, onNew: ((String) -> Unit)?) {
    val words = finding.words.trim()

    if (words.isEmpty()) {
        StatePage(Design.drawable.search, stringResource(R.string.no_steps_of_kind))
        return
    }
    StatePage(Design.drawable.search, stringResource(R.string.no_steps_match, words)) {
        onNew?.let { Button(stringResource(R.string.new_step_named, words), onClick = { it(words) }) }
    }
}

@Composable
private fun FirstStep(onNew: () -> Unit) {
    StatePage(
        Design.drawable.map,
        stringResource(R.string.your_first_step),
        words = stringResource(R.string.a_place_to_start),
    ) { Button(stringResource(R.string.new_step), onNew) }
}

@Composable
internal fun Middle(inside: PaddingValues, content: @Composable () -> Unit) {
    Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) { content() }
}

// One roadmap that is not here, or cannot be read, does not close the way to the others.
@Composable
private fun ClosedBoard(
    id: String,
    room: Roadmap,
    pages: RoadmapPages,
    frame: BoardFrame,
    lead: @Composable () -> Unit,
    content: @Composable () -> Unit,
) {
    val listing = room.roadmaps.listed.find { it.id == id }.takeIf { room.roadmaps.listed.size > 1 }
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }

    ListInSight(room)

    RoomPage(
        bar = {
            Box {
                TopBar(listing?.let { roadmapTitle(it.title, it.isOnItsWay) }, onTitle = { isMenuOpen = true }, lead = lead)
                Box(Modifier.align(Alignment.BottomStart).padding(start = 52.dp)) {
                    TitleMenu(isMenuOpen, onDismiss = { isMenuOpen = false }, id, room, pages, frame) {}
                }
            }
        },
        snackbar = frame.snackbar,
    ) { inside -> Middle(inside, content) }
}

@Composable
internal fun Unread(onTryAgain: () -> Unit) {
    val tells = if (isPhone()) R.string.copy_on_phone_unread else R.string.copy_on_device_unread

    StatePage(StateSymbol.Unread, stringResource(R.string.roadmap_not_loaded), words = stringResource(tells)) {
        Button(stringResource(Design.string.try_again), onTryAgain)
    }
}

// In the place of a roadmap that is not here yet, or of all of them. It turns only while it can come: where the network is
// away it says so, and goes on by itself. Why the person is not signed in any more is told with the way to sign in.
@Composable
internal fun OnItsWay(awaits: Awaits, isOneRoadmap: Boolean) {
    when (awaits) {
        Awaits.Answers -> LoadingPage(says = if (isOneRoadmap) null else stringResource(R.string.still_syncing))
        Awaits.Network -> {
            val tells = if (isPhone()) R.string.roadmap_not_on_phone else R.string.roadmap_not_on_device
            StatePage(
                StateSymbol.Offline,
                stringResource(R.string.needs_a_connection),
                words = if (isOneRoadmap) stringResource(tells) else null,
            )
        }
        Awaits.SignIn, Awaits.Update -> Unit
    }
}

// A group that the Board shows a part of, or only names.
@Composable
fun GroupPage(group: BoardGroup, reading: BoardReading, room: Roadmap, pages: RoadmapPages, snackbar: @Composable () -> Unit) {
    val scroll = rememberLazyListState()
    val drawn = reading.board(room.roadmaps, stands = room.work.isSettling || scroll.isScrollInProgress)
    val roadmap = (reading.opening as? Opening.Read)?.roadmap

    RoomPage(bar = { GroupBar(group, roadmap, pages::closeGroup) }, snackbar = snackbar) { inside ->
        if (roadmap == null || drawn == null) return@RoomPage

        GroupRows(group, drawn, stepActs(roadmap, pages, room), room.clock, scroll, inside)
    }
}

@Composable
internal fun GroupBar(group: BoardGroup, roadmap: OpenRoadmap?, onBack: () -> Unit) {
    val title = when (group) {
        BoardGroup.Locked -> R.string.locked
        BoardGroup.Done -> R.string.steps_done
    }

    TopBar(stringResource(title), line = roadmap?.let { roadmapTitle(it.title) }, lead = { BackButton(onBack) })
}

@Composable
internal fun GroupRows(group: BoardGroup, drawn: DrawnBoard, acts: StepActs, clock: Clock, scroll: LazyListState, inside: PaddingValues) {
    val use = BoardUse(acts, dates(clock), choice = null, onChoose = {})

    when (group) {
        BoardGroup.Locked -> GroupList(StepState.Locked, drawn.locked, use, scroll, inside)
        // Until the query that unfolds it is read, the group is only counted.
        BoardGroup.Done -> if (drawn.query.isDoneUnfolded) GroupList(StepState.Done, drawn.done, use, scroll, inside)
    }
}
