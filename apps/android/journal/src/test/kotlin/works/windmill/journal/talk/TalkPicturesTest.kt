package works.windmill.journal.talk

import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performTouchInput
import java.time.LocalDate
import kotlin.math.abs
import kotlin.math.sin
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.core.TalkAnswer
import works.windmill.core.TalkPhase
import works.windmill.core.TalkSentence
import works.windmill.design.R
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.journal.DayPage
import works.windmill.journal.Deletion
import works.windmill.journal.EarlierPages
import works.windmill.journal.JournalPage
import works.windmill.journal.LookingBack
import works.windmill.journal.Pages
import works.windmill.journal.PlayedEchoes
import works.windmill.journal.Saved
import works.windmill.journal.Tonight
import works.windmill.journal.Writing
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

// Talk at the foot of tonight's page, by the boards of 03T and J.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class TalkPicturesTest {
    private val typed = "Short walk, then an early night."
    private val spoken = "$typed\n\nThe rain had stopped by six and I finally finished the book."

    val all = listOf(
        talk("rest-night", Phone(412, 839, night = true)) { },
        talk("rest-day", Phone(412, 839)) { },
        talk("rest-text-200", Phone(320, 640, textScale = 2f)) { },

        talk("opens", Phone(412, 839, night = true)) { it.shown = PlayedTalk.shown(TalkPhase.CONNECTING) },
        talk("listens-night", Phone(412, 839, night = true)) { hears(it, spoken, unsettled = " Tomorrow I") },
        talk("listens-day", Phone(412, 839)) { hears(it, spoken, unsettled = " Tomorrow I") },
        talk("listens-text-200", Phone(320, 640, textScale = 2f)) { hears(it, typed) },
        talk("bridges", Phone(412, 839, night = true)) {
            hears(it, spoken)
            it.shown = it.shown.copy(phase = TalkPhase.BRIDGING)
        },
        talk("last-minute", Phone(360, 724, language = "de")) {
            it.time = 555_000UL
            hears(it, spoken)
        },

        talk("holds", Phone(412, 839, night = true)) { talk ->
            hold(rise = 40f)
            hears(talk, spoken)
        },
        talk("ends", Phone(412, 839, night = true)) { it.shown = PlayedTalk.shown(TalkPhase.ENDING) },

        talk("added-night", Phone(412, 839, night = true), spoken) { it.added(typed, spoken) },
        talk("added-day", Phone(412, 839), spoken) { it.added(typed, spoken) },
        talk("says-night", Phone(412, 839, night = true)) { it.says(TalkSentence.MicrophoneOff) },
        talk("says-bengali", Phone(360, 724, language = "bn")) { it.says(TalkSentence.NeedsConnection) },
        talk("says-text-200", Phone(320, 640, textScale = 2f)) { it.says(TalkSentence.MicrophoneOff) },
    )

    private object NothingSaved : Pages {
        override val maxBytes = 131_072

        override suspend fun save(day: LocalDate, words: String, over: String) = Saved.NotWritten

        override suspend fun delete(day: LocalDate) = false
    }

    private object NoPages : EarlierPages {
        override val count = 0

        override fun page(at: Int): DayPage = throw IndexOutOfBoundsException(at)
    }

    private fun talk(name: String, phone: Phone, words: String = typed, lead: ComposeUiTest.(PlayedTalk) -> Unit): Picture {
        val talk = PlayedTalk()

        return Picture("talk", name, phone, layers = 1, lead = { lead(talk) }) { Tonight(talk, words) }
    }

    // Somebody has spoken for a while, louder and lower.
    private fun ComposeUiTest.hears(talk: PlayedTalk, words: String, unsettled: String = "") {
        talk.time = talk.time.coerceAtLeast(83_000UL)

        for (sound in 1..60) {
            val loudness = 15 + 80 * abs(sin(sound * 0.7) * sin(sound * 0.13))
            talk.listens(words, unsettled, loudness.toInt(), sound)
            waitForIdle()
        }
    }

    private fun ComposeUiTest.hold(rise: Float) {
        val key = onNodeWithContentDescription("Talk. Writes what you say on today’s page.")
        key.performTouchInput { down(center) }
        mainClock.advanceTimeBy(600)
        key.performTouchInput { moveBy(Offset(0f, -rise)) }
    }

    @Composable
    private fun Tonight(talk: PlayedTalk, words: String) {
        val scope = rememberCoroutineScope()
        val tonight = DayPage(LocalDate.of(2026, 9, 26), words)
        val writing = remember { Writing(Tonight(tonight, offersHint = false, isFirstOpen = false, showsNote = false), NothingSaved, scope) }
        val deletion = remember { Deletion(NothingSaved, scope) }
        val lookingBack = remember { LookingBack(PlayedEchoes(), scope) }

        WindmillTheme(Palette.Journal) {
            JournalPage(writing, deletion, NoPages, lookingBack, checkNotNull(LocalActivity.current).window, talk = talk) {
                IconButton(R.drawable.book_2, "Journal", {})
            }
        }
    }

    @Test
    fun `Talk at the foot of tonight's page`() = Pictures(all).assertUnchanged("talk")
}
