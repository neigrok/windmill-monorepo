package works.windmill.gym.coach.notes

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.AccessibilityAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.gym.coach.CoachRig
import works.windmill.gym.coach.note
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class NotesPicturesTest {
    private val night = Phone(412, 915, night = true)
    private val day = Phone(412, 915)
    private val german = Phone(360, 800, language = "de")
    private val bengali = Phone(360, 800, language = "bn", night = true)
    private val largeText = Phone(412, 915, textScale = 2f)
    private val wide = Phone(840, 900)

    private val some = listOf("Big goal\nA heavier squat by summer.", "Sore knee\nNo deep lunges.", "Short nights")
    private val knee = hasText("Sore knee")

    internal val all = listOf(
        notes("night", night),
        notes("day", day),
        notes("german", german),
        notes("bengali", bengali),
        notes("text-200", largeText),
        notes("wide", wide),
        notes("none", day, emptyList()),
        notes("ten", night, List(10) { "Note ${it + 1}\nSomething small." }),
        notes("dragged", day, sameEverywhere = false) {
            onNode(knee).performTouchInput {
                down(Offset(right - 20f, centerY))
                repeat(10) { moveBy(Offset(0f, 5f)) }
            }
        },
        notes("menu", day, sameEverywhere = false) { act(knee, SemanticsActions.OnLongClick) },
        notes("question", night, sameEverywhere = false) {
            act(knee, SemanticsActions.OnLongClick)
            act(hasText("Delete note"))
        },

        notes("open-night", night) { act(knee) },
        notes("open-german", german) { act(knee) },
        notes("open-text-200", largeText) { act(knee) },
        notes("open-near-the-end", day) {
            act(knee)
            type("Sore knee\n" + "small ".repeat(14))
        },
        notes("open-too-long", day) {
            act(knee)
            type("Sore knee\n" + "small ".repeat(20))
        },
        notes("open-new", day, emptyList()) { act(hasText("What I am training for")) },
        notes("open-discard", night, sameEverywhere = false) {
            act(knee)
            type("Good knee")
            act(hasContentDescription("Close"))
        },
    )
    private val pictures = Pictures(all)

    private fun notes(
        name: String,
        phone: Phone,
        texts: List<String> = some,
        sameEverywhere: Boolean = true,
        lead: ComposeUiTest.() -> Unit = {},
    ): Picture {
        val rig = CoachRig(emptyList())
        rig.talks.write(texts.mapIndexed { at, text -> note("n$at", text) })

        val open: ComposeUiTest.() -> Unit = {
            act(hasText("Coach"))
            act(hasContentDescription("Notes") or hasContentDescription("Notizen") or hasContentDescription("নোট"))
            lead()
        }
        return Picture("notes", name, phone, sameEverywhere = sameEverywhere, lead = open) { rig.Room() }
    }

    private fun ComposeUiTest.act(
        on: SemanticsMatcher,
        action: SemanticsPropertyKey<AccessibilityAction<() -> Boolean>> = SemanticsActions.OnClick,
    ) {
        onAllNodes(on and SemanticsMatcher.keyIsDefined(action)).onLast().performSemanticsAction(action)
        waitForIdle()
    }

    private fun ComposeUiTest.type(words: String) {
        onNode(hasSetTextAction()).performTextReplacement(words)
        waitForIdle()
    }

    @Test
    fun `the notes and the page of one`() = pictures.assertUnchanged("notes")
}
