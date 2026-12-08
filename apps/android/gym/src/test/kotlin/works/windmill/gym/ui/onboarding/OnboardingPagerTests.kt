package works.windmill.gym.ui.onboarding

import android.content.ContentResolver
import android.content.res.Configuration
import android.database.ContentObserver
import android.graphics.Bitmap
import android.graphics.Canvas
import android.provider.Settings
import android.view.View
import androidx.activity.BackEventCompat
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.style.Hyphens
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.toSize
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowContentResolver
import org.robolectric.shadows.ShadowSettings.ShadowGlobal
import works.windmill.gym.R
import works.windmill.gym.ui.GymMaterial
import works.windmill.gym.ui.GymSkin
import works.windmill.platform.i18n.AppLanguage
import works.windmill.platform.telemetry.LocalTelemetry
import works.windmill.platform.telemetry.Telemetry

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class OnboardingPagerTests {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val events = mutableListOf<Pair<String, Map<String, String>>>()
    private val failures = mutableListOf<Pair<String, Throwable>>()
    private var failureExpected = false
    private val telemetry = object : Telemetry {
        override fun event(name: String, properties: Map<String, String>) {
            events += name to properties.toMap()
        }
        override fun failure(operation: String, error: Throwable, properties: Map<String, String>) {
            if (!failureExpected) throw AssertionError("Unexpected telemetry failure: $operation", error)
            assertEquals(emptyMap<String, String>(), properties)
            failures += operation to error
        }
    }

    @Test
    fun nextRestorationAndPredictiveBackRecordOnlyCommittedSteps() {
        val restoration = StateRestorationTester(compose)
        var exits = 0
        restoration.setContent {
            CompositionLocalProvider(LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = { exits++ }, reducedMotion = false) }
            }
        }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        val initial = listOf(
            "onboarding_opened" to mapOf("state" to "first_launch"),
            "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "windmill"),
        )
        compose.runOnIdle { assertEquals(initial, events) }

        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        val advanced = initial + listOf(
            "onboarding_action" to mapOf("state" to "first_launch", "screen" to "windmill", "action" to "next"),
            "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "roadmap"),
        )
        compose.runOnIdle { assertEquals(advanced, events) }

        restoration.emulateSavedInstanceStateRestore()
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        compose.runOnIdle { assertEquals(advanced, events) }

        compose.runOnIdle {
            compose.activity.onBackPressedDispatcher.dispatchOnBackStarted(
                BackEventCompat(0f, 200f, 0f, BackEventCompat.EDGE_LEFT))
            compose.activity.onBackPressedDispatcher.dispatchOnBackProgressed(
                BackEventCompat(80f, 200f, .4f, BackEventCompat.EDGE_LEFT))
        }
        compose.runOnIdle { compose.activity.onBackPressedDispatcher.dispatchOnBackCancelled() }
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        compose.runOnIdle { assertEquals(advanced, events) }

        compose.runOnIdle {
            compose.activity.onBackPressedDispatcher.dispatchOnBackStarted(
                BackEventCompat(0f, 200f, 0f, BackEventCompat.EDGE_LEFT))
            compose.activity.onBackPressedDispatcher.dispatchOnBackProgressed(
                BackEventCompat(160f, 200f, .75f, BackEventCompat.EDGE_LEFT))
        }
        compose.runOnIdle { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.runOnIdle {
            assertEquals(advanced + listOf(
                "onboarding_action" to mapOf("state" to "first_launch", "screen" to "roadmap", "action" to "back"),
                "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "windmill"),
            ), events)
            assertEquals(0, exits)
        }
    }

    @Test
    fun swipingBothWaysRecordsTheDepartingScreenAndOneSettledView() {
        compose.setContent {
            CompositionLocalProvider(LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = false) }
            }
        }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.onNodeWithContentDescription("A traveller walks a winding path toward a windmill at sunset.").performTouchInput {
            swipeLeft(startX = width * .9f, endX = width * .1f)
        }
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        compose.onNodeWithContentDescription("A picker reaches for ripe fruit on a tree at dusk.").performTouchInput {
            swipeRight(startX = width * .1f, endX = width * .9f)
        }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.runOnIdle {
            assertEquals(listOf(
                "onboarding_opened" to mapOf("state" to "first_launch"),
                "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "windmill"),
                "onboarding_action" to mapOf("state" to "first_launch", "screen" to "windmill", "action" to "swipe"),
                "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "roadmap"),
                "onboarding_action" to mapOf("state" to "first_launch", "screen" to "roadmap", "action" to "swipe"),
                "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "windmill"),
            ), events)
        }
    }

    @Test
    fun fittingPagesAcceptTheNextSwipeImmediatelyAfterSettlingAndAVerticalFling() {
        val settled = mutableListOf<OnboardingPage>()
        compose.setContent {
            CompositionLocalProvider(LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = false,
                    onPageSettled = { settled += it }) }
            }
        }
        compose.mainClock.autoAdvance = false
        try {
            for (page in 0..3) {
                val content = compose.onNodeWithTag("onboarding_page_$page", useUnmergedTree = true)
                val range = content.fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange]
                assertEquals(0f, range.maxValue())
                assertEquals(0f, range.value())
                content.assert(SemanticsMatcher.keyNotDefined(SemanticsActions.ScrollBy))
                compose.onNodeWithContentDescription("Page ${page + 1} of 4").assertIsDisplayed()
                if (page == 3) break
                content.performTouchInput {
                    if (page > 0) swipeUp(durationMillis = 100)
                    swipeLeft(startX = width * .9f, endX = width * .1f, durationMillis = 150)
                }
                compose.mainClock.advanceTimeUntil(timeoutMillis = 2_000) { settled.last().ordinal == page + 1 }
            }
            compose.runOnIdle { assertEquals(OnboardingPage.entries.toList(), settled) }
        } finally {
            compose.mainClock.autoAdvance = true
        }
    }

    @Test
    @Config(qualifiers = "w320dp-h640dp-xhdpi")
    fun doubleFontScaleStillScrollsAndAcceptsTheNextSwipeAfterAVerticalFling() {
        val settled = mutableListOf<OnboardingPage>()
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, 2f), LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = false,
                    onPageSettled = { settled += it }) }
            }
        }
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        val content = compose.onNodeWithTag("onboarding_page_1", useUnmergedTree = true)
        val range = content.fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange]
        assertTrue("double-sized text overflows", range.maxValue() > 0f)
        content.assert(SemanticsMatcher.keyIsDefined(SemanticsActions.ScrollBy))
        compose.mainClock.autoAdvance = false
        try {
            content.performTouchInput { swipeUp(startY = height * .6f, endY = height * .5f, durationMillis = 100) }
            val released = range.value()
            compose.mainClock.advanceTimeBy(32)
            assertTrue("a vertical fling keeps moving after release", range.value() > released)
            assertTrue("the fling has not reached the bottom (${range.value()}/${range.maxValue()})", range.value() < range.maxValue())
            content.performTouchInput { swipeLeft(startX = width * .9f, endX = width * .1f, durationMillis = 150) }
            compose.mainClock.advanceTimeUntil(timeoutMillis = 2_000) { settled.last() == OnboardingPage.Journal }
            compose.onNodeWithContentDescription("Page 3 of 4").assertIsDisplayed()
            compose.runOnIdle { assertEquals(listOf(OnboardingPage.Windmill, OnboardingPage.Roadmap, OnboardingPage.Journal), settled) }
        } finally {
            compose.mainClock.autoAdvance = true
        }
    }

    @Test
    fun everyPageSetsOnePictureInOnePlaceWithTheFreeHeightSharedTwoToThree() {
        compose.setContent {
            CompositionLocalProvider(LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = true) }
            }
        }
        val scenes = listOf(
            "A traveller walks a winding path toward a windmill at sunset.",
            "A picker reaches for ripe fruit on a tree at dusk.",
            "A writer at a table, writing by candlelight under the moon.",
            "A lifter raises a barbell from the floor at dawn.",
        )
        val firstWords = listOf("Three ways to grow.", "ROADMAP", "JOURNAL", "GYM")
        val lastWords = listOf(
            "A skill tree, a journal and a workout log under one roof. You can start without an account.",
            "On the web", "On the web", "In this app",
        )
        val pictures = mutableListOf<Rect>()
        val wordsTop = mutableListOf<Float>()
        val wordsBottom = mutableListOf<Float>()
        val pages = mutableListOf<Rect>()
        scenes.forEachIndexed { index, scene ->
            if (index > 0) compose.onNodeWithText("Next").performClick()
            val picture = compose.onNodeWithContentDescription(scene).assertIsDisplayed().fetchSemanticsNode()
            assertEquals(Role.Image, picture.config[SemanticsProperties.Role])
            assertEquals(5f, picture.config[SemanticsProperties.TraversalIndex])
            assertEquals(emptyList<Any>(), picture.children)
            pictures += picture.boundsInRoot
            wordsTop += compose.onNodeWithText(firstWords[index]).assertIsDisplayed().fetchSemanticsNode().boundsInRoot.top
            wordsBottom += compose.onNodeWithText(lastWords[index]).assertIsDisplayed().fetchSemanticsNode().boundsInRoot.bottom
            pages += compose.onNodeWithTag("onboarding_page_$index", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
        }
        val density = compose.density.density
        val page = pages.first()
        val above = pictures.first().top - page.top
        val below = page.bottom - wordsBottom.max()
        assertEquals(List(4) { page }, pages)
        assertEquals(List(4) { Rect(Offset((page.width - 346 * density) / 2, page.top + above), Size(346 * density, 346 * density)) }, pictures)
        assertEquals(List(4) { pictures.first().bottom + 28 * density }, wordsTop)
        assertEquals(((above + below).toInt() * 2 / 5).toFloat(), above)
        assertTrue("the board leaves height free above the picture ($above)", above > 0f)
    }

    @Test
    fun largeTextLeadsWithTheWordsAndSetsA260PictureUnderThem() {
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, 1.5f), LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = true) }
            }
        }
        val scenes = listOf(
            "A traveller walks a winding path toward a windmill at sunset.",
            "A picker reaches for ripe fruit on a tree at dusk.",
            "A writer at a table, writing by candlelight under the moon.",
            "A lifter raises a barbell from the floor at dawn.",
        )
        val firstWords = listOf("Three ways to grow.", "ROADMAP", "JOURNAL", "GYM")
        val lastWords = listOf(
            "A skill tree, a journal and a workout log under one roof. You can start without an account.",
            "On the web", "On the web", "In this app",
        )
        val density = compose.density.density
        val pictures = mutableListOf<Rect>()
        val expected = mutableListOf<Rect>()
        val wordsTop = mutableListOf<Float>()
        scenes.forEachIndexed { index, scene ->
            if (index > 0) compose.onNodeWithText("Next").performClick()
            val picture = compose.onNodeWithContentDescription(scene).fetchSemanticsNode()
            val last = compose.onNodeWithText(lastWords[index]).fetchSemanticsNode()
            val page = compose.onNodeWithTag("onboarding_page_$index", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot
            assertEquals(5f, picture.config[SemanticsProperties.TraversalIndex])
            pictures += Rect(picture.positionInRoot, picture.size.toSize())
            expected += Rect(Offset((page.width - 260 * density) / 2, last.positionInRoot.y + last.size.height + 28 * density),
                Size(260 * density, 260 * density))
            wordsTop += compose.onNodeWithText(firstWords[index]).fetchSemanticsNode().positionInRoot.y
        }
        assertEquals(expected, pictures)
        assertEquals(List(4) { wordsTop.first() }, wordsTop)
    }

    @Test
    @Config(qualifiers = "w320dp-h640dp-xhdpi")
    fun aPageWhoseWordsDoNotFitScrollsAndFadesItsFootIntoTheCanvas() {
        lateinit var view: View
        compose.setContent {
            view = LocalView.current
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, 2f), LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = true) }
            }
        }
        compose.onNodeWithText("Next").performClick()
        val page = compose.onNodeWithTag("onboarding_page_1", useUnmergedTree = true)
        val viewport = page.fetchSemanticsNode().boundsInRoot
        assertTrue(page.fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange].maxValue() > 0f)
        val unscrolled = compose.onNodeWithContentDescription("A picker reaches for ripe fruit on a tree at dusk.").fetchSemanticsNode()
        page.performSemanticsAction(SemanticsActions.ScrollBy) {
            it(0f, unscrolled.positionInRoot.y + unscrolled.size.height / 2 - viewport.bottom)
        }
        val fade = 24 * compose.density.density
        val picture = compose.onNodeWithContentDescription("A picker reaches for ripe fruit on a tree at dusk.").fetchSemanticsNode()
        assertTrue("the picture crosses the page's foot",
            picture.positionInRoot.y < viewport.bottom - fade - 4 && picture.positionInRoot.y + picture.size.height > viewport.bottom)
        val canvas = GymSkin.Instrument.canvas
        fun apart(pixel: Int): Float = Color(pixel).let { maxOf(abs(it.red - canvas.red), abs(it.green - canvas.green), abs(it.blue - canvas.blue)) }
        val foot = mutableListOf<Float>()
        val overTheFade = mutableListOf<Float>()
        compose.runOnIdle {
            val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
            view.draw(Canvas(bitmap))
            for (step in 3..7) {
                val x = (viewport.left + viewport.width * step / 10).toInt()
                foot += apart(bitmap.getPixel(x, viewport.bottom.toInt() - 1))
                overTheFade += apart(bitmap.getPixel(x, (viewport.bottom - fade).toInt() - 4))
            }
            bitmap.recycle()
        }
        assertTrue("the foot is the canvas ($foot)", foot.all { it < .03f })
        assertTrue("the picture shows over the fade ($overTheFade)", overTheFade.any { it > .2f })
    }

    @Test
    @Config(qualifiers = "w320dp-h480dp-xhdpi")
    fun aScrolledPageFadesItsHeadAsDeepAsItIsScrolledUpTo24DpAndAnUnscrolledPageShowsItWhole() {
        lateinit var view: View
        compose.setContent {
            view = LocalView.current
            CompositionLocalProvider(LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = true) }
            }
        }
        compose.onNodeWithText("Next").performClick()
        val page = compose.onNodeWithTag("onboarding_page_1", useUnmergedTree = true)
        val viewport = page.fetchSemanticsNode().boundsInRoot
        val picture = compose.onNodeWithContentDescription("A picker reaches for ripe fruit on a tree at dusk.").fetchSemanticsNode()
        val range = page.fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange].maxValue()
        assertEquals("the picture stands at the page's head", viewport.top, picture.positionInRoot.y)
        assertTrue("the page scrolls past its fade ($range)", range >= 80f)
        val top = viewport.top.toInt()
        val fade = (24 * compose.density.density).toInt()
        val canvas = GymSkin.Instrument.canvas
        fun apart(pixel: Int, other: Color): Float = Color(pixel).let { maxOf(abs(it.red - other.red), abs(it.green - other.green), abs(it.blue - other.blue)) }
        fun row(y: Int): List<Int> = compose.runOnIdle {
            val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
            view.draw(Canvas(bitmap))
            (4..6).map { bitmap.getPixel((viewport.left + viewport.width * it / 10).toInt(), y) }.also { bitmap.recycle() }
        }

        val rimAtTheHead = row(top + 2)[1]
        val pictureAtRest = row(top + 16)
        val deeperAtRest = row(top + 80 + fade + 4)
        assertEquals("an unscrolled page draws the rim at its head as it draws it at the picture's foot",
            row(top + picture.size.height - 3)[1], rimAtTheHead)
        assertTrue("the rim stands off the canvas", apart(rimAtTheHead, canvas) > .05f)
        assertTrue("the picture stands off the canvas ($pictureAtRest, $deeperAtRest)",
            (pictureAtRest + deeperAtRest).all { apart(it, canvas) > .05f })

        page.performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, 8f) }
        val underAShallowFade = row(top + 8).zip(pictureAtRest) { now, rest -> apart(now, Color(rest)) }
        assertTrue("a page scrolled 8 px fades no deeper than 8 px ($underAShallowFade)", underAShallowFade.all { it < .02f })

        page.performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, 72f) }
        val head = row(top).map { apart(it, canvas) }
        val underTheFade = row(top + fade + 4).zip(deeperAtRest) { now, rest -> apart(now, Color(rest)) }
        assertTrue("the head is the canvas ($head)", head.all { it < .03f })
        assertTrue("the picture shows whole under the 24 dp fade ($underTheFade)", underTheFade.all { it < .02f })
    }

    @Test
    fun theKickersDotAndItsGapGrowWithTheText() {
        val textSize = mutableFloatStateOf(1f)
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, textSize.floatValue), LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = true) }
            }
        }
        compose.onNodeWithText("Next").performClick()
        val onThePage = hasAnyAncestor(hasTestTag("onboarding_page_1"))
        val dotAndGap = listOf(1f, 2f).map { size ->
            compose.runOnIdle { textSize.floatValue = size }
            val dot = compose.onNode(hasTestTag("onboarding_kicker_dot") and onThePage, useUnmergedTree = true).fetchSemanticsNode()
            val kicker = compose.onNode(hasText("ROADMAP") and onThePage, useUnmergedTree = true).fetchSemanticsNode()
            dot.size.toSize() to kicker.positionInRoot.x - dot.positionInRoot.x - dot.size.width
        }
        val density = compose.density.density
        assertEquals(listOf(Size(7 * density, 7 * density) to 8 * density, Size(14 * density, 14 * density) to 16 * density), dotAndGap)
    }

    @Test
    @Config(qualifiers = "w320dp-h640dp-xhdpi")
    fun theBarSetsTheWordWholeBesideTheMarkOrTheMarkAloneWhereSkipLeavesNoRoom() {
        val textSize = mutableFloatStateOf(1f)
        compose.setContent {
            val activity = LocalContext.current
            val configuration = LocalConfiguration.current
            val density = LocalDensity.current
            val german = remember { activity.createConfigurationContext(Configuration(configuration).apply { setLocale(Locale.GERMAN) }) }
            CompositionLocalProvider(LocalContext provides german, LocalDensity provides Density(density.density, textSize.floatValue),
                LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = true) }
            }
        }
        val density = compose.density.density
        val mark = Size((42.45f * density).roundToInt().toFloat(), 44 * density)
        val word = compose.onNodeWithText("Windmill", useUnmergedTree = true).assertIsDisplayed()
        val lines = mutableListOf<TextLayoutResult>()
        word.performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(lines) }
        assertEquals(1, lines.single().lineCount)
        assertEquals(Size(mark.width + 10 * density + word.fetchSemanticsNode().size.width, mark.height),
            compose.onNodeWithContentDescription("Windmill").assertIsDisplayed().fetchSemanticsNode().size.toSize())

        compose.runOnIdle { textSize.floatValue = 2f }
        compose.onNodeWithText("Überspringen").assertIsDisplayed()
        assertEquals(mark, compose.onNodeWithContentDescription("Windmill").assertIsDisplayed().fetchSemanticsNode().size.toSize())
        assertEquals(emptyList<Rect>(), compose.onAllNodesWithText("Windmill", useUnmergedTree = true).fetchSemanticsNodes()
            .filter { it.layoutInfo.isPlaced }.map { it.boundsInRoot })
    }

    @Test
    fun everyTitleAndBodyStandsCentredInBalancedLinesAndIsNeverHyphenated() {
        compose.setContent {
            CompositionLocalProvider(LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}, reducedMotion = true) }
            }
        }
        val set = OnboardingPage.entries.flatMap { page ->
            if (page.ordinal > 0) compose.onNodeWithText("Next").performClick()
            listOf(page.title, page.body).map { words ->
                val layouts = mutableListOf<TextLayoutResult>()
                compose.onNodeWithText(compose.activity.getString(words)).performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(layouts) }
                layouts.single().layoutInput.style.let { Triple(it.textAlign, it.lineBreak, it.hyphens) }
            }
        }
        assertEquals(List(8) { Triple(TextAlign.Center, LineBreak.Heading, Hyphens.None) }, set)
    }

    @Test
    fun twoActivationsInOneFrameExitOnce() {
        var exits = 0
        compose.setContent {
            CompositionLocalProvider(LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = { exits++ }, reducedMotion = true) }
            }
        }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        val skip = compose.onNodeWithText("Skip").fetchSemanticsNode().config[SemanticsActions.OnClick].action!!
        compose.runOnUiThread { repeat(2) { skip() } }
        compose.runOnIdle {
            assertEquals(listOf(
                "onboarding_opened" to mapOf("state" to "first_launch"),
                "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "windmill"),
                "onboarding_exited" to mapOf("state" to "first_launch", "screen" to "windmill", "outcome" to "skipped"),
            ), events)
            assertEquals(1, exits)
        }
    }

    @Test
    @Config(qualifiers = "w320dp-h640dp-xhdpi")
    fun everyShippedLanguageSetsEveryWordWholeAtEveryTextSize() {
        val language = mutableStateOf(AppLanguage.shipped.first())
        val textSize = mutableFloatStateOf(1f)
        compose.setContent {
            val activity = LocalContext.current
            val configuration = LocalConfiguration.current
            val density = LocalDensity.current
            val spoken = remember(language.value) {
                activity.createConfigurationContext(Configuration(configuration).apply { setLocale(language.value) })
            }
            CompositionLocalProvider(LocalContext provides spoken, LocalDensity provides Density(density.density, textSize.floatValue),
                LocalTelemetry provides telemetry) {
                GymMaterial { key(language.value, textSize.floatValue) { OnboardingPager(replay = true, onExit = {}, reducedMotion = true) } }
            }
        }
        val split = mutableListOf<String>()
        for (locale in AppLanguage.shipped) for (size in listOf(1f, 1.3f, 1.5f, 2f)) {
            compose.runOnIdle { language.value = locale; textSize.floatValue = size }
            val resources = compose.activity.createConfigurationContext(
                Configuration(compose.activity.resources.configuration).apply { setLocale(locale) }).resources
            for (page in OnboardingPage.entries) {
                if (page.ordinal > 0) compose.onNodeWithText(resources.getString(R.string.onboarding_next)).performClick()
                for (words in listOf(page.title, page.body).map(resources::getString)) {
                    val layouts = mutableListOf<TextLayoutResult>()
                    compose.onNodeWithText(words).performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(layouts) }
                    val layout = layouts.single()
                    val breaks = (0 until layout.lineCount - 1).map { layout.getLineEnd(it) }
                    if (layout.hasVisualOverflow || breaks.any { words[it - 1] != ' ' }) {
                        split += "${locale.toLanguageTag()} at $size: " + (listOf(0) + breaks + words.length).zipWithNext(words::substring)
                    }
                }
            }
        }
        assertEquals(emptyList<String>(), split)
    }

    @Test
    fun everyShippedLanguageCarriesItsTitleBodyAndPictureDescriptionForEveryPage() {
        val copy = mapOf(
            "en" to listOf(
                "Three ways to grow.",
                "A skill tree, a journal and a workout log under one roof. You can start without an account.",
                "A traveller walks a winding path toward a windmill at sunset.",
                "Map what you’re learning.",
                "Plant a goal as a tree of steps. Each one you finish opens the next, and you watch it grow.",
                "A picker reaches for ripe fruit on a tree at dusk.",
                "A page a night.",
                "End the day with a line or a page, in your own words.",
                "A writer at a table, writing by candlelight under the moon.",
                "Log the set.",
                "Two taps a set, and next time your numbers are already there.",
                "A lifter raises a barbell from the floor at dawn.",
            ),
            "de" to listOf(
                "Drei Wege zu wachsen.",
                "Ein Skilltree, ein Tagebuch und ein Trainingsprotokoll unter einem Dach. Du kannst auch ohne Konto starten.",
                "Eine Reisende geht bei Sonnenuntergang auf einem gewundenen Weg zu einer Windmühle.",
                "Plane, was du lernst.",
                "Pflanz ein Ziel als Baum aus Schritten. Jeder erledigte Schritt öffnet den nächsten, und du siehst deinen Baum wachsen.",
                "Eine Pflückerin greift in der Abenddämmerung nach reifen Früchten an einem Baum.",
                "Eine Seite pro Abend.",
                "Beende den Tag mit einer Zeile oder einer Seite, in deinen eigenen Worten.",
                "Jemand sitzt am Tisch und schreibt bei Kerzenlicht unter dem Mond.",
                "Trag den Satz ein.",
                "Zweimal tippen pro Satz, und beim nächsten Mal stehen deine Zahlen schon da.",
                "Ein Athlet hebt im Morgengrauen eine Langhantel vom Boden.",
            ),
            "es" to listOf(
                "Tres formas de crecer.",
                "Un árbol de habilidades, un diario y un registro de entrenamiento bajo un mismo techo. Puedes empezar sin cuenta.",
                "Una viajera camina por un sendero sinuoso hacia un molino de viento al atardecer.",
                "Traza lo que estás aprendiendo.",
                "Planta un objetivo como un árbol de pasos. Cada paso que terminas abre el siguiente, y ves crecer tu árbol.",
                "Una recolectora alcanza la fruta madura de un árbol al anochecer.",
                "Una página cada noche.",
                "Termina el día con una línea o una página, con tus propias palabras.",
                "Alguien escribe en una mesa a la luz de una vela, bajo la luna.",
                "Registra la serie.",
                "Dos toques por serie, y la próxima vez tus números ya están ahí.",
                "Un atleta levanta una barra del suelo al amanecer.",
            ),
            "fr" to listOf(
                "Trois façons de grandir.",
                "Un arbre de compétences, un journal et un carnet d’entraînement sous un même toit. Tu peux commencer sans compte.",
                "Une voyageuse suit un chemin sinueux vers un moulin à vent au coucher du soleil.",
                "Cartographie ce que tu apprends.",
                "Plante un objectif sous forme d’arbre d’étapes. Chaque étape terminée ouvre la suivante, et tu le vois grandir.",
                "Une cueilleuse tend la main vers les fruits mûrs d’un arbre au crépuscule.",
                "Une page par soir.",
                "Termine la journée par une ligne ou une page, avec tes propres mots.",
                "Quelqu’un écrit à une table, à la lueur d’une bougie, sous la lune.",
                "Note la série.",
                "Deux appuis par série, et la prochaine fois tes chiffres sont déjà là.",
                "Un athlète soulève une barre du sol à l’aube.",
            ),
            "pt" to listOf(
                "Três jeitos de crescer.",
                "Uma árvore de habilidades, um diário e um registro de treinos sob o mesmo teto. Você pode começar sem conta.",
                "Uma viajante caminha por uma trilha sinuosa em direção a um moinho de vento ao pôr do sol.",
                "Mapeie o que você está aprendendo.",
                "Plante um objetivo como uma árvore de etapas. Cada etapa concluída libera a próxima, e você vê a árvore crescer.",
                "Uma mulher alcança as frutas maduras de uma árvore ao anoitecer.",
                "Uma página por noite.",
                "Termine o dia com uma linha ou uma página, com suas palavras.",
                "Alguém escreve à mesa, à luz de uma vela, sob a lua.",
                "Registre a série.",
                "Dois toques por série, e na próxima vez seus números já estão lá.",
                "Um atleta levanta uma barra do chão ao amanhecer.",
            ),
            "ru" to listOf(
                "Три способа расти.",
                "Дерево навыков, дневник и\u00A0журнал тренировок под одной крышей. Начать можно и\u00A0без аккаунта.",
                "Путница идёт по извилистой тропе к ветряной мельнице на закате.",
                "Нанеси на\u00A0карту то, что изучаешь.",
                "Посади цель как дерево шагов. Каждый завершённый шаг открывает следующий, и\u00A0ты видишь, как оно растёт.",
                "Женщина тянется к спелым плодам на дереве в сумерках.",
                "По странице каждый вечер.",
                "Заверши день строчкой или страницей\u00A0— своими словами.",
                "Человек пишет за столом при свече под луной.",
                "Запиши подход.",
                "Два нажатия на\u00A0подход\u00A0— и\u00A0в\u00A0следующий раз твои цифры уже на\u00A0месте.",
                "Атлет поднимает штангу с пола на рассвете.",
            ),
            "bn" to listOf(
                "বেড়ে ওঠার তিনটি পথ।",
                "স্কিল ট্রি, জার্নাল আর ওয়ার্কআউট লগ, এক ছাদের নিচে। অ্যাকাউন্ট ছাড়াও শুরু করতে পারেন।",
                "সূর্যাস্তের সময় একজন পথিক আঁকাবাঁকা পথ ধরে একটি হাওয়াকলের দিকে হাঁটছেন।",
                "যা শিখছেন, তার মানচিত্র আঁকুন।",
                "একটি লক্ষ্যকে ধাপের গাছ হিসেবে রোপণ করুন। প্রতিটি ধাপ শেষ করলে পরেরটি খুলে যায়, আর আপনি দেখেন গাছটি বেড়ে উঠছে।",
                "গোধূলিতে একজন নারী গাছের পাকা ফলের দিকে হাত বাড়াচ্ছেন।",
                "প্রতি রাতে একটি পাতা।",
                "দিনটা শেষ করুন এক লাইন বা এক পাতা লিখে, নিজের ভাষায়।",
                "চাঁদের নিচে মোমবাতির আলোয় একজন টেবিলে বসে লিখছেন।",
                "সেটটি লগ করুন।",
                "প্রতি সেটে দুটি ট্যাপ, আর পরের বার আপনার সংখ্যাগুলো আগে থেকেই বসানো থাকে।",
                "ভোরে একজন ভারোত্তোলক মেঝে থেকে বারবেল তুলছেন।",
            ),
            "id" to listOf(
                "Tiga cara untuk bertumbuh.",
                "Pohon keterampilan, jurnal, dan log latihan di bawah satu atap. Kamu bisa mulai tanpa akun.",
                "Seorang pengembara menyusuri jalan setapak berkelok menuju kincir angin saat matahari terbenam.",
                "Petakan apa yang kamu pelajari.",
                "Tanam tujuanmu sebagai pohon langkah. Setiap langkah yang selesai membuka langkah berikutnya, dan kamu melihat pohonmu tumbuh.",
                "Seorang pemetik meraih buah matang di pohon saat senja.",
                "Satu halaman setiap malam.",
                "Akhiri hari dengan satu baris atau satu halaman, dengan kata-katamu sendiri.",
                "Seseorang menulis di meja, diterangi cahaya lilin, di bawah bulan.",
                "Catat set\u2011nya.",
                "Dua ketukan per set, dan di latihan berikutnya angkamu sudah terisi.",
                "Seorang atlet mengangkat barbel dari lantai saat fajar.",
            ),
        )
        val carried = AppLanguage.shipped.associate { locale ->
            val resources = compose.activity.createConfigurationContext(
                Configuration(compose.activity.resources.configuration).apply { setLocale(locale) }).resources
            locale.toLanguageTag() to OnboardingPage.entries.flatMap { listOf(it.title, it.body, it.scene).map(resources::getString) }
        }
        assertEquals(copy, carried)
    }

    @Test
    fun reducedMotionReplayShowsEveryPageAndReportsItsCompletedExit() {
        var exits = 0
        compose.setContent {
            CompositionLocalProvider(LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = true, onExit = { exits++ }, reducedMotion = true) }
            }
        }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.onNodeWithText("Three ways to grow.").assertIsDisplayed()
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
        compose.onNodeWithText("Map what you’re learning.").assertIsDisplayed()
        compose.onNodeWithText("On the web").assertIsDisplayed()
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithContentDescription("Page 3 of 4").assertIsDisplayed()
        compose.onNodeWithText("A page a night.").assertIsDisplayed()
        compose.onNodeWithText("On the web").assertIsDisplayed()
        compose.onNodeWithText("Next").performClick()
        compose.onNodeWithContentDescription("Page 4 of 4").assertIsDisplayed()
        compose.onNodeWithText("Log the set.").assertIsDisplayed()
        compose.onNodeWithText("In this app").assertIsDisplayed()
        compose.onNodeWithText("Done").performClick()
        compose.runOnIdle {
            assertEquals(1, exits)
            assertEquals(listOf(
                "onboarding_opened" to mapOf("state" to "replay"),
                "onboarding_page_viewed" to mapOf("state" to "replay", "screen" to "windmill"),
                "onboarding_action" to mapOf("state" to "replay", "screen" to "windmill", "action" to "next"),
                "onboarding_page_viewed" to mapOf("state" to "replay", "screen" to "roadmap"),
                "onboarding_action" to mapOf("state" to "replay", "screen" to "roadmap", "action" to "next"),
                "onboarding_page_viewed" to mapOf("state" to "replay", "screen" to "journal"),
                "onboarding_action" to mapOf("state" to "replay", "screen" to "journal", "action" to "next"),
                "onboarding_page_viewed" to mapOf("state" to "replay", "screen" to "gym"),
                "onboarding_exited" to mapOf("state" to "replay", "screen" to "gym", "outcome" to "completed"),
            ), events)
        }
    }

    @Test
    @Config(shadows = [MotionSettingsReadFailure::class])
    fun unreadableAnimatorScaleReportsAndNavigatesWithReducedMotion() {
        val context = compose.activity.createConfigurationContext(Configuration(compose.activity.resources.configuration))
        assertNotSame(compose.activity.contentResolver, context.contentResolver)
        val error = IllegalStateException("private settings read fixture")
        MotionSettingsReadFailure.resolver = context.contentResolver
        MotionSettingsReadFailure.error = error
        failureExpected = true
        compose.setContent {
            CompositionLocalProvider(LocalContext provides context, LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}) }
            }
        }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.mainClock.autoAdvance = false
        try {
            compose.onNodeWithText("Next").performClick()
            compose.mainClock.advanceTimeByFrame()
            compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
            compose.runOnIdle {
                assertEquals(listOf("onboarding_motion_settings" to error), failures)
                assertEquals(listOf(
                    "onboarding_opened" to mapOf("state" to "first_launch"),
                    "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "windmill"),
                    "onboarding_action" to mapOf("state" to "first_launch", "screen" to "windmill", "action" to "next"),
                    "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "roadmap"),
                ), events)
            }
        } finally {
            compose.mainClock.autoAdvance = true
        }
    }

    @Test
    fun failedMotionObserverRegistrationReportsAndNavigatesWithReducedMotion() {
        val context = compose.activity.createConfigurationContext(Configuration(compose.activity.resources.configuration))
        assertNotSame(compose.activity.contentResolver, context.contentResolver)
        val error = IllegalStateException("private observer registration fixture")
        shadowOf(context.contentResolver).setRegisterContentProviderException(
            Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE), error)
        failureExpected = true
        compose.setContent {
            CompositionLocalProvider(LocalContext provides context, LocalTelemetry provides telemetry) {
                GymMaterial { OnboardingPager(replay = false, onExit = {}) }
            }
        }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.mainClock.autoAdvance = false
        try {
            compose.onNodeWithText("Next").performClick()
            compose.mainClock.advanceTimeByFrame()
            compose.onNodeWithContentDescription("Page 2 of 4").assertIsDisplayed()
            compose.runOnIdle {
                assertEquals(listOf("onboarding_motion_settings" to error), failures)
                assertEquals(listOf(
                    "onboarding_opened" to mapOf("state" to "first_launch"),
                    "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "windmill"),
                    "onboarding_action" to mapOf("state" to "first_launch", "screen" to "windmill", "action" to "next"),
                    "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "roadmap"),
                ), events)
            }
        } finally {
            compose.mainClock.autoAdvance = true
        }
    }

    @Test
    @Config(shadows = [MotionObserverRemovalFailure::class])
    fun failedMotionObserverRemovalReportsAndAllowsThePagerToLeaveComposition() {
        val context = compose.activity.createConfigurationContext(Configuration(compose.activity.resources.configuration))
        assertNotSame(compose.activity.contentResolver, context.contentResolver)
        val error = IllegalStateException("private observer removal fixture")
        (shadowOf(context.contentResolver) as MotionObserverRemovalFailure).error = error
        failureExpected = true
        val visible = mutableStateOf(true)
        compose.setContent {
            CompositionLocalProvider(LocalContext provides context, LocalTelemetry provides telemetry) {
                GymMaterial { if (visible.value) OnboardingPager(replay = false, onExit = {}) }
            }
        }
        compose.onNodeWithContentDescription("Page 1 of 4").assertIsDisplayed()
        compose.runOnIdle { assertEquals(emptyList<Pair<String, Throwable>>(), failures); visible.value = false }
        compose.onNodeWithTag("onboarding").assertDoesNotExist()
        compose.runOnIdle {
            assertEquals(listOf("onboarding_motion_settings" to error), failures)
            assertEquals(listOf(
                "onboarding_opened" to mapOf("state" to "first_launch"),
                "onboarding_page_viewed" to mapOf("state" to "first_launch", "screen" to "windmill"),
            ), events)
        }
    }
}

class OnboardingFrameTests {
    @Test
    fun theBoardsPhoneSetsA346PictureWithTheFreeHeightSharedTwoToThree() {
        val frame = OnboardingFrame(density = 1f, height = 675, column = 372, words = listOf(96, 160, 136, 160), wordsLead = false)
        assertEquals(listOf(346, 28, 56, 85), listOf(frame.picture, frame.gap, frame.top, 675 - frame.top - frame.picture - frame.gap - 160))
        assertEquals(listOf(false, false, false, false), OnboardingPage.entries.map(frame::scrolls))
    }

    @Test
    fun thePictureTakesWhatTheTallestWordsLeaveBetween150And346AndNeverMoreThanTheColumn() {
        val pictures = listOf(900, 675, 534, 500, 338, 300).map { height ->
            OnboardingFrame(density = 1f, height = height, column = 372, words = listOf(96, 160, 136, 160), wordsLead = false).picture
        }
        assertEquals(listOf(346, 346, 346, 312, 150, 150), pictures)
        val narrow = OnboardingFrame(density = 1f, height = 675, column = 280, words = listOf(96, 198, 136, 160), wordsLead = false)
        assertEquals(listOf(280, 67), listOf(narrow.picture, narrow.top))
        val dense = OnboardingFrame(density = 2.5f, height = 1688, column = 930, words = listOf(240, 400, 340, 400), wordsLead = false)
        assertEquals(listOf(865, 70, 141), listOf(dense.picture, dense.gap, dense.top))
    }

    @Test
    fun aPageScrollsOnlyWhenItsOwnWordsDoNotFit() {
        val frame = OnboardingFrame(density = 1f, height = 320, column = 372, words = listOf(96, 160, 136, 160), wordsLead = false)
        assertEquals(listOf(150, 0), listOf(frame.picture, frame.top))
        assertEquals(listOf(false, true, false, true), OnboardingPage.entries.map(frame::scrolls))
    }

    @Test
    fun largeTextSetsA260PictureUnderTheWordsAndKeepsTheTwoToThreeShare() {
        val phone = OnboardingFrame(density = 1f, height = 675, column = 372, words = listOf(300, 500, 380, 480), wordsLead = true)
        assertEquals(listOf(260, 0), listOf(phone.picture, phone.top))
        assertEquals(listOf(false, true, false, true), OnboardingPage.entries.map(phone::scrolls))
        val tall = OnboardingFrame(density = 1f, height = 1200, column = 240, words = listOf(300, 500, 380, 480), wordsLead = true)
        assertEquals(listOf(240, 172), listOf(tall.picture, tall.top))
        assertEquals(listOf(false, false, false, false), OnboardingPage.entries.map(tall::scrolls))
    }
}

@Implements(Settings.Global::class)
class MotionSettingsReadFailure : ShadowGlobal() {
    companion object {
        var resolver: ContentResolver? = null
        var error: RuntimeException? = null

        @JvmStatic
        @Implementation(methodName = "getFloat")
        fun readFloat(cr: ContentResolver, name: String, defaultValue: Float): Float {
            if (cr === resolver && name == Settings.Global.ANIMATOR_DURATION_SCALE) throw requireNotNull(error)
            return ShadowGlobal.getFloat(cr, name, defaultValue)
        }
    }
}

@Implements(ContentResolver::class)
class MotionObserverRemovalFailure : ShadowContentResolver() {
    var error: RuntimeException? = null

    @Implementation
    public override fun unregisterContentObserver(observer: ContentObserver) {
        error?.let { throw it }
        super.unregisterContentObserver(observer)
    }
}
