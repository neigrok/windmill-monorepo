package works.windmill.roadmap.coach

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.runComposeUiTest
import java.io.File
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class ReceiptTest {
    private fun JSONObject.texts(name: String): List<String> = optJSONArray(name)?.run { List(length()) { getString(it) } }.orEmpty()

    // The library tells these apart by the same fields.
    private fun change(record: JSONObject): Receipt.Change {
        val fields = record.texts("fields")
        val items = record.texts("items")
        val follows = record.texts("prerequisites")

        return when (val kind = record.getString("change")) {
            "completed" -> Receipt.Change.Completed
            "reset" -> Receipt.Change.Reset
            "created" -> Receipt.Change.Created(follows)
            "linked" -> Receipt.Change.Linked(follows.single())
            "drafted" -> Receipt.Change.Drafted(fields.map(::formRow))
            "changed" -> when {
                fields.isEmpty() -> Receipt.Change.AddedSubtasks(items)
                items.isNotEmpty() -> Receipt.Change.Several
                else -> when (fields.singleOrNull()) {
                    "label" -> Receipt.Change.Renamed
                    "description" -> Receipt.Change.Described
                    "links" -> Receipt.Change.Relinked
                    else -> Receipt.Change.Several
                }
            }
            else -> throw AssertionError("nothing is known of $kind")
        }
    }

    private fun formRow(field: String) = when (field) {
        "label" -> FormRow.Name
        "description" -> FormRow.Description
        "kind" -> FormRow.Kind
        "requires" -> FormRow.Requires
        "opens" -> FormRow.Opens
        "links" -> FormRow.Links
        else -> throw AssertionError("the form has no $field")
    }

    @Test
    fun `each receipt reads as it does on the iPhone`() = runComposeUiTest {
        val cases = JSONArray(File("../../../packages/api-contract/roadmap/coach/receipts.json").readText())
            .run { List(length()) { getJSONObject(it) } }
        val receipts = cases.map { case ->
            val input = case.getJSONObject("input")
            val record = input.getJSONObject("receipt")
            val step = record.getString("label").ifEmpty { null }
            Receipt(record.getString("treeId"), record.getString("nodeId"), step, change(record), isUndone = input.optString("fate") == "undone")
        }

        lateinit var lines: List<String>
        setContent { lines = receipts.map { it.words() } }
        waitForIdle()

        assertEquals(21, cases.size)
        assertEquals(cases.map { it.getString("name") to it.getJSONObject("expect").getString("line") }, cases.map { it.getString("name") }.zip(lines))
    }
}
