package works.windmill.shell

import androidx.activity.BackEventCompat
import androidx.activity.compose.PredictiveBackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.MutatePriority
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.launch
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.WindmillTheme
import works.windmill.design.theme.largeText
import works.windmill.design.theme.lead
import works.windmill.design.theme.widest

// Windmill, and then a page for each room.
private enum class IntroductionPage(
    val scene: Scene,
    @StringRes val title: Int,
    @StringRes val words: Int,
    val room: Room? = null,
) {
    Windmill(Scene.GoldenHour, R.string.three_ways, R.string.three_ways_words),
    Roadmap(Scene.Dusk, R.string.map_what_you_learn, R.string.map_what_you_learn_words, Room.Roadmap),
    Journal(Scene.DeepNight, R.string.a_page_a_night, R.string.a_page_a_night_words, Room.Journal),
    Gym(Scene.Dawn, R.string.log_the_set, R.string.log_the_set_words, Room.Gym),
}

// The first thing a person sees. Skip leads out of it from every page but the last.
@Composable
fun Introduction(onDone: () -> Unit) = IntroductionPages(R.string.get_started, onDone, onSkip = onDone)

// The same pages again, from You. Whose app this is stands in their bar, whose arrow leads out of them from any page.
@Composable
fun AboutWindmill(onBack: () -> Unit) {
    IntroductionPages(R.string.done, onDone = onBack) {
        TopBar(stringResource(R.string.about_windmill), lead = { BackButton(onBack) })
    }
}

// Four pages, turned by a finger, by Next and by Back, which leaves them only from the first.
@Composable
private fun IntroductionPages(
    @StringRes lastWord: Int,
    onDone: () -> Unit,
    onSkip: (() -> Unit)? = null,
    bar: @Composable () -> Unit = {},
) {
    val pages = IntroductionPage.entries
    val pager = rememberPagerState { pages.size }
    val scope = rememberCoroutineScope()
    val last = pager.currentPage == pages.lastIndex

    PredictiveBackHandler(enabled = pager.currentPage > 0) { gesture ->
        val page = pager.currentPage
        try {
            pager.peekUnder(gesture)
            scope.launch { pager.animateScrollToPage(page - 1) }
        } catch (letGo: CancellationException) {
            scope.launch { pager.animateScrollToPage(page) }
            throw letGo
        }
    }

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface).safeDrawingPadding()) {
        bar()

        PagesAlike(pager, onSkip, Modifier.weight(1f).fillMaxWidth())

        Dots(pager.currentPage, pages.size)

        Foot {
            Button(
                stringResource(if (last) lastWord else R.string.next),
                onClick = { if (last) onDone() else scope.launch { pager.animateScrollToPage(pager.currentPage + 1) } },
                modifier = Modifier.fillMaxWidth(),
                style = ButtonStyle.Filled,
            )
        }
    }
}

// How far the page beneath comes out while the finger of Back is still down.
private const val PEEK = 0.25f

// The page before looks out as the finger goes. Android may know that finger for Back only after the pager has begun to
// follow it, so for this time nothing else moves the pager.
private suspend fun PagerState.peekUnder(gesture: Flow<BackEventCompat>) = scroll(MutatePriority.PreventUserInput) {
    val most = PEEK * (layoutInfo.pageSize + layoutInfo.pageSpacing)
    var moved = 0f

    gesture.collect { moved += scrollBy(-most * it.progress - moved) }
}

private enum class Part { Words, Skip, Pages }

// One size of picture for all four pages, so nothing jumps as they turn: what the longest of them leaves.
@Composable
private fun PagesAlike(pager: PagerState, onSkip: (() -> Unit)?, modifier: Modifier) {
    val large = largeText

    SubcomposeLayout(modifier) { constraints ->
        val width = constraints.maxWidth.toDp()
        val column = (width - Space.group * 2).coerceIn(0.dp, WordsWidth)
        val longest = subcompose(Part.Words) {
            IntroductionPage.entries.forEach { Words(it, centred = true, Modifier.clearAndSetSemantics { }) }
        }
            .maxOf { it.measure(Constraints(maxWidth = column.roundToPx())).height }

        val skip = onSkip?.let {
            subcompose(Part.Skip) {
                Button(stringResource(R.string.skip), it, style = ButtonStyle.Quiet, size = ButtonSize.Small)
            }.single().measure(Constraints())
        }
        val skipLeft = constraints.maxWidth - Space.line.roundToPx() - (skip?.width ?: 0)

        val shape = IntroductionShape(
            width = width,
            height = constraints.maxHeight.toDp(),
            column = column,
            words = longest.toDp(),
            besideSkip = if (skip == null) width - Space.group * 2 else skipLeft.toDp() - Space.close - Space.group,
            overPicture = if (skip == null) Space.close else 72.dp,
            largeText = large,
        )
        val pages = subcompose(Part.Pages) {
            HorizontalPager(pager) { Page(IntroductionPage.entries[it], shape, named = skip != null) }
        }.single().measure(constraints)

        layout(constraints.maxWidth, constraints.maxHeight) {
            pages.place(0, 0)
            if (pager.currentPage < pager.pageCount - 1) skip?.placeRelative(skipLeft, Space.close.roundToPx())
        }
    }
}

// The widest a line of the introduction grows.
private val WordsWidth = ColumnWidth - Space.side * 2

// How large the picture is, and where it stands. It leads the page from the middle, with 45 % of what is free above it.
// Where the words leave it too little, it stands at the start beside Skip with the words under it, or at their side
// where the window is low, as a phone's is that lies on its side.
internal class IntroductionShape(
    width: Dp,
    height: Dp,
    column: Dp,
    words: Dp,
    val besideSkip: Dp,
    overPicture: Dp,
    largeText: Boolean,
) {
    enum class Stand { InTheMiddle, OverTheWords, BesideTheWords }

    private val left = height - overPicture - UnderPicture - words
    private val inTheMiddle = minOf(Largest, column, left)
    private val leastInTheMiddle = if (largeText) 200.dp else Smallest

    val stand = when {
        inTheMiddle >= leastInTheMiddle -> Stand.InTheMiddle
        width >= height * 1.5f -> Stand.BesideTheWords
        else -> Stand.OverTheWords
    }

    val picture = when (stand) {
        Stand.InTheMiddle -> inTheMiddle
        Stand.OverTheWords -> minOf(besideSkip, height - Space.close - Space.side - words).coerceAtLeast(Smallest)
        Stand.BesideTheWords -> (height - Space.close * 2).coerceIn(Smallest, Largest)
    }

    val above = when (stand) {
        Stand.InTheMiddle -> overPicture + (left - picture) * 0.45f
        Stand.OverTheWords, Stand.BesideTheWords -> Space.close
    }

    companion object {
        val UnderPicture = 26.dp
        private val Smallest = 112.dp
        private val Largest = 400.dp
    }
}

@Composable
private fun Page(page: IntroductionPage, shape: IntroductionShape, named: Boolean) {
    val scroll = rememberScrollState()
    val sides = Modifier.fillMaxSize().padding(start = Space.group, top = shape.above, end = Space.group)

    when (shape.stand) {
        IntroductionShape.Stand.InTheMiddle -> Box {
            if (named && page == IntroductionPage.Windmill) {
                Name(shape.besideSkip, Modifier.padding(start = Space.group, top = 10.dp))
            }
            Column(sides, horizontalAlignment = Alignment.CenterHorizontally) {
                Roundel(page.scene, shape.picture)
                Words(
                    page,
                    centred = true,
                    Modifier.padding(top = IntroductionShape.UnderPicture).widthIn(max = WordsWidth),
                )
            }
        }

        IntroductionShape.Stand.OverTheWords -> {
            Column(sides.wrapContentWidth().widthIn(max = WordsWidth).fillMaxWidth()) {
                Roundel(page.scene, shape.picture)
                Words(
                    page,
                    centred = false,
                    Modifier.padding(top = Space.side).weight(1f).fade(scroll).verticalScroll(scroll),
                )
            }
        }

        IntroductionShape.Stand.BesideTheWords -> {
            Row(sides.wrapContentWidth(Alignment.Start).widthIn(max = shape.besideSkip)) {
                Roundel(page.scene, shape.picture)
                Box(Modifier.padding(start = Space.group).weight(1f).height(shape.picture), Alignment.CenterStart) {
                    Words(page, centred = false, Modifier.fade(scroll).verticalScroll(scroll))
                }
            }
        }
    }
}

@Composable
private fun Words(page: IntroductionPage, centred: Boolean, modifier: Modifier = Modifier) {
    val align = if (centred) TextAlign.Center else TextAlign.Start

    Column(
        modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(10.dp),
        horizontalAlignment = if (centred) Alignment.CenterHorizontally else Alignment.Start,
    ) {
        page.room?.let { RoomName(it) }
        OpeningTitle(stringResource(page.title), align)
        OpeningWords(stringResource(page.words), align)
    }
}

// A dot in the room's colour, and its name.
@Composable
private fun RoomName(room: Room) {
    val language = LocalConfiguration.current.locales[0]

    Row(horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
        WindmillTheme(room.palette) {
            Box(Modifier.size(8.dp).background(MaterialTheme.colorScheme.primary, CircleShape))
        }
        Text(
            stringResource(room.title).uppercase(language),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.labelLarge,
        )
    }
}

// The title and the sentence of the way in, larger where the window has room for them. In the middle of a page their
// lines come out about as long as each other.
@Composable
internal fun OpeningTitle(words: String, align: TextAlign, modifier: Modifier = Modifier) {
    val type = MaterialTheme.typography

    Text(
        words,
        modifier.semantics { heading() },
        color = MaterialTheme.colorScheme.onSurface,
        style = (if (roomy) type.displaySmall else type.headlineLarge).copy(lineBreak = LineBreak.Heading),
        textAlign = align,
    )
}

@Composable
internal fun OpeningWords(words: String, align: TextAlign, modifier: Modifier = Modifier) {
    val type = MaterialTheme.typography

    Text(
        words,
        modifier,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = (if (roomy) type.lead else type.bodyLarge).copy(
            lineBreak = if (align == TextAlign.Center) LineBreak.Heading else LineBreak.Paragraph,
        ),
        textAlign = align,
    )
}

private val roomy: Boolean
    @Composable get() {
        val window = LocalWindowInfo.current.containerDpSize
        return window.width >= 400.dp && window.height >= 480.dp && !largeText
    }

// Whose app this is. Beside a long word for Skip, or in large text, the mark stands alone.
@Composable
private fun Name(room: Dp, modifier: Modifier) {
    val name = stringResource(R.string.windmill)
    val style = MaterialTheme.typography.headlineLarge
    val fits = widest(listOf(name), style) <= room - 52.dp

    Row(modifier, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        val mark = if (WindmillTheme.dark) R.drawable.windmill_mark_night else R.drawable.windmill_mark
        Image(painterResource(mark), contentDescription = if (fits) null else name, Modifier.height(44.dp))
        if (fits) Text(name, color = MaterialTheme.colorScheme.primary, style = style)
    }
}

// Where in the introduction a person is. TalkBack says it each time a page has turned.
@Composable
private fun Dots(page: Int, pages: Int) {
    val says = stringResource(R.string.page_of_four, page + 1)
    val here = MaterialTheme.colorScheme.onSurface
    val elsewhere = MaterialTheme.colorScheme.outline
    val low = LocalWindowInfo.current.containerDpSize.height < 480.dp
    val under = if (largeText) Space.side else 28.dp

    Row(
        Modifier
            .fillMaxWidth()
            .wrapContentWidth()
            .padding(top = if (low) Space.close else Space.side, bottom = if (low) Space.line else under)
            .clearAndSetSemantics {
                contentDescription = says
                liveRegion = LiveRegionMode.Polite
            },
        horizontalArrangement = Arrangement.spacedBy(Space.close),
    ) {
        repeat(pages) { Box(Modifier.size(8.dp).background(if (it == page) here else elsewhere, CircleShape)) }
    }
}
