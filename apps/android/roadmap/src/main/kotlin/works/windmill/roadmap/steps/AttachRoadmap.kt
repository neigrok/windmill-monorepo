package works.windmill.roadmap.steps

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.retain.retain
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.SearchField
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.rows.chosenGround
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.board.Middle
import works.windmill.roadmap.kept.LeadsBack
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Openable
import works.windmill.roadmap.kept.OpenableRow
import works.windmill.roadmap.kept.OpenedRoadmap
import works.windmill.roadmap.kept.OpenedState
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.StepChange
import works.windmill.roadmap.kept.areComing
import works.windmill.roadmap.lists.NoneFound
import works.windmill.roadmap.lists.copiedText
import works.windmill.roadmap.progress
import works.windmill.roadmap.refusalWords
import works.windmill.roadmap.roadmapTitle
import works.windmill.roadmap.sharing.CopiedLinkRow
import works.windmill.roadmap.sharing.ForkFirst
import works.windmill.roadmap.sharing.ForkUnderWay
import works.windmill.roadmap.sharing.PastedLink
import works.windmill.roadmap.sharing.sharedRoadmap

// Deeper ones stand no further in, or a narrow screen has no room for their names.
private const val DEEPEST_INDENT = 4

// What there is to choose from at one moment, and the roadmap that the step opens.
private class Offered(val roadmaps: Openable, val current: OpenedRoadmap?)

// How long a copy that is made is waited for.
private val LONGEST_ARRIVAL = 15.seconds

// The person's roadmaps, for this step to open one of them or none again. A tap chooses at once and goes back. Those that
// lead back here say how, and cannot be chosen. While others are coming, none is said to be missing. A pasted link chooses
// one of theirs too, and leads to somebody else's, which they first make their own by a copy.
@Composable
fun AttachRoadmap(
    step: ListedStep,
    roadmap: OpenRoadmap,
    room: Roadmap,
    onBack: () -> Unit,
    snackbar: @Composable () -> Unit,
) {
    val roadmaps = room.roadmaps
    val shared = room.work.store.shared
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val scroll = rememberLazyListState()
    val typed = rememberTextFieldState()
    val words = typed.text.toString().trim()

    // None until the list was opened once. It begins with the way to the one that is open in sight.
    var unfolded by rememberSaveable { mutableStateOf<List<String>?>(null) }
    var offered by retain { mutableStateOf<Offered?>(null) }
    var rows by retain { mutableStateOf<List<OpenableRow>?>(null) }
    var refusal by remember { mutableStateOf<Refusal?>(null) }
    var isChoosing by remember { mutableStateOf(false) }

    var link by rememberSaveable(stateSaver = PastedLink.Saver) { mutableStateOf(null) }
    val linked = (link as? PastedLink.ToShared)?.roadmap
    val seen by produceState<Opening?>(null, linked) {
        value = null
        if (linked != null) shared.seen(linked).collect { value = it }
    }
    val readable = (seen as? Opening.Read)?.roadmap

    LaunchedEffect(roadmap, roadmaps) {
        val page = step.page(roadmap) ?: return@LaunchedEffect onBack()
        val openable = roadmap.openable()
        if (openable == null) {
            refusal = Refusal.Other
            return@LaunchedEffect
        }

        val current = page.step.row.opens
        unfolded = unfolded ?: current?.let { openable.above(it.id) }.orEmpty()
        offered = Offered(openable, current)
    }
    LaunchedEffect(offered, words, unfolded) {
        rows = offered?.roadmaps?.rows(words, unfolded.orEmpty().toSet())
    }

    // Its row and the way on from it stand at the two ends of the page.
    LaunchedEffect(readable != null) { if (readable != null) scroll.animateScrollToItem(0) }
    LaunchedEffect(link) {
        if (link is PastedLink.Copied) {
            delay(LONGEST_ARRIVAL)
            link = null
        }
    }
    // A copy comes to be the person's own, and so may the roadmap itself as they sign in.
    LaunchedEffect(link, offered) {
        val coming = (link as? PastedLink.Copied)?.copyId ?: linked
        if (coming != null && offered?.roadmaps?.row(coming) != null) link = null
    }

    val choose = { chosen: String? ->
        when {
            chosen == offered?.current?.id -> onBack()
            !isChoosing -> {
                isChoosing = true
                scope.launch {
                    refusal = step.changed(StepChange.OpenRoadmap(chosen))
                    isChoosing = false
                    if (refusal == null) onBack()
                }
            }
        }
    }

    fun paste() {
        val own = offered?.roadmaps ?: return

        scope.launch {
            val pasted = PastedLink.followed(copiedText(context, clipboard), own, shared)
            link = pasted
            refusal = null

            if (pasted !is PastedLink.ToOwn) return@launch
            if (pasted.leadsBack == null) return@launch choose(pasted.roadmap)
            typed.clearText()
            unfolded = unfolded.orEmpty() + own.above(pasted.roadmap)
        }
    }

    RoomPage(
        bar = { TopBar(stringResource(R.string.opened_roadmap), lead = { BackButton(onBack) }) },
        foot = {
            Foot {
                when (val stands = link) {
                    is PastedLink.ToShared -> if (readable != null) ForkFirst(stands, room, onChange = { link = it })
                    is PastedLink.Copied -> ForkUnderWay()
                    PastedLink.Nowhere, is PastedLink.ToOwn, null -> Unit
                }
                SearchField(typed, stringResource(R.string.find_a_roadmap))
            }
        },
        snackbar = snackbar,
    ) { inside ->
        val shown = rows
        val current = offered?.current
        if (shown != null && shown.isEmpty() && words.isNotEmpty() && link == null) {
            Middle(inside) { NoneFound(words, roadmaps.areComing) }
            return@RoomPage
        }

        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            refusal?.let { why ->
                item("refusal") { RefusalLine(attachRefusal(why), Modifier.padding(horizontal = Space.side)) }
            }
            if (shown == null) return@LazyColumn

            if (current != null && words.isEmpty()) item("none") { NoneRow(current, onTap = { choose(null) }) }
            if (readable != null) sharedRoadmap(readable.title)
            if (shown.isNotEmpty()) item("head") { SectionHead(stringResource(R.string.your_roadmaps), voice = HeadVoice.Quiet) }
            itemsIndexed(shown, key = { _, row -> row.id }) { at, row ->
                RoadmapChoiceRow(
                    row,
                    RowPlace.at(at, shown.size),
                    isChosen = row.id == current?.id,
                    isUnfolded = words.isNotEmpty() || row.id in unfolded.orEmpty(),
                    onFold = { unfolded = unfolded.orEmpty().run { if (row.id in this) this - row.id else this + row.id } }
                        .takeIf { row.holdsOthers && words.isEmpty() },
                    onTap = { choose(row.id) },
                    Modifier.animateItem(),
                )
            }
            if (words.isEmpty() && !roadmaps.areComing && shown.all { it.leadsBack == LeadsBack.This }) {
                item("no others") { QuietLine(stringResource(R.string.no_other_roadmaps)) }
            }
            if (words.isNotEmpty() && shown.isEmpty()) item("none found") { NoneFound(words, roadmaps.areComing) }
            item("copied link") { CopiedLinkRow(link, seen, onPaste = ::paste) }
        }
    }
}

@Composable
private fun attachRefusal(why: Refusal) = if (why == Refusal.Other) stringResource(R.string.choice_not_saved) else refusalWords(why)

// A tap needs no question, since what is let go of stays where it is.
@Composable
private fun NoneRow(current: OpenedRoadmap, onTap: () -> Unit) {
    val stays = when (current.state) {
        OpenedState.Readable, OpenedState.LoopsBack -> stringResource(R.string.stays_and_is_ordinary, roadmapTitle(current.title))
        OpenedState.OnItsWay -> current.title?.let { stringResource(R.string.stays_and_is_ordinary, it) }
        OpenedState.Missing -> null
    }

    Column {
        ListRow(
            RowWords(stringResource(R.string.none)),
            Modifier.semantics { role = Role.RadioButton },
            voice = RowVoice.Body,
            place = RowPlace.Alone,
            acts = RowActs(onTap),
        )
        stays?.let { QuietLine(it) }
    }
}

@Composable
private fun RoadmapChoiceRow(
    row: OpenableRow,
    place: RowPlace,
    isChosen: Boolean,
    isUnfolded: Boolean,
    onFold: (() -> Unit)?,
    onTap: () -> Unit,
    modifier: Modifier,
) {
    val turn by animateFloatAsState(if (isUnfolded) 180f else 0f, label = "the fold's arrow")
    val leadsBack = row.leadsBack?.let { leadsBackWords(it) }
    val counts = row.counts?.let { progress(it) }
    val fold: (@Composable () -> Unit)? = onFold?.let {
        {
            val says = stringResource(if (isUnfolded) R.string.fold_steps else R.string.show_all)
            IconButton(Design.drawable.keyboard_arrow_down, says, it, Modifier.rotate(turn))
        }
    }

    // A tick and an arrow leave a reason no room beside them.
    val isEndTaken = isChosen || fold != null
    val title = roadmapTitle(row.title, row.isOnItsWay)
    val words = if (isEndTaken) {
        RowWords(title, second = listOfNotNull(counts, leadsBack).joinToString(" · ").ifEmpty { null })
    } else {
        RowWords(title, second = counts, meta = leadsBack)
    }

    ListRow(
        words,
        modifier.semantics {
            role = Role.RadioButton
            selected = isChosen
        },
        voice = if (leadsBack == null) RowVoice.Body else RowVoice.Quiet,
        place = place,
        acts = RowActs(onTap).takeIf { leadsBack == null },
        padding = PaddingValues(
            start = Space.side + Space.group * row.depth.coerceAtMost(DEEPEST_INDENT),
            top = Space.line,
            end = Space.side,
            bottom = Space.line,
        ),
        ground = chosenGround(isChosen),
        trail = if (!isEndTaken) null else ({
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (isChosen) {
                    Icon(painterResource(Design.drawable.check), contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                }
                fold?.invoke()
            }
        }),
    )
}

@Composable
internal fun leadsBackWords(leadsBack: LeadsBack): String = when (leadsBack) {
    LeadsBack.This -> stringResource(R.string.is_this_roadmap)
    LeadsBack.Holds -> stringResource(R.string.holds_this_roadmap)
    LeadsBack.Opens -> stringResource(R.string.opens_this_roadmap)
}
