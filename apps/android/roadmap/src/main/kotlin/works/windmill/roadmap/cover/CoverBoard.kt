package works.windmill.roadmap.cover

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import java.time.Clock
import works.windmill.design.R as Design
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.over.handOn
import works.windmill.design.state.StatePage
import works.windmill.roadmap.BoardGroup
import works.windmill.roadmap.Finding
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.BoardFoot
import works.windmill.roadmap.board.BoardLayout
import works.windmill.roadmap.board.BoardList
import works.windmill.roadmap.board.BoardReading
import works.windmill.roadmap.board.BoardUse
import works.windmill.roadmap.board.DrawnBoard
import works.windmill.roadmap.board.FIND_IS_NEEDED
import works.windmill.roadmap.board.FindAStep
import works.windmill.roadmap.board.FindFoot
import works.windmill.roadmap.board.GroupBar
import works.windmill.roadmap.board.GroupRows
import works.windmill.roadmap.board.Kinds
import works.windmill.roadmap.board.Middle
import works.windmill.roadmap.board.NothingFound
import works.windmill.roadmap.board.OtherView
import works.windmill.roadmap.board.StepActs
import works.windmill.roadmap.dates
import works.windmill.roadmap.graph.GraphPage
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.progress
import works.windmill.roadmap.roadmapTitle

// Somebody else's steps as a map or as a list, under a bar that says whose they are not.
@Composable
internal fun CoverBoard(
    roadmap: OpenRoadmap,
    reading: BoardReading,
    acts: StepActs,
    objections: Objections?,
    pages: RoadmapPages,
    clock: Clock,
    lead: @Composable () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val open = pages.open
    val finding = open.finding
    val hasSteps = roadmap.counts.total > 0
    val bar = @Composable { CoverBar(roadmap, open.isGraph, acts, objections, pages, lead) }

    if (open.isGraph && hasSteps) {
        GraphPage(reading.map.drawn, open, acts, pages, bar, plus = {}, snackbar)
        return
    }

    val own = rememberLazyListState()
    val ofSearch = rememberSaveable(finding, saver = LazyListState.Saver) { LazyListState() }
    val scroll = if (finding?.looksForNothing == false) ofSearch else own
    val drawn = reading.board(reading.opening, stands = scroll.isScrollInProgress) ?: return RoomPage(bar) { }
    val layout = remember(drawn, finding == null) {
        BoardLayout(drawn, isWhole = finding?.looksForNothing == false, isOwn = false)
    }

    BackHandler(enabled = open.trail.isEmpty() && open.group == null && finding != null, onBack = pages::closeFinding)

    RoomPage(
        bar,
        foot = {
            val onFind = { pages.find(Finding()) }.takeIf { roadmap.counts.total > FIND_IS_NEEDED }
            when {
                finding != null -> FindFoot(finding, roadmap.kindsInUse, pages::find, pages::closeFinding)
                acts.door != null || onFind != null -> BoardFoot(acts.door, onFind, plus = {})
            }
        },
        snackbar,
    ) { inside ->
        val board = drawn.board
        val isEmpty = board.upNext.count + board.locked.count + board.done.count == 0

        when {
            finding?.looksForNothing == true && roadmap.kindsInUse.size > 1 ->
                Kinds(roadmap.kindsInUse, inside, onPick = { pages.find(finding.copy(kind = it)) })
            isEmpty && finding?.looksForNothing == false -> Middle(inside) { NothingFound(finding, onNew = null) }
            isEmpty -> Middle(inside) { StatePage(Design.drawable.map, stringResource(R.string.no_steps_yet)) }
            else -> {
                val use = BoardUse(acts, dates(clock), choice = null, onChoose = {})
                BoardList(drawn, layout, use, pages::openGroup, onShare = null, scroll, inside)
            }
        }
    }
}

@Composable
private fun CoverBar(
    roadmap: OpenRoadmap,
    isGraph: Boolean,
    acts: StepActs,
    objections: Objections?,
    pages: RoadmapPages,
    lead: @Composable () -> Unit,
) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val hasSteps = roadmap.counts.total > 0
    val title = roadmapTitle(roadmap.title)
    val context = LocalContext.current

    Box {
        TopBar(
            title,
            line = stringResource(R.string.shared_roadmap_and_progress, progress(roadmap.counts)),
            onTitle = { isMenuOpen = true },
            lead = lead,
        ) { OtherView(isGraph, hasSteps, acts::showBoard, onGraph = { pages.showGraph() }) }

        Box(Modifier.align(Alignment.BottomStart).padding(start = 52.dp)) {
            Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, minWidth = 232.dp) {
                FindAStep(hasSteps) {
                    isMenuOpen = false
                    pages.find(Finding())
                }

                roadmap.sharing?.link?.let { link ->
                    MenuDivider()
                    MenuItem(
                        stringResource(R.string.share),
                        onClick = {
                            isMenuOpen = false
                            context.handOn(link, title)
                        },
                        symbol = Design.drawable.share,
                    )
                }

                if (objections != null) {
                    MenuDivider()
                    MenuItem(
                        stringResource(R.string.report_roadmap),
                        onClick = {
                            isMenuOpen = false
                            objections.onReport()
                        },
                        symbol = Design.drawable.flag,
                    )
                    MenuItem(
                        stringResource(R.string.block_this_person),
                        onClick = {
                            isMenuOpen = false
                            objections.onBlock()
                        },
                        symbol = Design.drawable.block,
                    )
                }
            }
        }
    }
}

@Composable
internal fun CoverGroup(
    group: BoardGroup,
    roadmap: OpenRoadmap,
    reading: BoardReading,
    acts: StepActs,
    pages: RoadmapPages,
    clock: Clock,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()
    val drawn: DrawnBoard? = reading.board(reading.opening, stands = scroll.isScrollInProgress)

    RoomPage(
        bar = { GroupBar(group, roadmap, pages::closeGroup) },
        foot = { acts.door?.let { Foot { it.Wide(step = null) } } },
        snackbar,
    ) { inside -> if (drawn != null) GroupRows(group, drawn, acts, clock, scroll, inside) }
}
