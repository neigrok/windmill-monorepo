package works.windmill.coach

import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.v2.runAndroidComposeUiTest
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.coach.field.rememberPhotoSources
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class BroughtWordsTest {
    private val field = FieldFake()
    private val sent = mutableListOf<String>()

    private val store = object : TalkStore {
        override val questionBytes = 100

        override suspend fun delete(conversation: String) = false

        override suspend fun question(field: FieldKey) = this@BroughtWordsTest.field

        override suspend fun readAgain() = Unit
    }

    private val pages = object : TalkPages {
        override var talk by mutableStateOf(OpenTalk())
            private set

        override fun turn(change: OpenTalk.() -> OpenTalk) {
            talk = talk.change()
        }

        override fun show(conversation: String?) = turn { OpenTalk.opened(conversation) }

        override fun begun(field: FieldKey, conversation: String) = turn { begun(conversation) }
    }

    private object NoTalks : Talks<Nothing> {
        override val today: LocalDate = LocalDate.parse("2030-06-15")

        override suspend fun conversation(id: String) = null

        override suspend fun sentPicture(id: String) = SentPicture.Unread
    }

    @Before
    fun `the empty activity is known`() {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
    }

    @Test
    fun `words that are brought are sent once into an empty field, and stand above what a person has typed there`() =
        runAndroidComposeUiTest<ComponentActivity> {
            val work = TalkWork(store, CoroutineScope(Dispatchers.Main + SupervisorJob()))
            val calls = CoachCalls(
                onSend = { _, _ ->
                    sent += field.text
                    "big talk"
                },
            )
            val words = CoachWords(
                hint = "Ask",
                notRead = R.string.coach_did_not_answer,
                notAllHere = R.string.coach_did_not_answer,
                needsSignIn = R.string.coach_did_not_answer,
                needsConnection = R.string.coach_did_not_answer,
                stillReadable = R.string.coach_did_not_answer,
                readTwiceCountsOnce = R.string.coach_did_not_answer,
            )
            setContent {
                WindmillTheme(Palette.Gym) {
                    val photos = rememberPhotoSources(work::toQuestion)
                    val snacks = remember { SnackbarHostState() }
                    val place = TalkPlace(NoTalks, work, calls, pages, FieldKey(), words, photos, remember { PartsInSight() }, snacks) {}
                    CoachFoot(place, talk = null)
                }
            }

            pages.turn { copy(brought = BroughtWords("Big question?", areAsked = true)) }
            waitForIdle()
            assertEquals(listOf("Big question?"), sent)
            assertEquals(null, pages.talk.brought)

            onNode(hasSetTextAction()).assertTextEquals("Ask", "")
            runOnUiThread { work.toQuestion(FieldKey()) { putAbove("My own words") } }
            waitForIdle()
            pages.turn { copy(brought = BroughtWords("Small question?", areAsked = true)) }
            waitForIdle()
            onNode(hasSetTextAction()).assertIsFocused().assertTextEquals("Small question?\nMy own words")
            assertEquals(listOf("Big question?"), sent)
        }
}
