package works.windmill.coach

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import java.time.LocalDate
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.coach.answer.AnswerLinks
import works.windmill.design.over.ReportDialog
import works.windmill.design.over.ReportTrouble
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.design.words.rememberDates
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

// What a room with Coach shows only where something went wrong or is missing, by itself.
@RunWith(RobolectricTestRunner::class)
class TalkPicturesTest {
    private val day = Phone(412, 915)
    private val night = Phone(412, 915, night = true)
    private val german = Phone(360, 800, language = "de")
    private val largeText = Phone(412, 915, textScale = 2f)
    private val germanLargeText = Phone(360, 800, language = "de", textScale = 2f)

    private val all = listOf(
        alone("needs-account", day) { NeedsAccount() },
        alone("report", day) {
            Report(TextFieldState())
        },
        alone("report-text-200", largeText) {
            Report(TextFieldState("It adds up wrong."), ReportTrouble.NoConnection)
        },
        alone("report-sending", night) {
            Report(TextFieldState("It adds up wrong."), ReportTrouble.NoConnection, isSending = true)
        },
        alone("report-not-sent", german) {
            Report(TextFieldState("Das stimmt nicht."), ReportTrouble.NotTaken)
        },
        alone("report-german-text-200", germanLargeText) {
            val words = remember { TextFieldState("Das stimmt nicht. ".repeat(130)) }
            Report(words)
        },
    )
    private val pictures = Pictures(all)

    private fun alone(name: String, phone: Phone, content: @Composable () -> Unit) =
        Picture("talk", name, phone, layers = 1) {
            WindmillTheme(Palette.Gym) {
                Surface(Modifier.fillMaxSize()) { Box(Modifier.systemBarsPadding()) { content() } }
            }
        }

    @Composable
    private fun Report(words: TextFieldState, trouble: ReportTrouble? = null, isSending: Boolean = false) = ReportDialog(
        stringResource(R.string.report_this_answer),
        stringResource(R.string.what_a_report_holds),
        words,
        mostLetters = 2_000,
        trouble,
        isSending,
        onSend = {},
        onNo = {},
    )

    @Composable
    private fun NeedsAccount() {
        val again = question("q2", "And after that?", "2030-06-15T10:10:00")
        val late = answered<Nothing>("late", "Your account has more.", "2030-06-15T10:10:10", needsAccount = true)
        val talk = TalkFake("Big talk", listOf(again, late))

        TranscriptList(
            talk,
            remember { checkNotNull(Transcript().items(talk, talk.count, selecting = null, canSignIn = true)) },
            beginsAt = null,
            selecting = null,
            NoTalks,
            rememberDates(NoTalks.today),
            rememberLazyListState(),
            TranscriptActs({}, remember { AnswerLinks(names = null, {}, {}) }, {}, {}, {}, {}, onSignIn = {}),
        ) {}
    }

    private object NoTalks : Talks<Nothing> {
        override val today: LocalDate = LocalDate.parse("2030-06-15")

        override suspend fun conversation(id: String) = null

        override suspend fun sentPicture(id: String) = SentPicture.Unread
    }

    @Test
    fun `an account that has more, and a report`() = pictures.assertUnchanged("talk")

    @Test
    fun `no picture is missing, and none is of nothing`() = pictures.assertComplete(heaviest = 200_000)
}
