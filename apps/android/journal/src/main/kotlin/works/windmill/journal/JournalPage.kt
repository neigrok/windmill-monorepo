package works.windmill.journal

import android.view.Window
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.interaction.collectIsDraggedAsState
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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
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
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.LocalPinnableContainer
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.time.LocalDate
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import works.windmill.core.SpokenPage
import works.windmill.core.TalkAnswer
import works.windmill.core.TalkShown
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.acts.KeepLine
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.SheetHeight
import works.windmill.design.over.SnackbarPlace
import works.windmill.design.over.halfSheet
import works.windmill.design.over.rememberCopy
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.design.theme.wideWindow
import works.windmill.journal.talk.Talk
import works.windmill.journal.talk.TalkAnswers
import works.windmill.journal.talk.TalkFinger
import works.windmill.journal.talk.TalkFoot
import works.windmill.journal.talk.TalkStage
import works.windmill.journal.talk.stage

private val BetweenDays = 40.dp

// Clear of Write, for the note and its page to stand as one, where a window is high enough to spare it. Only a page that
// opens with its note stands so high: one that the note comes to later stays where it is, or it would slip from a finger.
private val UnderTheFirstPage = 136.dp

// Every page of the journal down to tonight's, which is written where it stands. The bar and the foot make way for the
// keyboard and come back as it goes: it covers the one, and the other slides away as it rises, and as a person reads on.
// The echoes of a page are read under it, on a sheet that leaves the pages in use. A person who follows one stands on the
// page it came from, with a bar in the sheet's place that leads back to tonight.
// Where a person `asksToWrite` as they come, tonight is written on at once. `onKeep` is there for as long as an account is
// offered that would keep the pages, and `onReadAgain` for as long as they could not be read once more. While the page
// `isWaiting` for an answer that is asked for over it, nobody writes. Where there is a `talk`, tonight is also spoken, and
// while a take runs nobody types and the page stands alone with it.
@Composable
fun JournalPage(
    writing: Writing,
    deletion: Deletion,
    earlier: EarlierPages,
    lookingBack: LookingBack,
    window: Window,
    refusedDays: Set<LocalDate> = emptySet(),
    onKeep: (() -> Unit)? = null,
    isWaiting: Boolean = false,
    asksToWrite: Boolean = false,
    onAsked: () -> Unit = {},
    talk: Talk? = null,
    onNoteShown: () -> Unit = {},
    onReadAgain: (() -> Unit)? = null,
    menu: @Composable () -> Unit,
) = Box {
    val field = rememberSaveable(saver = PageField.Saver) { PageField() }
    val list = rememberLazyListState(earlier.count, initialFirstVisibleItemScrollOffset = TO_THE_FOOT)
    val walk = rememberSaveable(saver = Walk.Saver) { Walk() }
    val slidingBar = remember { SlidingBar() }
    val said = remember { SnackbarHostState() }
    val finger = remember { TalkFinger() }
    val scope = rememberCoroutineScope()

    val ime = WindowInsets.ime
    val density = LocalDensity.current
    val statusBar = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val tooLong = stringResource(R.string.too_long_for_a_page)
    val notDeleted = stringResource(R.string.page_not_deleted)
    val answerNotSent = stringResource(R.string.answer_not_sent)

    val take = talk?.shown?.stage ?: TalkStage.Rests
    val isSpoken = take != TalkStage.Rests
    val spoken = spokenPage(talk)
    val lit = talk?.shown?.litWords(writing.given.words)

    val barAway = { slidingBar.away.coerceAtLeast(ime.getBottom(density).toFloat()) }
    val noteStands = writing.firstOpen == Writing.FirstOpen.NoteStands && earlier.count == 0 && !isWaiting
    val hasRoomToSpare = LocalWindowInfo.current.containerDpSize.height >= 600.dp && !largeText
    val keepsNoteRoom =
        writing.openedWithNote && writing.firstOpen != Writing.FirstOpen.Over && earlier.count == 0 && hasRoomToSpare

    val endWriting = {
        writing.save()
        field.rest()
    }
    val echoCount = @Composable { day: LocalDate ->
        val count = lookingBack.on(day).size

        if (count > 0) {
            EchoCount(
                count,
                isOpen = day == lookingBack.day && lookingBack.height != SheetHeight.Down,
                isNew = day == lookingBack.arrivedOn && !field.isWritten,
                onSeen = lookingBack::arrivalSeen,
                onPress = {
                    if (field.isWritten) endWriting()
                    walk.end()
                    lookingBack.pressCount(day, tonight = writing.given.day)
                },
            )
        }
    }

    val comeTo = { day: LocalDate, by: Echo? ->
        scope.launch {
            val page = earlier.indexOf(day) ?: return@launch
            list.animateScrollToItem(page, -list.layoutInfo.viewportSize.height / 3)
            walk.arrive(day, by)
        }
        Unit
    }
    val goBackToTonight = {
        walk.end()
        lookingBack.goBack()
        scope.launch { list.animateScrollToFoot(tonight = earlier.count) }
        Unit
    }

    // The place that the list kept is of another height, and tonight may lie below it.
    LaunchedEffect(field, list) {
        if (field.goesOn) list.scrollToItem(earlier.count, TO_THE_FOOT)
    }
    LaunchedEffect(isWaiting) {
        if (isWaiting && field.isWritten) endWriting()
    }
    LaunchedEffect(asksToWrite, isWaiting) {
        if (asksToWrite && !isWaiting) {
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
    LaunchedEffect(lookingBack.hasFailed) {
        if (lookingBack.hasFailed) {
            said.showSnackbar(answerNotSent, withDismissAction = true, duration = SnackbarDuration.Indefinite)
            lookingBack.acknowledge()
        }
    }
    // The keyboard comes in the sheet's place, and whoever writes is back at tonight.
    LaunchedEffect(field.isWritten) {
        if (field.isWritten) {
            lookingBack.close()
            walk.end()
            talk?.dismiss()
        }
    }
    // As the first letter does, the first thing that is heard ends what the page says to whoever is new.
    LaunchedEffect(take) {
        if (take == TalkStage.Listens) {
            writing.began()
            writing.ended()
        }
    }
    val isCovered = isWaiting || deletion.asked != null || lookingBack.height != SheetHeight.Down
    val pressTalk = {
        if (field.isWritten) endWriting()
        lookingBack.close()
        scope.launch { list.animateScrollToFoot(tonight = earlier.count) }
        talk?.press()
        Unit
    }
    if (talk != null) {
        TalkOnlyInSight(talk, isCovered)
        LaunchedEffect(talk.goesOn, isCovered) { if (talk.goesOn && !isCovered) pressTalk() }
        TalkAnswers(talk, finger, said, writing.given.day)
        FollowSpoken(list, spoken?.text)
    }
    LaunchedEffect(earlier) { walk.keepTo { earlier.indexOf(it) != null } }
    BackHandler(enabled = walk.isOn, onBack = goBackToTonight)
    WhileInFront(lookingBack::watch)
    FirstPageIsFelt(writing)
    WritingEnds(writing, field, endWriting)
    DeletionQuestion(deletion, tonight = writing.given.day)

    val write = @Composable { enabled: Boolean ->
        IconButton(
            works.windmill.design.R.drawable.edit_square,
            stringResource(R.string.write),
            onClick = {
                scope.launch {
                    list.animateScrollToFoot(tonight = earlier.count)
                    field.write(window)
                }
            },
            style = IconButtonStyle.Neutral,
            enabled = enabled,
        )
    }

    Scaffold(
        modifier = Modifier.nestedScroll(slidingBar).then(if (isSpoken) Modifier.keepScreenOn() else Modifier),
        topBar = {
            TopBar(
                modifier = Modifier
                    .onSizeChanged { slidingBar.height = it.height.toFloat() }
                    .graphicsLayer { translationY = -barAway().coerceAtMost(size.height) },
                lead = { AnimatedVisibility(!isSpoken, enter = fadeIn(), exit = fadeOut()) { menu() } },
            )
        },
        bottomBar = {
            Box(contentAlignment = Alignment.BottomCenter) {
                if (!walk.isOn) {
                    Foot(Modifier.padding(top = Space.close)) {
                        if (talk == null) {
                            Box(Modifier.align(Alignment.End)) { write(true) }
                        } else {
                            TalkFoot(
                                talk,
                                finger,
                                canPress = take == TalkStage.Rests && !isWaiting,
                                onPress = pressTalk,
                                write,
                            )
                        }
                    }
                }
                WalkBar(
                    walk,
                    lookingBack,
                    onTonight = goBackToTonight,
                    onStop = { stop ->
                        walk.goBackTo(stop)
                        lookingBack.goBack()
                        comeTo(stop, null)
                    },
                )
            }
        },
    ) { edges ->
        val bar = edges.calculateTopPadding() - statusBar
        val foot = PaddingValues(bottom = edges.calculateBottomPadding())

        val sheet = (halfSheet - edges.calculateBottomPadding()).coerceAtLeast(0.dp)
        val isUnderSheet = lookingBack.height != SheetHeight.Down && sheet > 0.dp
        val restsAt = when {
            isUnderSheet -> sheet + Space.group
            keepsNoteRoom -> UnderTheFirstPage
            else -> Space.part
        }
        val underTonight by animateDpAsState(restsAt, MaterialTheme.motionScheme.defaultSpatialSpec())
        val read = if (walk.isOn) walk.stops.last() else lookingBack.day
        LaunchedEffect(read, isUnderSheet) {
            val key = if (read == writing.given.day) TONIGHT else read.toString()
            if (isUnderSheet) list.standClear(key, with(density) { restsAt.roundToPx() })
        }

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
                onWrite = { if (!isWaiting && !isSpoken) field.write(window) },
                onCopy = rememberCopy(said),
                onDelete = deletion::ask,
                onPulledDown = endWriting,
                walk,
                room = PaddingValues(top = bar + Space.side, bottom = underTonight),
                modifier = Modifier
                    .weight(1f)
                    .fade(list) { (bar.toPx() - barAway()).coerceAtLeast(0f) },
                echoCount = echoCount,
            ) {
                Box(contentAlignment = Alignment.CenterEnd) {
                    DateLine(writing.given.day, Modifier.fillMaxWidth())
                    echoCount(writing.given.day)
                }
                Box {
                    field.Content(
                        writing,
                        window,
                        isWaiting,
                        onRefused = {
                            val standing = said.currentSnackbarData
                            if (standing?.visuals?.message != tooLong) {
                                standing?.dismiss()
                                scope.launch { said.showSnackbar(tooLong) }
                            }
                        },
                        modifier = Modifier.fillMaxWidth().litBehind(lit, field),
                        spoken = spoken,
                    )
                    if (noteStands) InkNote(caret = PageField.lineHeight() / 2, bar = statusBar + bar, onNoteShown)
                }
                val trouble = writing.trouble
                    ?: Writing.Trouble.NotRead.takeIf { onReadAgain != null }
                    ?: Writing.Trouble.NotBackedUp.takeIf { writing.given.day in refusedDays }
                val tryAgain = when (trouble) {
                    Writing.Trouble.NotWritten -> writing::save
                    Writing.Trouble.NotRead -> onReadAgain
                    Writing.Trouble.PageFull, Writing.Trouble.NotBackedUp, null -> null
                }
                trouble?.let { NotKept(it, comesIntoSight = !field.isWritten, tryAgain) }
                // Its words, and not the ground they are pressed on, stand in line with the page's.
                if (onKeep != null && !field.isWritten && !isSpoken) KeepLine(onKeep, Modifier.offset(x = -Space.line))
            }
            SnackbarPlace(said)
        }
    }

    EchoSheet(lookingBack, tonight = writing.given.day) { echo ->
        walk.follow(echo, from = checkNotNull(lookingBack.day), tonight = writing.given.day)
        lookingBack.follow(echo)
        comeTo(echo.day, echo)
    }
}

// Tonight's page while Talk writes on it. Away from the front, where Android takes its picture, it holds no word that may still change.
@Composable
private fun spokenPage(talk: Talk?): SpokenPage? {
    val stands by LocalLifecycleOwner.current.lifecycle.currentStateFlow.collectAsState()
    val shown = talk?.shown ?: return null
    val page = shown.page.takeIf { shown.stage != TalkStage.Rests } ?: return null
    if (stands.isAtLeast(Lifecycle.State.RESUMED)) return page

    return page.copy(text = page.saved, unsettled = emptyList())
}

// The words of the last take, for as long as its answer stands and the page is as it left it.
internal fun TalkShown.litWords(words: String): IntRange? {
    val isLit = when (val answer = answer) {
        TalkAnswer.Added -> true
        is TalkAnswer.Says -> answer.isLit
        TalkAnswer.AsksToSignIn, TalkAnswer.AsksToTurnOn, null -> false
    }
    val passage = page?.takeIf { isLit && it.text == words }?.passage ?: return null

    return passage.start.toInt()..<passage.end.toInt()
}

@Composable
private fun Modifier.litBehind(words: IntRange?, field: PageField): Modifier {
    val light by animateFloatAsState(if (words == null) 0f else 1f, tween(GOES_OUT_IN_MS))
    var last by remember { mutableStateOf(words) }
    if (words != null) last = words
    val colour = MaterialTheme.colorScheme.primaryContainer

    return drawBehind {
        val lines = last?.takeIf { light > 0f }?.let(field::lines) ?: return@drawBehind
        val beside = Space.close.toPx()
        val place = Offset(-beside, lines.start - Space.hair.toPx())
        val room = Size(size.width + 2 * beside, lines.endInclusive - lines.start + 2 * Space.hair.toPx())

        drawRoundRect(colour, place, room, CornerRadius(12.dp.toPx()), alpha = light)
    }
}

// Talk listens only while its Stop is in sight. A phone that is turned shows it again at once.
@Composable
private fun TalkOnlyInSight(talk: Talk, isCovered: Boolean) {
    val activity = LocalActivity.current

    LaunchedEffect(isCovered) { if (isCovered) talk.end() }
    DisposableEffect(talk) {
        onDispose {
            if (activity?.isChangingConfigurations != true) {
                talk.end()
                talk.dismiss()
            }
        }
    }
}

// The page goes on with what is spoken, but not under somebody who has gone back in it, until they are at its foot again.
@Composable
private fun FollowSpoken(list: LazyListState, words: String?) {
    val text by rememberUpdatedState(words)

    LaunchedEffect(list, words != null) {
        if (words == null) return@LaunchedEffect

        var follows = true
        snapshotFlow { Triple(text, list.isScrollInProgress, list.canScrollForward) }.collect { (_, scrolls, hasMore) ->
            follows = if (scrolls) !hasMore else follows || !hasMore
            if (!scrolls && hasMore && follows) list.animateScrollBy(TO_THE_FOOT.toFloat())
        }
    }
}

@Composable
internal fun WhileInFront(act: suspend () -> Unit) {
    val owner = LocalLifecycleOwner.current

    LaunchedEffect(owner) {
        owner.repeatOnLifecycle(Lifecycle.State.STARTED) { act() }
    }
}

// What a hand feels as the first page of a journal is kept. Whoever comes back to one that was kept meanwhile feels nothing.
@Composable
private fun FirstPageIsFelt(writing: Writing) {
    val haptics = LocalHapticFeedback.current

    LaunchedEffect(writing, haptics) {
        val hadKept = writing.hasKeptFirst
        snapshotFlow { writing.hasKeptFirst }.first { it }
        if (!hadKept) haptics.performHapticFeedback(HapticFeedbackType.Confirm)
    }
}

// Back, the keyboard's own arrow and a page that is pulled down onto the keyboard end it: whoever went elsewhere comes back
// to the line they were on.
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WritingEnds(writing: Writing, field: PageField, onEnd: () -> Unit) {
    val density = LocalDensity.current
    val ime = WindowInsets.ime
    val target = WindowInsets.imeAnimationTarget
    val screen = LocalWindowInfo.current

    LaunchedEffect(writing, field, ime, target, density, screen) {
        val keyboards = snapshotFlow {
            val height = target.getBottom(density)

            Keyboard(isUp = height > 0, isGliding = ime.getBottom(density) != height, isInFront = screen.isWindowFocused)
        }
        Keyboard.watch(keyboards, onEnd)
    }

    // The keyboard takes Back for itself, but not always, and one with keys of its own never does.
    BackHandler(enabled = field.isWritten, onBack = onEnd)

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
    onPulledDown: () -> Unit,
    walk: Walk,
    room: PaddingValues,
    modifier: Modifier,
    echoCount: @Composable (LocalDate) -> Unit,
    tonight: @Composable () -> Unit,
) {
    val selected = rememberSaveable(saver = SelectionState.Saver) { SelectionState() }
    val write by rememberUpdatedState(onWrite)
    val pages by rememberUpdatedState(earlier)
    val placed = rememberCaretInSight(field, list)
    val isAway = isKeyboardAway()
    val closesUp = earlier.count > 0 && isAway && !field.isWritten
    val isPulled by list.interactionSource.collectIsDraggedAsState()
    val pullDown by rememberUpdatedState(onPulledDown.takeIf { isPulled && !isAway && field.isWritten })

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
                }
                .pointerInput(list) { watchUnderTheFoot { pullDown?.invoke() } },
            contentPadding = room,
            verticalArrangement = Arrangement.spacedBy(BetweenDays, Alignment.Bottom),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            items(earlier.count, key = { earlier.page(it).day.toString() }) { at ->
                val page = earlier.page(at)

                Day(closingUp(closesUp)) {
                    EarlierPage(
                        page,
                        isBackedUp = page.day !in refusedDays,
                        onCopy,
                        comesHere = page.day == walk.arrivedAt,
                        lit = walk.lit?.takeIf { it.day == page.day && it.place.last < page.words.length }?.place,
                        onDim = walk::dim,
                        onDelete = { onDelete(page.day) },
                    ) { echoCount(page.day) }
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
    Box(modifier.widthIn(max = ColumnWidth).fillMaxWidth().padding(horizontal = pageSides)) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.line)) { content() }
    }
}

// The echoes of a page stand in line with its words.
internal val pageSides: Dp
    @Composable get() = if (wideWindow) Space.side else Space.group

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

// The keyboard stands under the page's foot, and a finger that began on the page may be drawn down onto it.
private suspend fun PointerInputScope.watchUnderTheFoot(onThere: () -> Unit) = awaitEachGesture {
    awaitFirstDown(requireUnconsumed = false)
    do {
        val fingers = awaitPointerEvent(PointerEventPass.Final).changes
        if (fingers.any { it.position.y > size.height }) onThere()
    } while (fingers.any { it.pressed })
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

// The sheet of echoes pushes their page up before it as it rises, until the list is as far from its foot as `under` says.
// Of a page that is higher than what the sheet leaves, the beginning stays in sight.
private suspend fun LazyListState.standClear(page: String, under: Int) {
    snapshotFlow { layoutInfo }.first { layout ->
        val shown = layout.visibleItemsInfo.find { it.key == page }
        val foot = layout.viewportEndOffset - layout.afterContentPadding
        val covered = shown?.let { minOf(it.offset + it.size - foot, it.offset) } ?: 0
        val isRaised = layout.afterContentPadding == under

        if (covered > 0 && isRaised) animateScrollBy(covered.toFloat())
        if (covered > 0 && !isRaised) scrollBy(covered.toFloat())
        isRaised
    }
}

// The way to the foot is seen where the phone has its animations on. A long page's last line lies below its first.
private suspend fun LazyListState.animateScrollToFoot(tonight: Int) {
    animateScrollToItem(tonight)

    val page = layoutInfo.visibleItemsInfo.find { it.index == tonight } ?: return
    val foot = layoutInfo.viewportEndOffset - layoutInfo.afterContentPadding
    animateScrollBy((page.offset + page.size - foot).toFloat())
}

private const val TONIGHT = "tonight"

private const val GOES_OUT_IN_MS = 200

// More than any page is high: the list stops at its own foot.
private const val TO_THE_FOOT = 1_000_000
