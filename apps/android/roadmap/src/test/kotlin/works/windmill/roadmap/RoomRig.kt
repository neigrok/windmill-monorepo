@file:OptIn(ExperimentalTestApi::class)

package works.windmill.roadmap

import android.content.ClipData
import android.content.ClipboardManager
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.activity.ComponentDialog
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.AndroidComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import java.util.concurrent.TimeUnit.SECONDS
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowDialog

// What a person does in the room, in a test.
internal fun AndroidComposeUiTest<ComponentActivity>.tap(words: String) {
    onNode(hasText(words) and hasClickAction()).performClick()
    waitForIdle()
}

internal fun AndroidComposeUiTest<ComponentActivity>.tapSymbol(says: String) {
    onNodeWithContentDescription(says).performClick()
    waitForIdle()
}

internal fun AndroidComposeUiTest<ComponentActivity>.does(act: String, step: String) = does(act, hasText(step) and hasClickAction())

internal fun AndroidComposeUiTest<ComponentActivity>.does(act: String, row: SemanticsMatcher) {
    onNode(row).performCustomAccessibilityActionWithLabel(act)
    waitForIdle()
}

internal fun AndroidComposeUiTest<ComponentActivity>.type(words: String, field: String) {
    onNode(hasSetTextAction() and (hasContentDescription(field) or hasText(field))).performTextReplacement(words)
    waitForIdle()
}

internal fun copy(words: String) {
    val clipboard = RuntimeEnvironment.getApplication().getSystemService(ClipboardManager::class.java)
    clipboard.setPrimaryClip(ClipData.newPlainText(null, words))
}

internal fun AndroidComposeUiTest<ComponentActivity>.goBack() {
    runOnUiThread { activity!!.onBackPressedDispatcher.onBackPressed() }
    waitForIdle()
}

// What TalkBack says of each row that a finger can hold, from the top down. A field is held too, to choose among its words.
internal fun AndroidComposeUiTest<ComponentActivity>.rows(): List<String> =
    onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.OnLongClick) and !hasSetTextAction()).fetchSemanticsNodes()
        .sortedBy { it.boundsInRoot.top }
        .map { row ->
            val described = row.config.getOrNull(SemanticsProperties.ContentDescription)
            (described ?: row.config[SemanticsProperties.Text].map { it.text }).joinToString(" | ")
        }

// A folder's row, by what TalkBack says of it.
internal fun folder(says: String) = hasContentDescription(says) and hasClickAction()

internal fun AndroidComposeUiTest<ComponentActivity>.openFolder(says: String) {
    onNode(folder(says)).performSemanticsAction(SemanticsActions.OnClick)
    waitForIdle()
}

// A sheet is a window of its own, which hears Back itself.
internal fun AndroidComposeUiTest<ComponentActivity>.closeSheet() {
    runOnUiThread { (ShadowDialog.getShownDialogs().last { it.isShowing } as ComponentDialog).onBackPressedDispatcher.onBackPressed() }
    wait(seconds = 1)
}

internal fun AndroidComposeUiTest<ComponentActivity>.wait(seconds: Long) {
    shadowOf(Looper.getMainLooper()).idleFor(seconds, SECONDS)
    waitForIdle()
}
