package works.windmill.gym.coach

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.bars.fade
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.coach.answer.AnswerBlock
import works.windmill.gym.coach.answer.AnswerBlockView
import works.windmill.gym.coach.proposal.ProposalActs
import works.windmill.gym.coach.proposal.ProposalReader
import works.windmill.gym.log.LogDates

// A reader who is this near the oldest part has more of them read, so that nobody waits for them.
private const val AHEAD = 12

// Further than any conversation is long under its last part, which the list takes for its end.
private const val TO_THE_END = 1_000_000

// One who drags so far from the end reads there, and what arrives leaves them be. So near it they follow again.
private val LeavesAt = 120.dp
private val ReturnsAt = 44.dp

// A held answer has its ground so far around it.
private val AroundAnswer = Space.close

internal class ProposalPlace(val reader: ProposalReader, val isWorkoutOpen: Boolean, val acts: ProposalActs)

internal class TranscriptActs(
    val onOlder: () -> Unit,
    val onLink: (String) -> Unit,
    val onCopy: (String) -> Unit,
    val onSelect: (String?) -> Unit,
    val onSteps: (String) -> Unit,
    val onPhoto: (String) -> Unit,

    // What a proposal is read with, and what one can do with it.
    val proposals: ProposalPlace,

    // One that is none has no button. What was made opens where the room has a page for it.
    val onRoutine: ((String) -> Unit)? = null,
    val onNote: ((Note) -> Unit)? = null,
    val onReport: ((Message.Answer) -> Unit)? = null,
    val onSignIn: (() -> Unit)? = null,
    val onKeep: (() -> Unit)? = null,
)

// A conversation from its oldest part in sight to its newest. It opens at its end and stays there as an answer arrives,
// until one drags away from it to read.
@Composable
internal fun TranscriptList(
    conversation: Conversation,
    items: List<TalkItem>,
    selecting: String?,
    talks: Talks,
    dates: LogDates,
    scroll: LazyListState,
    acts: TranscriptActs,
    modifier: Modifier = Modifier,
) {
    var isFollowing by rememberSaveable { mutableStateOf(true) }
    var held by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val lit = MaterialTheme.colorScheme.primaryContainer

    // Not while a finger or a fling moves it.
    remember(conversation) {
        if (isFollowing && !scroll.isScrollInProgress && items.isNotEmpty()) scroll.requestScrollToItem(items.lastIndex, TO_THE_END)
    }

    LaunchedEffect(scroll) {
        snapshotFlow { scroll.isScrollInProgress to scroll.leftToTheEnd }.collect { (moves, left) ->
            if (moves) isFollowing = with(density) { left <= (if (isFollowing) LeavesAt else ReturnsAt).toPx() }
        }
    }

    // The keyboard and a growing field take their room from its end.
    LaunchedEffect(scroll) {
        snapshotFlow { scroll.layoutInfo.viewportSize.height }.collect {
            val last = scroll.layoutInfo.totalItemsCount - 1
            if (isFollowing && !scroll.isScrollInProgress && last >= 0) scroll.requestScrollToItem(last, TO_THE_END)
        }
    }

    val isNearOldest by remember(scroll) { derivedStateOf { scroll.firstVisibleItemIndex < AHEAD && scroll.canScrollBackward } }
    LaunchedEffect(isNearOldest, items) { if (isNearOldest) acts.onOlder() }

    val place = remember(scroll) { SelectingPlace(scroll) }
    SideEffect { place.items = items }
    fun stopSelecting() {
        place.leave()
        acts.onSelect(null)
    }
    BackHandler(enabled = selecting != null, onBack = ::stopSelecting)

    Box(modifier.fillMaxSize()) {
        LazyColumn(
            Modifier
                .fillMaxSize()
                .fade(scroll)
                .pointerInput(selecting) {
                    if (selecting != null) detectTapGestures { if (!place.holds(it.y)) stopSelecting() }
                },
            scroll,
            contentPadding = PaddingValues(start = Space.side, top = Space.close, end = Space.side, bottom = Space.side),
        ) {
            itemsIndexed(items, key = { _, item -> item.key }, contentType = { _, item -> item::class }) { at, item ->
                val gap = item.gap(items.getOrNull(at - 1))

                when (item) {
                    is TalkItem.Written -> HeldWords(
                        answerActs(item.answer, acts, onSelect = { place.enter(item.answer.id) }),
                        Modifier
                            .fillMaxWidth()
                            .drawBehind { if (held == item.answer.id) drawGround(lit, item.at, item.isLast, gap) }
                            .padding(top = gap),
                        onHeld = { isHeld -> held = item.answer.id.takeIf { isHeld } },
                    ) { AnswerBlockView(item.block, acts.onLink, arrival = item.arrival) }

                    is TalkItem.Selectable -> SelectableAnswer(item.blocks, gap, at, place, acts.onLink)

                    is TalkItem.Stamp,
                    is TalkItem.Photo,
                    is TalkItem.Asked,
                    is TalkItem.Stands,
                    is TalkItem.Foot,
                    is TalkItem.NeedsAccount,
                    is TalkItem.Routines,
                    is TalkItem.OnlyHere,
                    is TalkItem.SavedNote,
                    is TalkItem.MadeMovement,
                    is TalkItem.Proposed,
                    is TalkItem.GoneProposals,
                    -> Box(Modifier.fillMaxWidth().padding(top = gap)) { TalkPart(item, talks, dates, acts) }
                }
            }
        }

        if (!isFollowing) {
            IconButton(
                Design.drawable.arrow_downward,
                stringResource(R.string.jump_to_latest),
                onClick = {
                    isFollowing = true
                    scope.launch { scroll.animateScrollToItem(items.lastIndex, TO_THE_END) }
                },
                Modifier.align(Alignment.BottomEnd).padding(Space.close),
                IconButtonStyle.Small,
            )
        }
    }
}

// How far its end lies under what is in sight, and beyond all measure where that is another part.
private val LazyListState.leftToTheEnd: Float
    get() {
        val last = layoutInfo.visibleItemsInfo.lastOrNull() ?: return 0f
        if (last.index < layoutInfo.totalItemsCount - 1) return Float.POSITIVE_INFINITY

        return (last.offset + last.size + layoutInfo.afterContentPadding - layoutInfo.viewportEndOffset).toFloat()
    }

@Composable
private fun answerActs(answer: Message.Answer, acts: TranscriptActs, onSelect: () -> Unit): List<HeldAct> = listOfNotNull(
    HeldAct(stringResource(R.string.copy_answer), Design.drawable.content_copy) { acts.onCopy(answer.text) },
    // Its words stand still first.
    HeldAct(stringResource(R.string.select_text), Design.drawable.match_case) {
        onSelect()
        acts.onSelect(answer.id)
    }.takeIf { answer.standing !is Standing.Working && answer.standing != Standing.WorkingElsewhere },
    acts.onReport?.let { report -> HeldAct(stringResource(R.string.report_answer), Design.drawable.flag) { report(answer) } },
)

// The ground of one answer, in as many parts as it has blocks.
private fun DrawScope.drawGround(ink: Color, block: Int, isLast: Boolean, gap: Dp) {
    val isFirst = block == 0
    val around = AroundAnswer.toPx()
    val top = if (isFirst) gap.toPx() - around else 0f
    val bottom = if (isLast) size.height + around else size.height

    val round = CornerRadius(Space.line.toPx())
    val above = if (isFirst) round else CornerRadius.Zero
    val below = if (isLast) round else CornerRadius.Zero
    val area = RoundRect(Rect(-around, top, size.width + around, bottom), above, above, below, below)
    drawPath(Path().apply { addRoundRect(area) }, ink)
}

// The words of a whole answer under the phone's own handles. What stood at the top of the page stays there.
@Composable
private fun SelectableAnswer(blocks: List<AnswerBlock>, gap: Dp, at: Int, place: SelectingPlace, onLink: (String) -> Unit) {
    val lit = MaterialTheme.colorScheme.primaryContainer

    Box(Modifier.fillMaxWidth().drawBehind { drawGround(lit, block = 0, isLast = true, gap) }.padding(top = gap)) {
        SelectionContainer {
            Column {
                blocks.forEachIndexed { index, block ->
                    val above = if (index == 0) 0.dp else block.gap(blocks[index - 1])
                    AnswerBlockView(
                        block,
                        onLink,
                        Modifier.onPlaced { place.found(index, at, it.positionInParent().y) }.padding(top = above),
                    )
                }
            }
        }
    }
}

// Keeps the answer where it was as it becomes one part of the list and many again.
private class SelectingPlace(private val scroll: LazyListState) {
    private class Anchor(val block: Int, val offset: Int)

    var items: List<TalkItem> = emptyList()
    private var anchor: Anchor? = null
    private val tops = mutableMapOf<Int, Float>()

    fun enter(answer: String) {
        tops.clear()
        anchor = scroll.layoutInfo.visibleItemsInfo.firstNotNullOfOrNull { seen ->
            val block = (items.getOrNull(seen.index) as? TalkItem.Written)?.takeIf { it.answer.id == answer }
            block?.let { Anchor(it.at, seen.offset) }
        }
    }

    fun found(block: Int, item: Int, top: Float) {
        tops[block] = top
        val wanted = anchor?.takeIf { it.block == block } ?: return
        anchor = null
        scroll.requestScrollToItem(item, top.roundToInt() - wanted.offset)
    }

    fun leave() {
        val shown = scroll.layoutInfo.visibleItemsInfo.find { items.getOrNull(it.index) is TalkItem.Selectable } ?: return
        val (block, top) = tops.entries.sortedBy { it.key }.firstOrNull { shown.offset + it.value >= 0 } ?: return
        scroll.requestScrollToItem(shown.index + block, -(shown.offset + top.roundToInt()))
    }

    fun holds(y: Float): Boolean = scroll.layoutInfo.visibleItemsInfo.any {
        items.getOrNull(it.index) is TalkItem.Selectable && y - scroll.layoutInfo.beforeContentPadding in it.offset.toFloat()..(it.offset + it.size).toFloat()
    }
}
