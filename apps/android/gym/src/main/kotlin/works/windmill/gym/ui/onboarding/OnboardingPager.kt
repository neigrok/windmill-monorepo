package works.windmill.gym.ui.onboarding

import works.windmill.platform.R as PlatformR
import works.windmill.platform.i18n.text
import works.windmill.platform.i18n.Words
import works.windmill.gym.ui.overContainer
import works.windmill.gym.ui.GymLayout
import works.windmill.gym.ui.GymType
import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.activity.compose.PredictiveBackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.imageResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import works.windmill.gym.R
import works.windmill.gym.ui.gymColors
import works.windmill.gym.ui.GymTextScale
import works.windmill.platform.design.WindmillColor
import works.windmill.platform.telemetry.LocalTelemetry

// The introduction's four pages: each one's name in events, stained-glass picture and scene, room kicker, words and where its room lives.
enum class OnboardingPage(
    val screen: String,
    @DrawableRes val picture: Int,
    @StringRes val scene: Int,
    @StringRes val kicker: Int?,
    @StringRes val title: Int,
    @StringRes val body: Int,
    @StringRes val where: Int?,
) {
    Windmill("windmill", R.drawable.onboarding_golden_hour, R.string.onboarding_picture_windmill,
        null, R.string.onboarding_title_windmill, R.string.onboarding_body_windmill, null),
    Roadmap("roadmap", R.drawable.onboarding_dusk, R.string.onboarding_picture_roadmap,
        R.string.onboarding_kicker_roadmap, R.string.onboarding_title_roadmap, R.string.onboarding_body_roadmap, R.string.onboarding_roadmap_where),
    Journal("journal", R.drawable.onboarding_deep_night, R.string.onboarding_picture_journal,
        R.string.onboarding_kicker_journal, R.string.onboarding_title_journal, R.string.onboarding_body_journal, R.string.onboarding_journal_where),
    Gym("gym", R.drawable.onboarding_dawn, R.string.onboarding_picture_gym,
        R.string.onboarding_kicker_gym, R.string.onboarding_title_gym, R.string.onboarding_body_gym, R.string.onboarding_gym_where),
}

// Where the four pages stand, in pixels: one picture size on every page, set by the tallest words, with the free height 2 : 3 above and below it.
internal data class OnboardingFrame(val density: Float, val height: Int, val column: Int, val words: List<Int>, val wordsLead: Boolean) {
    val gap = (28 * density).roundToInt()
    val picture =
        if (wordsLead) minOf((260 * density).roundToInt(), column)
        else (height - gap - words.max()).coerceIn((150 * density).roundToInt(), (346 * density).roundToInt()).coerceAtMost(column)
    val top = (height - picture - gap - words.max()).coerceAtLeast(0) * 2 / 5

    // A page scrolls only when its own words do not fit.
    fun scrolls(page: OnboardingPage) = top + picture + gap + words[page.ordinal] > height
}

// A page that scrolls fades this much of its foot into the canvas, and as much of its head once it is scrolled that far.
private val fade = 24.dp

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun OnboardingPager(replay: Boolean, onExit: () -> Unit, reducedMotion: Boolean? = null,
    onPageSettled: (OnboardingPage) -> Unit = {}) {
    val colors = MaterialTheme.colorScheme
    val accent = colors.primary
    val telemetry = LocalTelemetry.current
    val state = if (replay) "replay" else "first_launch"
    val pager = rememberPagerState { OnboardingPage.entries.size }
    val scope = rememberCoroutineScope()
    val systemReduced = onboardingReducedMotion()
    val reduced = reducedMotion ?: systemReduced
    var requestedPage by remember { mutableStateOf<Int?>(null) }
    var backPreview by remember { mutableStateOf(false) }
    var previousPage by rememberSaveable { mutableIntStateOf(pager.settledPage) }
    var viewedPage by rememberSaveable { mutableIntStateOf(-1) }
    var opened by rememberSaveable { mutableStateOf(false) }
    val currentExit by rememberUpdatedState(onExit)
    val currentPageSettled by rememberUpdatedState(onPageSettled)
    var exited by remember { mutableStateOf(false) }
    fun exit(outcome: String) {
        if (exited) return
        exited = true
        telemetry.event("onboarding_exited", mapOf("state" to state, "screen" to OnboardingPage.entries[pager.settledPage].screen, "outcome" to outcome))
        currentExit()
    }
    fun move(page: Int, action: String) {
        if (pager.isScrollInProgress || page !in 0..3 || page == pager.currentPage) return
        requestedPage = page
        val start = pager.currentPage
        telemetry.event("onboarding_action", mapOf("state" to state, "screen" to OnboardingPage.entries[pager.settledPage].screen, "action" to action))
        scope.launch {
            try {
                if (reduced) pager.scrollToPage(page) else pager.animateScrollToPage(page)
            } finally {
                if (pager.settledPage == start) requestedPage = null
            }
        }
    }
    LaunchedEffect(Unit) {
        if (!opened) { telemetry.event("onboarding_opened", mapOf("state" to state)); opened = true }
    }
    LaunchedEffect(pager.settledPage, backPreview) {
        if (backPreview) return@LaunchedEffect
        val page = pager.settledPage
        currentPageSettled(OnboardingPage.entries[page])
        if (page == viewedPage) return@LaunchedEffect
        if (page != previousPage && requestedPage != page) {
            telemetry.event("onboarding_action", mapOf("state" to state, "screen" to OnboardingPage.entries[previousPage].screen, "action" to "swipe"))
        }
        requestedPage = null
        previousPage = page
        viewedPage = page
        telemetry.event("onboarding_page_viewed", mapOf("state" to state, "screen" to OnboardingPage.entries[page].screen))
    }
    PredictiveBackHandler(enabled = replay || pager.settledPage > 0 || backPreview) { events ->
        val start = pager.currentPage
        var progress = 0f
        try {
            backPreview = true
            requestedPage = start - 1
            pager.scroll {
                events.collect { event ->
                    if (start > 0 && !reduced) {
                        scrollBy(-(event.progress - progress) * pager.layoutInfo.pageSize)
                        progress = event.progress
                    }
                }
            }
            if (start == 0) exit("back") else {
                telemetry.event("onboarding_action", mapOf("state" to state, "screen" to OnboardingPage.entries[start].screen, "action" to "back"))
                if (reduced) pager.scrollToPage(start - 1) else pager.animateScrollToPage(start - 1)
            }
        } catch (cancelled: CancellationException) {
            withContext(NonCancellable) { pager.scrollToPage(start) }
            requestedPage = null
            throw cancelled
        } finally {
            backPreview = false
        }
    }
    Column(Modifier.fillMaxSize().background(colors.surface).safeDrawingPadding()
        .semantics { isTraversalGroup = true }.testTag("onboarding")) {
        TopAppBar(
            title = {
                if (pager.currentPage == 0) {
                    val brand = stringResource(R.string.onboarding_brand)
                    val density = LocalDensity.current
                    CompositionLocalProvider(LocalDensity provides Density(density.density, 1f)) {
                        // The word stands whole beside the mark, or the mark stands alone where the bar has no room for the word.
                        Layout({
                            Image(painterResource(R.drawable.onboarding_brand_mark), null, Modifier.size(42.45.dp, 44.dp))
                            Text(brand, color = WindmillColor.terracotta.color, style = GymType.wordmark, maxLines = 1, softWrap = false)
                        }, Modifier.padding(start = 4.dp).clearAndSetSemantics { contentDescription = brand; traversalIndex = -1f }) { (mark, word), room ->
                            val markSet = mark.measure(Constraints())
                            val wordSet = word.measure(Constraints())
                            val wordStart = markSet.width + 10.dp.roundToPx()
                            val whole = wordStart + wordSet.width <= room.maxWidth
                            val height = maxOf(markSet.height, wordSet.height)
                            layout(if (whole) wordStart + wordSet.width else markSet.width, height) {
                                markSet.placeRelative(0, Alignment.CenterVertically.align(markSet.height, height))
                                if (whole) wordSet.placeRelative(wordStart, Alignment.CenterVertically.align(wordSet.height, height))
                            }
                        }
                    }
                }
            },
            navigationIcon = {
                if (replay) TextButton(onClick = { exit("closed") }, modifier = Modifier.semantics { traversalIndex = -2f }) {
                    Text("‹", color = accent, style = GymType.onboardingBackGlyph.overContainer(), modifier = Modifier.clearAndSetSemantics { })
                    Text(stringResource(PlatformR.string.platform_back), color = accent,
                        style = GymType.actionLabel)
                }
            },
            actions = {
                if (!replay && pager.currentPage < 3) TextButton(onClick = { exit("skipped") },
                    modifier = Modifier.semantics { traversalIndex = 0f }) {
                    Text(stringResource(R.string.onboarding_skip), color = accent,
                        style = GymType.actionLabel)
                }
            },
            expandedHeight = 64.dp,
            windowInsets = WindowInsets(0, 0, 0, 0),
            colors = TopAppBarDefaults.topAppBarColors(containerColor = colors.surface),
        )
        // Every page's words are measured before any page is composed, so the first frame holds the one picture size they leave.
        val wordsLead = GymTextScale.stacked
        SubcomposeLayout(Modifier.weight(1f).fillMaxWidth()) { constraints ->
            val column = constraints.maxWidth - 2 * GymLayout.gutter.roundToPx()
            val words = subcompose("words") {
                OnboardingPage.entries.forEach { PageWords(it, Modifier.clearAndSetSemantics { }) }
            }.map { it.measure(Constraints.fixedWidth(column)).height }
            val frame = OnboardingFrame(density, constraints.maxHeight, column, words, wordsLead)
            val pages = subcompose("pages") {
                HorizontalPager(pager, Modifier.fillMaxSize().semantics { isTraversalGroup = false }, key = { it }) { index ->
                    Page(OnboardingPage.entries[index], frame, current = index == pager.currentPage)
                }
            }.single().measure(constraints)
            layout(pages.width, pages.height) { pages.place(0, 0) }
        }
        val pageLabel = Words.Message(R.string.onboarding_page, listOf(pager.settledPage + 1)).text()
        val previousLabel = stringResource(R.string.onboarding_previous_page)
        val nextLabel = stringResource(R.string.onboarding_next_page)
        Row(Modifier.align(Alignment.CenterHorizontally).height(44.dp).width(80.dp)
            .testTag("onboarding_pages").semantics {
                traversalIndex = 6f
                contentDescription = pageLabel
                progressBarRangeInfo = ProgressBarRangeInfo(pager.settledPage.toFloat(), 0f..3f, 2)
                setProgress { value -> move(value.toInt().coerceIn(0, 3), "adjust"); true }
                customActions = buildList {
                    if (pager.currentPage > 0) add(CustomAccessibilityAction(previousLabel) { move(pager.currentPage - 1, "adjust"); true })
                    if (pager.currentPage < 3) add(CustomAccessibilityAction(nextLabel) { move(pager.currentPage + 1, "adjust"); true })
                }
            }, horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
            repeat(4) { index ->
                Box(Modifier.size(8.dp).background(if (index == pager.settledPage) colors.onSurface else MaterialTheme.gymColors.inkFaint.copy(alpha = .55f), CircleShape))
            }
        }
        Button(onClick = { if (pager.currentPage < 3) move(pager.currentPage + 1, "next") else exit("completed") },
            enabled = !pager.isScrollInProgress,
            modifier = Modifier.padding(horizontal = 20.dp).padding(top = 12.dp, bottom = 16.dp).fillMaxWidth()
                .heightIn(min = 56.dp).semantics { traversalIndex = 7f },
            contentPadding = PaddingValues(horizontal = 24.dp, vertical = 16.dp),
            colors = ButtonDefaults.buttonColors(containerColor = accent, contentColor = colors.onPrimary)) {
            Text(stringResource(if (pager.currentPage < 3) R.string.onboarding_next else if (replay) PlatformR.string.platform_done else R.string.onboarding_start),
                style = GymType.actionLabel)
        }
    }
}

// One page on the frame: its picture over its words, or its words over its picture where the words lead.
@Composable
private fun Page(page: OnboardingPage, frame: OnboardingFrame, current: Boolean) {
    val scrolls = frame.scrolls(page)
    val scroll = rememberScrollState()
    val canvas = MaterialTheme.colorScheme.surface
    Column(Modifier.fillMaxSize()
        .drawWithContent {
            drawContent()
            if (scrolls) {
                val head = minOf(scroll.value.toFloat(), fade.toPx())
                if (head > 0f) drawRect(Brush.verticalGradient(listOf(canvas, canvas.copy(alpha = 0f)), 0f, head), size = Size(size.width, head))
                drawRect(Brush.verticalGradient(listOf(canvas.copy(alpha = 0f), canvas), size.height - fade.toPx(), size.height),
                    Offset(0f, size.height - fade.toPx()))
            }
        }
        .verticalScroll(scroll, enabled = scrolls)
        .testTag("onboarding_page_${page.ordinal}")
        .padding(horizontal = GymLayout.gutter)
        .semantics { isTraversalGroup = false; if (!current) hideFromAccessibility() },
        horizontalAlignment = Alignment.CenterHorizontally) {
        with(LocalDensity.current) {
            Spacer(Modifier.height(frame.top.toDp()))
            if (!frame.wordsLead) {
                PagePicture(page, frame.picture.toDp())
                Spacer(Modifier.height(frame.gap.toDp()))
            }
            PageWords(page)
            if (frame.wordsLead) {
                Spacer(Modifier.height(frame.gap.toDp()))
                PagePicture(page, frame.picture.toDp())
            }
            if (scrolls) Spacer(Modifier.height(fade))
        }
    }
}

// The circle inscribed in the page's square picture, under a lead rim that covers the circle's edge. The picture is still.
@Composable
private fun PagePicture(page: OnboardingPage, size: Dp) {
    Image(ImageBitmap.imageResource(page.picture), stringResource(page.scene),
        Modifier.size(size).clip(CircleShape).border(3.dp, WindmillColor.pictureRim.color, CircleShape)
            .semantics { traversalIndex = 5f }.testTag("onboarding_picture"),
        filterQuality = FilterQuality.High)
}

// A page's words, centred on the column; the kicker's dot grows with the text, and the room this phone carries wears the accent on its tag.
@Composable
private fun PageWords(page: OnboardingPage, modifier: Modifier = Modifier) {
    val colors = MaterialTheme.colorScheme
    val textScale = LocalDensity.current.fontScale
    Column(modifier.fillMaxWidth().semantics { isTraversalGroup = false }, verticalArrangement = Arrangement.spacedBy(10.dp),
        horizontalAlignment = Alignment.CenterHorizontally) {
        page.kicker?.let { kicker ->
            Row(Modifier.semantics(mergeDescendants = true) { traversalIndex = 1f },
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp * textScale)) {
                Box(Modifier.size(7.dp * textScale).testTag("onboarding_kicker_dot").background(when (page) {
                    OnboardingPage.Roadmap -> WindmillColor.terracotta.color
                    OnboardingPage.Journal -> WindmillColor.lamp.color
                    else -> colors.primary
                }, CircleShape))
                Text(stringResource(kicker), color = colors.onSurfaceVariant, style = GymType.onboardingKicker)
            }
        }
        Text(stringResource(page.title), Modifier.fillMaxWidth().semantics { heading(); traversalIndex = 2f },
            color = colors.onSurface, style = GymType.onboardingTitle)
        Text(stringResource(page.body), Modifier.fillMaxWidth().semantics { traversalIndex = 3f },
            color = colors.onSurfaceVariant, style = GymType.onboardingBody)
        page.where?.let { where ->
            val here = page == OnboardingPage.Gym
            Text(stringResource(where), color = if (here) colors.primary else colors.onSurfaceVariant, style = GymType.onboardingChip,
                modifier = Modifier.semantics { traversalIndex = 4f }
                    .background(if (here) colors.primaryContainer else colors.surfaceContainerHighest, CircleShape)
                    .border(1.dp, if (here) colors.primary else colors.outlineVariant, CircleShape)
                    .padding(horizontal = 11.dp, vertical = 6.dp))
        }
    }
}

@Composable
private fun onboardingReducedMotion(): Boolean {
    val resolver = LocalContext.current.contentResolver
    val telemetry = LocalTelemetry.current
    fun read(): Boolean = try {
        Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    } catch (error: Exception) {
        telemetry.failure("onboarding_motion_settings", error)
        true
    }
    var reduced by remember(resolver) { mutableStateOf(read()) }
    DisposableEffect(resolver) {
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) { reduced = read() }
        }
        val registered = try {
            resolver.registerContentObserver(Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE), false, observer)
            true
        } catch (error: Exception) {
            telemetry.failure("onboarding_motion_settings", error)
            reduced = true
            false
        }
        onDispose {
            if (registered) try {
                resolver.unregisterContentObserver(observer)
            } catch (error: Exception) {
                telemetry.failure("onboarding_motion_settings", error)
            }
        }
    }
    return reduced
}
