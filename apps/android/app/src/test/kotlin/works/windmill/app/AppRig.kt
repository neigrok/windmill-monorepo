@file:OptIn(ExperimentalTestApi::class)

package works.windmill.app

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import works.windmill.pictures.waitUntilSo

// What a person does in the app, in a test. What is to be touched may still be on its way.
internal fun ComposeUiTest.tap(says: String) {
    val button = (hasText(says) or hasContentDescription(says)) and hasClickAction()
    waitUntilSo { onAllNodes(button).fetchSemanticsNodes().isNotEmpty() }
    onNode(button).performClick()
    waitForIdle()
}

internal fun ComposeUiTest.tapTopmost(words: String) {
    val named = onAllNodes(hasText(words) and hasClickAction())
    val topmost = named.fetchSemanticsNodes().withIndex().minBy { (_, node) -> node.boundsInRoot.top }
    named[topmost.index].performClick()
    waitForIdle()
}

// Into the one field there is.
internal fun ComposeUiTest.type(words: String) {
    waitUntilSo { onAllNodes(hasSetTextAction()).fetchSemanticsNodes().size == 1 }
    onNode(hasSetTextAction()).performTextReplacement(words)
    waitForIdle()
}

// The journal's page, which Android's own field writes. None until the journal is open.
internal fun Activity.pageField(): EditText? = editIn(window.decorView)

private fun editIn(view: View): EditText? = when (view) {
    is EditText -> view
    is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { editIn(view.getChildAt(it)) }
    else -> null
}

internal fun ComposeUiTest.shows(words: String) = onAllNodes(hasText(words)).fetchSemanticsNodes().isNotEmpty()
