package works.windmill.journal

import android.view.Window
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.text.selection.SelectionState
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.LocalPinnableContainer
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import java.time.LocalDate
import kotlinx.coroutines.launch
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.acts.KeepLine
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.SnackbarPlace
import works.windmill.design.over.rememberCopy
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

private val BetweenDays = 40.dp

// Clear of Write, for the note and its page to stand as one, where a window is high enough to spare it. Only a page that
// opens with its note stands so high: one that the note comes to later stays where it is, or it would slip from a finger.
private val UnderTheFirstPage = 136.dp

// Every page of the journal down to tonight's, which is written where it stands. The bar and the foot make way for the
// keyboard and come back as it goes: it covers the one, and the other slides away as it rises, and as a person reads on.
// Where a person `asksToWrite` as they come, tonight is written on at once. `onKeep` is there for as long as an account is
// offered that would keep the pages.
@Composable
fun JournalPage(
    writing: Writing,
    deletion: Deletion,
    earlier: EarlierPages,
    window: Window,
    refusedDays: Set<LocalDate> = emptySet(),
    onKeep: (() -> Unit)? = null,
    asksToWrite: Boolean = false,
    onAsked: () -> Unit = {},
    menu: @Composable () -> Unit,
) {
    val field = rememberSaveable(saver = PageField.Saver) { PageField() }
    val list = rememberLazyListState(earlier.count, initialFirstVisibleItemScrollOffset = TO_THE_FOOT)
    val slidingBar = remember { SlidingBar() }
    val said = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()

    val ime = WindowInsets.ime
    val density = LocalDensity.current
    val statusBar = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val tooLong = stringResource(R.string.too_long_for_a_page)
    val notDeleted = stringResource(R.string.page_not_deleted)

    val barAway = { slidingBar.away.coerceAtLeast(ime.getBottom(density).toFloat()) }
    val noteStands = writing.firstOpen == Writing.FirstOpen.NoteStands && earlier.count == 0
    val hasRoomToSpare = LocalWindowInfo.current.containerDpSize.height >= 600.dp && !largeText
    val keepsNoteRoom =
        writing.openedWithNote && writing.firstOpen != Writing.FirstOpen.Over && earlier.count == 0 && hasRoomToSpare
    val underTonight by animateDpAsState(if (keepsNoteRoom) UnderTheFirstPage else Space.part)

    // The place that the list kept is of another height, and tonight may lie below it.
    LaunchedEffect(field, list) {
        if (field.goesOn) list.scrollToItem(earlier.count, TO_THE_FOOT)
    }
    LaunchedEffect(asksToWrite) {
        if (asksToWrite) {
            list.scrollToItem(earlier.count, TO_THE_FOOT)
            field.writeOnceThere(window)
            onAsked()
        }
    }
    // It stays until the person closes it, or asks for a page again.
    LaunchedEffect(deletion.hasFailed) {
        if (deletion.hasFailed) {
            said.showSnackbar(notDeleted, withDismissAction = true, duration = SnackbarDuration.Indefinite)
            deletion.acknowledge()
        }
    }
    WritingEnds(writing, field)
    DeletionQuestion(deletion, tonight = writing.given.day)

    Scaffold(
        modifier = Modifier.nestedScroll(slidingBar),
        topBar = {
            TopBar(
                modifier = Modifier
                    .onSizeChanged { slidingBar.height = it.height.toFloat() }
                    .graphicsLayer { translationY = -barAway().coerceAtMost(size.height) },
                lead = menu,
            )
        },
        bottomBar = {
            Foot(Modifier.padding(top = Space.close)) {
                IconButton(
                    works.windmill.design.R.drawable.edit_square,
                    stringResource(R.string.write),
                    onClick = {
                        scope.launch {
                            list.animateScrollToFoot(tonight = earlier.count)
                            field.write(window)
                        }
                    },
                    modifier = Modifier.align(Alignment.End),
                    style = IconButtonStyle.Neutral,
                )
            }
        },
    ) { edges ->
        val bar = edges.calculateTopPadding() - statusBar
        val foot = PaddingValues(bottom = edges.calculateBottomPadding())

        // What is said stands under the page and not over it, or it would cover the line being written.
        Column(
            Modifier
                .padding(top = statusBar)
                .padding(foot)
                .consumeWindowInsets(foot)
                .imePadding(),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Pages(
                list,
                field,
                earlier,
                refusedDays,
                onWrite = { field.write(window) },
                onCopy = rememberCopy(said),
                onDelete = deletion::ask,
                room = PaddingValues(top = bar + Space.side, bottom = underTonight),
                modifier = Modifier
                    .weight(1f)
                    .fade(list) { (bar.toPx() - barAway()).coerceAtLeast(0f) },
            ) {
                DateLine(writing.given.day)
                Box {
                    field.Content(
                        writing,
                        window,
                        onRefused = {
                            val standing = said.currentSnackbarData
                            if (standing?.visuals?.message != tooLong) {
                                standing?.dismiss()
                                scope.launch { said.showSnackbar(tooLong) }
                            }
                        },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (noteStands) InkNote(caret = PageField.lineHeight() / 2, bar = statusBar + bar)
                }
                val trouble = writing.trouble ?: Writing.Trouble.NotBackedUp.takeIf { writing.given.day in refusedDays }
                trouble?.let { NotKept(it, comesIntoSight = !field.isWritten, onTryAgain = writing::save) }
                // Its words, and not the ground they are pressed on, stand in line with the page's.
                if (onKeep != null && !field.isWritten) KeepLine(onKeep, Modifier.offset(x = -Space.line))
            }
            SnackbarPlace(said)
        }
    }
}

// Only Back and the keyboard's own arrow end it: whoever went elsewhere comes back to the line they were on.
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WritingEnds(writing: Writing, field: PageField) {
    val density = LocalDensity.current
    val ime = WindowInsets.ime
    val target = WindowInsets.imeAnimationTarget
    val screen = LocalWindowInfo.current

    fun end() {
        writing.save()
        field.rest()
    }

    LaunchedEffect(writing, field, ime, target, density, screen) {
        val keyboards = snapshotFlow {
            val height = target.getBottom(density)

            Keyboard(isUp = height > 0, isGliding = ime.getBottom(density) != height, isInFront = screen.isWindowFocused)
        }
        Keyboard.watch(keyboards, ::end)
    }

    // The keyboard takes Back for itself, but not always, and one with keys of its own never does.
    BackHandler(enabled = field.isWritten, onBack = ::end)

    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { writing.save() }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { writing.save() }
}

@Composable
private fun Pages(
    list: LazyListState,
    field: PageField,
    earlier: EarlierPages,
    refusedDays: Set<LocalDate>,
    onWrite: () -> Unit,
    onCopy: (words: String) -> Unit,
    onDelete: (LocalDate) -> Unit,
    room: PaddingValues,
    modifier: Modifier,
    tonight: @Composable () -> Unit,
) {
    val selected = rememberSaveable(saver = SelectionState.Saver) { SelectionState() }
    val write by rememberUpdatedState(onWrite)
    val pages by rememberUpdatedState(earlier)
    val placed = rememberCaretInSight(field, list)
    val closesUp = earlier.count > 0 && isKeyboardAway() && !field.isWritten

    SelectionContainer(
        selected,
        modifier
            .fillMaxSize()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)),
    ) {
        LazyColumn(
            state = list,
            modifier = Modifier
                .fillMaxSize()
                .onPlaced(placed)
                .pointerInput(list, selected) {
                    // The words are let go of before the finger leaves, so they are looked for as it lands.
                    var letsGo = false
                    detectTapGestures(onPress = { letsGo = selected.selectedTexts.isNotEmpty() }) { tap ->
                        if (!letsGo && list.writesAt(tap.y, tonight = pages.count)) write()
                    }
                },
            contentPadding = room,
            verticalArrangement = Arrangement.spacedBy(BetweenDays, Alignment.Bottom),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            items(earlier.count, key = { earlier.page(it).day.toString() }) { at ->
                val page = earlier.page(at)

                Day(closingUp(closesUp)) {
                    EarlierPage(page, isBackedUp = page.day !in refusedDays, onCopy, onDelete = { onDelete(page.day) })
                }
            }

            item(TONIGHT) {
                KeptWhile(field.isWritten)
                Day(closingUp(closesUp)) { DisableSelection(tonight) }
            }
        }
    }
}

@Composable
private fun Day(modifier: Modifier, content: @Composable () -> Unit) {
    Box(modifier.widthIn(max = ColumnWidth).fillMaxWidth().padding(horizontal = Space.group)) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.line)) { content() }
    }
}

// The pages close up over one that is deleted. While the keyboard moves, or a line is added, they are to follow at once.
private fun LazyItemScope.closingUp(isStill: Boolean): Modifier {
    if (isStill) return Modifier.animateItem(fadeInSpec = null)

    return Modifier.animateItem(fadeInSpec = null, placementSpec = null, fadeOutSpec = null)
}

@Composable
private fun isKeyboardAway(): Boolean {
    val ime = WindowInsets.ime
    val density = LocalDensity.current

    return remember(ime, density) { derivedStateOf { ime.getBottom(density) == 0 } }.value
}

// A list lets go of what is scrolled out of sight, and the field would take the keyboard with it.
@Composable
private fun KeptWhile(isWritten: Boolean) {
    val place = LocalPinnableContainer.current

    DisposableEffect(place, isWritten) {
        val pin = if (isWritten) place?.pin() else null
        onDispose { pin?.release() }
    }
}

// Starts the watch over the caret's line and answers with who is to be told where the list was placed.
@Composable
private fun rememberCaretInSight(field: PageField, list: LazyListState): (LayoutCoordinates) -> Unit {
    val root = LocalView.current
    val density = LocalDensity.current
    var placed by remember { mutableStateOf<LayoutCoordinates?>(null) }

    DisposableEffect(field, list, root, density) {
        val watch = CaretInSight(field, list) {
            val bounds = placed?.takeIf(LayoutCoordinates::isAttached)?.boundsInWindow()

            bounds?.let { with(density) { it.top + Space.group.toPx()..it.bottom - Space.part.toPx() } }
        }
        val drawn = root.viewTreeObserver
        drawn.addOnPreDrawListener(watch)

        onDispose { root.viewTreeObserver.removeOnPreDrawListener(watch) }
    }

    return { placed = it }
}

// A tap writes on tonight's page and on empty ground, while tonight is on the screen. A reader is never thrown to the end.
private fun LazyListState.writesAt(y: Float, tonight: Int): Boolean {
    val shown = layoutInfo.visibleItemsInfo
    val top = layoutInfo.viewportStartOffset
    val tapped = shown.find { y + top >= it.offset && y + top < it.offset + it.size }

    return shown.any { it.index == tonight } && (tapped == null || tapped.index == tonight)
}

// The way to the foot is seen where the phone has its animations on. A long page's last line lies below its first.
private suspend fun LazyListState.animateScrollToFoot(tonight: Int) {
    animateScrollToItem(tonight)

    val page = layoutInfo.visibleItemsInfo.find { it.index == tonight } ?: return
    val foot = layoutInfo.viewportEndOffset - layoutInfo.afterContentPadding
    animateScrollBy((page.offset + page.size - foot).toFloat())
}

private const val TONIGHT = "tonight"

// More than any page is high: the list stops at its own foot.
private const val TO_THE_FOOT = 1_000_000
