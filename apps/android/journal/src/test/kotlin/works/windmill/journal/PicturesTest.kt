package works.windmill.journal

import android.os.Build
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.test.swipeUp
import java.time.LocalDate
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.design.R
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.journal.talk.PlayedTalk
import works.windmill.journal.talk.TalkPicturesTest
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.pictures.onAndroid

// The boards' own nights. A phone is as high here as the system's bars leave it.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class PicturesTest {
    private val nights = listOf(
        DayPage(LocalDate.of(2026, 9, 24), "Quiet day. Parser notes done; nothing else moved at all."),
        DayPage(
            LocalDate.of(2026, 9, 25),
            "Long day. The walk home was the best part — the rain had just stopped and the street smelled of it.",
        ),
    )
    private val tonight = DayPage(
        LocalDate.of(2026, 9, 26),
        "Short walk, then an early night. The rain had stopped by six and I finally finished the book.",
    )
    private val longNight = tonight.copy(words = List(12) { tonight.words }.joinToString("\n\n"))

    // The same words above and in the field, where a line of one that is higher than the other's would show.
    private val bengaliNight = tonight.copy(words = "আজ বৃষ্টি থেমে গেছে।\nঅনেকক্ষণ হাঁটলাম, তারপর বইটা শেষ করলাম।\nShort walk.\n")

    private val passages = listOf(
        Echo(LocalDate.of(2026, 5, 29), "The long walk home helped me notice the evening.", 0..47, EchoOrigin.Spoken, isUseful = false),
        Echo(
            LocalDate.of(2026, 3, 14),
            "If I’m honest, the best part of the last project was the fortnight I spent writing the parser by hand.",
            0..101,
            EchoOrigin.Typed,
            isUseful = false,
        ),
        Echo(LocalDate.of(2026, 1, 29), "Pay attention to the walk, not the destination.", 0..46, EchoOrigin.Copied, isUseful = false),
        Echo(LocalDate.of(2025, 8, 22), "a short walk", 0..11, EchoOrigin.Typed, isUseful = false),
    )

    private val march = listOf(
        "Rain on the roof all night. Tea, and the last of the marmalade.",
        "A long call, then a slow walk to think it over. The first blossom is out on the corner.",
        "Slow start. Coffee, the long list, and none of it done by lunch.",
        "If I’m honest, the best part of the last project was the fortnight I spent writing the parser by hand — no " +
            "framework, no generator, just me and a notebook full of grammars.",
        "Walked to the river after work. Nothing to report, which was the point.",
        "Small task",
    ).mapIndexed { at, words -> DayPage(LocalDate.of(2026, 3, 11 + at), words) }
    private val parser =
        Echo(LocalDate.of(2026, 3, 14), "the fortnight I spent writing the parser by hand", 53..100, EchoOrigin.Typed, isUseful = false)

    private val all = listOf(
        atRest("night", Phone(412, 839, night = true)),
        atRest("day", Phone(412, 839)),
        atRest("german", Phone(360, 724, language = "de")),
        atRest("bengali", Phone(360, 724, language = "bn", night = true)),
        atRest("text-200", Phone(412, 839, textScale = 2f)),
        atRest("wide", Phone(840, 852)),
        atRest("bengali-words", Phone(360, 724, language = "bn"), bengaliNight, listOf(bengaliNight.copy(day = nights[1].day))),
        atRest("a-long-night", Phone(412, 839), longNight),

        firstOpen("night", Phone(412, 839, night = true)),
        firstOpen("day", Phone(412, 839)),
        firstOpen("german", Phone(360, 724, language = "de")),
        firstOpen("bengali", Phone(360, 724, language = "bn", night = true)),
        firstOpen("text-200", Phone(412, 839, textScale = 2f)),
        firstOpen("too-low-for-the-note", Phone(712, 320)),
        firstOpen("come-later", Phone(360, 724, language = "de"), comesLater = true),

        menu("night", Phone(412, 839, night = true)),
        menu("day", Phone(412, 839)),
        menu("german", Phone(360, 724, language = "de")),
        menu("text-200", Phone(412, 839, textScale = 2f)),

        copied("night", Phone(412, 839, night = true)),
        copied("day", Phone(412, 839)),

        question("night", Phone(412, 839, night = true)),
        question("day", Phone(412, 839)),
        question("bengali", Phone(360, 724, language = "bn", night = true)),

        notDeleted("day", Phone(412, 839)),
        notDeleted("german", Phone(360, 724, language = "de")),
        notDeleted("text-200", Phone(412, 839, textScale = 2f)),

        notSaved("night", Phone(412, 839, night = true)),
        notSaved("day", Phone(412, 839)),
        notSaved("german", Phone(360, 724, language = "de")),
        notSaved("bengali", Phone(360, 724, language = "bn", night = true)),
        notSaved("text-200", Phone(412, 839, textScale = 2f)),
        notSaved("full", Phone(412, 839), Saved.Full),

        notRead("night", Phone(412, 839, night = true)),

        notBackedUp("night", Phone(412, 839, night = true)),
        notBackedUp("day", Phone(412, 839)),
        notBackedUp("german", Phone(360, 724, language = "de")),
        notBackedUp("bengali", Phone(360, 724, language = "bn", night = true)),
        notBackedUp("text-200", Phone(412, 839, textScale = 2f)),
        notBackedUp("wide", Phone(840, 852)),
        earlierNotBackedUp("earlier-day", Phone(412, 839)),
        earlierNotBackedUp("earlier-day-night", Phone(412, 839, night = true)),

        keep("night", Phone(412, 839, night = true)),
        keep("day", Phone(412, 839)),
        keep("german", Phone(360, 724, language = "de")),
        keep("text-200", Phone(412, 839, textScale = 2f)),
        keep("wide", Phone(840, 852)),

        readingBack("up", Phone(412, 839), distance = 0f),
        readingBack("down-again", Phone(412, 839), distance = -300f),

        echoCount("night", Phone(412, 839, night = true)),
        echoCount("day", Phone(412, 839)),
        echoCount("new", Phone(412, 839, night = true), isNew = true),

        echoes("night", Phone(412, 839, night = true)),
        echoes("day", Phone(412, 839)),
        echoes("full", Phone(412, 839, night = true), isFull = true),
        echoes("first", Phone(412, 839, night = true), areFirst = true),
        echoes("german-useful", Phone(360, 724, language = "de"), areUseful = true),
        echoes("bengali", Phone(360, 724, language = "bn", night = true)),
        echoes("text-200", Phone(412, 839, textScale = 2f)),
        echoes("wide", Phone(840, 852)),
        echoes("on-its-side", Phone(839, 412)),

        notAnswered("night", Phone(412, 839, night = true)),
        notAnswered("german", Phone(360, 724, language = "de")),

        walk("night", Phone(412, 839, night = true)),
        walk("day", Phone(412, 839)),
        walk("bengali", Phone(360, 724, language = "bn", night = true)),
        walk("text-200", Phone(412, 839, textScale = 2f)),
        walk("wide", Phone(840, 852)),
        walk("held", Phone(412, 839, night = true), isHeld = true),
    )
    private val pictures = Pictures(all)

    private class Given(private val pages: List<DayPage>) : EarlierPages {
        override val count = pages.size

        override fun page(at: Int) = pages[at]
    }

    private class NoPages(private val saved: Saved = Saved.NotWritten) : Pages {
        override val maxBytes = 131_072

        override suspend fun save(day: LocalDate, words: String, over: String) = saved

        override suspend fun delete(day: LocalDate) = false
    }

    private fun atRest(name: String, phone: Phone, page: DayPage = tonight, earlier: List<DayPage> = nights) =
        Picture("at-rest", name, phone) { AtRest(page, earlier) }

    private fun firstOpen(name: String, phone: Phone, comesLater: Boolean = false) =
        Picture("first-open", name, phone) { FirstOpen(comesLater) }

    private fun menu(name: String, phone: Phone) =
        Picture("menu", name, phone, layers = 1, lead = { openMenu() }) { AtRest(tonight, nights) }

    private fun copied(name: String, phone: Phone) =
        Picture("copied", name, phone, layers = 1, lead = { copyOnAndroid12() }) { AtRest(tonight, nights) }

    private fun question(name: String, phone: Phone) =
        Picture("question", name, phone, layers = 1, lead = { askToDelete() }) { AtRest(tonight, nights) }

    private fun notDeleted(name: String, phone: Phone) = Picture(
        "not-deleted",
        name,
        phone,
        layers = 1,
        lead = {
            askToDelete()
            onAllNodes(hasAnyAncestor(isDialog()) and hasClickAction())
                .onFirst()
                .performSemanticsAction(SemanticsActions.OnClick)
        },
    ) { AtRest(tonight, nights) }

    private fun notSaved(name: String, phone: Phone, saved: Saved = Saved.NotWritten) =
        Picture("not-saved", name, phone) { AtRest(tonight, nights, saved = saved, typed = "${tonight.words} All of it.") }

    private fun keep(name: String, phone: Phone) =
        Picture("keep", name, phone) { AtRest(tonight, emptyList(), onKeep = {}) }

    private fun notBackedUp(name: String, phone: Phone) =
        Picture("not-backed-up", name, phone) { AtRest(tonight, nights, refusedDays = setOf(tonight.day)) }

    private fun notRead(name: String, phone: Phone) =
        Picture("not-read", name, phone) { AtRest(tonight, nights, onReadAgain = {}) }

    private fun earlierNotBackedUp(name: String, phone: Phone) =
        Picture("not-backed-up", name, phone) { AtRest(tonight, nights, refusedDays = setOf(nights.last().day)) }

    // Up among the earlier pages, and from there down again.
    private fun readingBack(name: String, phone: Phone, distance: Float) = Picture(
        "reading-back",
        name,
        phone,
        lead = {
            val list = onNode(hasScrollToIndexAction())
            list.performTouchInput { swipe(Offset(200f, 150f), Offset(200f, 700f), durationMillis = 1_000) }
            waitForIdle()
            if (distance < 0) {
                list.performTouchInput { swipe(Offset(200f, 600f), Offset(200f, 600f + distance), durationMillis = 1_000) }
            }
        },
    ) { AtRest(longNight, List(10) { nights[it % 2].copy(day = nights[0].day.minusDays(10L - it)) }) }

    private fun echoCount(name: String, phone: Phone, isNew: Boolean = false) = Picture("echo-count", name, phone) {
        AtRest(tonight, nights, service = PlayedEchoes(tonight.day to passages).apply { if (isNew) arrivedOn = tonight.day })
    }

    private fun echoes(
        name: String,
        phone: Phone,
        isFull: Boolean = false,
        areFirst: Boolean = false,
        areUseful: Boolean = false,
    ) = Picture(
        "echoes",
        name,
        phone,
        layers = 1,
        lead = {
            openEchoes()
            if (isFull) onRoot().performTouchInput { swipeUp(startY = centerY + 20, endY = 100f) }
        },
    ) {
        val found = passages.map { it.copy(isUseful = areUseful) }
        AtRest(tonight, nights, service = PlayedEchoes(tonight.day to found).apply { this.areFirst = areFirst })
    }

    private fun notAnswered(name: String, phone: Phone) = Picture(
        "not-answered",
        name,
        phone,
        lead = {
            openEchoes()
            onAllNodes(hasRole(Role.Button)).onLast().performSemanticsAction(SemanticsActions.OnClick)
        },
    ) { AtRest(tonight, nights, service = PlayedEchoes(tonight.day to passages).apply { isTaken.complete(false) }) }

    // The board's days in March, one of them echoed tonight.
    private fun walk(name: String, phone: Phone, isHeld: Boolean = false) = Picture(
        "walk",
        name,
        phone,
        layers = if (isHeld) 1 else 0,
        lead = {
            openEchoes()
            onNodeWithText(parser.words).performSemanticsAction(SemanticsActions.OnClick)
            waitForIdle()
            if (isHeld) onNode(hasLongClick() and !isHeading()).performSemanticsAction(SemanticsActions.OnLongClick)
        },
    ) { AtRest(tonight, march, service = PlayedEchoes(tonight.day to listOf(parser))) }

    private fun hasLongClick() = SemanticsMatcher.keyIsDefined(SemanticsActions.OnLongClick)

    private fun ComposeUiTest.openEchoes() {
        onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.StateDescription)).performSemanticsAction(SemanticsActions.OnClick)
        waitForIdle()
    }

    private fun ComposeUiTest.openMenu() = onAllNodes(hasRole(Role.Button) and isHeading())
        .onFirst()
        .performSemanticsAction(SemanticsActions.OnClick)

    // From 13 on Android says by itself that something is copied.
    private fun ComposeUiTest.copyOnAndroid12() {
        openMenu()
        onAndroid(Build.VERSION_CODES.S_V2) {
            onAllNodes(hasAnyAncestor(isPopup()) and hasClickAction()).onFirst().performSemanticsAction(SemanticsActions.OnClick)
            waitForIdle()
        }
    }

    private fun ComposeUiTest.askToDelete() {
        openMenu()
        onAllNodes(hasAnyAncestor(isPopup()) and hasClickAction()).onLast().performSemanticsAction(SemanticsActions.OnClick)
    }

    private fun hasRole(role: Role) = SemanticsMatcher.expectValue(SemanticsProperties.Role, role)

    @Composable
    private fun FirstOpen(comesLater: Boolean) {
        val scope = rememberCoroutineScope()
        val first = Tonight(tonight.copy(words = ""), offersHint = true, isFirstOpen = true, showsNote = true)
        val writing = remember {
            when {
                comesLater -> Writing(first.copy(offersHint = false, isFirstOpen = false, showsNote = false), NoPages(), scope).apply { invited(first) }
                else -> Writing(first, NoPages(), scope)
            }
        }

        Page(writing, emptyList())
    }

    @Composable
    private fun AtRest(
        page: DayPage,
        earlier: List<DayPage>,
        saved: Saved = Saved.NotWritten,
        typed: String = page.words,
        refusedDays: Set<LocalDate> = emptySet(),
        onKeep: (() -> Unit)? = null,
        service: Echoes = PlayedEchoes(),
        onReadAgain: (() -> Unit)? = null,
    ) {
        val scope = rememberCoroutineScope()
        val writing = remember {
            Writing(Tonight(page, offersHint = true, isFirstOpen = false, showsNote = false), NoPages(saved), scope).apply {
                typed(typed, composing = false)
                save()
            }
        }

        Page(writing, earlier, refusedDays, onKeep, service, onReadAgain)
    }

    @Composable
    private fun Page(
        writing: Writing,
        earlier: List<DayPage>,
        refusedDays: Set<LocalDate> = emptySet(),
        onKeep: (() -> Unit)? = null,
        service: Echoes = PlayedEchoes(),
        onReadAgain: (() -> Unit)? = null,
    ) {
        val scope = rememberCoroutineScope()
        val deletion = remember { Deletion(NoPages(), scope) }
        val lookingBack = remember { LookingBack(service, scope) }
        val talk = remember { PlayedTalk() }
        val window = checkNotNull(LocalActivity.current).window

        WindmillTheme(Palette.Journal) {
            JournalPage(writing, deletion, Given(earlier), lookingBack, window, refusedDays, onKeep, talk = talk, onReadAgain = onReadAgain) {
                IconButton(R.drawable.book_2, "Journal", {})
            }
        }
    }

    @Test
    fun `at rest`() = pictures.assertUnchanged("at-rest")

    @Test
    fun `on a first open`() = pictures.assertUnchanged("first-open")

    @Test
    fun `an earlier page's menu`() = pictures.assertUnchanged("menu")

    @Test
    fun `an earlier page's words are copied`() = pictures.assertUnchanged("copied")

    @Test
    fun `the question before a page is deleted`() = pictures.assertUnchanged("question")

    @Test
    fun `a page that could not be deleted`() = pictures.assertUnchanged("not-deleted")

    @Test
    fun `a page that could not be saved`() = pictures.assertUnchanged("not-saved")

    @Test
    fun `an account is offered under the page`() = pictures.assertUnchanged("keep")

    @Test
    fun `a page that is not backed up`() = pictures.assertUnchanged("not-backed-up")

    @Test
    fun `a journal that could not be read again`() = pictures.assertUnchanged("not-read")

    @Test
    fun `reading back`() = pictures.assertUnchanged("reading-back")

    @Test
    fun `how many echoes a page has`() = pictures.assertUnchanged("echo-count")

    @Test
    fun `the echoes of a page`() = pictures.assertUnchanged("echoes")

    @Test
    fun `an answer that did not reach the service`() = pictures.assertUnchanged("not-answered")

    @Test
    fun `the page that an echo led to`() = pictures.assertUnchanged("walk")

    @Test
    fun `every picture is taken and none is left over`() = Pictures(all + TalkPicturesTest().all).assertComplete(heaviest = 2_000_000)
}
