package works.windmill.roadmap.coach.proposal

import androidx.compose.runtime.Composable
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.runComposeUiTest
import java.io.File
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import works.windmill.coach.R as OfCoach
import works.windmill.roadmap.R
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.StepLink

@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class ProposalWordsTest {
    private fun JSONObject.text(name: String): String? = if (isNull(name)) null else getString(name)

    private fun JSONObject.within(name: String): JSONObject? = optJSONObject(name)

    private fun JSONObject.list(name: String): List<JSONObject> = getJSONArray(name).run { List(length()) { getJSONObject(it) } }

    private fun named(step: JSONObject) = NamedStep(step.text("label"), step.getBoolean("added"))

    // As the library tells them apart, by the same fields.
    private fun headline(row: JSONObject): Headline {
        val isAdded = row.getBoolean("added")
        val from = row.text("renamed")
        if (row.getString("subject") == "kind") {
            return if (isAdded) Headline.AddsKind else from?.let(Headline::RenamesKind) ?: Headline.RecolorsKind
        }

        val parts = row.list("parts")
        val merged = row.list("merged")
        val requires = row.list("requires")
        val drops = row.list("drops")

        return when {
            isAdded -> Headline.Adds
            parts.isNotEmpty() -> Headline.Splits(parts.size)
            row.getBoolean("removed") -> Headline.Removes
            merged.isNotEmpty() -> Headline.TakesIn(merged.first().text("label"))
            requires.size == 1 -> Headline.Follows(named(requires.single()))
            requires.size > 1 -> Headline.FollowsSeveral(requires.size)
            drops.size == 1 -> Headline.Leaves(drops.single().text("label"))
            drops.size > 1 -> Headline.LeavesSeveral(drops.size)
            from != null -> Headline.Renames(from)
            row.within("described") != null -> Headline.Describes
            row.getBoolean("linksChanged") -> Headline.ChangesLinks
            row.within("kind") != null -> Headline.Moves(row.getJSONObject("kind").text("label"))
            row.text("status") == "complete" -> Headline.MarksDone
            else -> Headline.MarksNotDone
        }
    }

    private fun details(row: JSONObject) = ProposedDetails(
        ProposedChange(row.text("label"), headline(row)),
        row.getString("id"),
        row.getBoolean("removed"),
        was = row.text("renamed"),
        described = row.within("described")?.let { Rewritten(it.getString("from"), it.getString("to")) },
        hasNewLinks = row.getBoolean("linksChanged"),
        kind = row.within("kind")?.text("label"),
        requires = row.list("requires").map(::named),
        drops = row.list("drops").map(::named),
        isMarkedDone = row.text("status")?.let { it == "complete" },
        merged = row.list("merged").map { GoneStep(it.text("label")) },
        parts = row.list("parts").map(::named),
        isRecoloured = !row.isNull("hue"),
        cost = row.within("cost")?.let { cost ->
            val followers = cost.list("followers").map { step ->
                Follower(step.text("label"), step.list("follows").map { it.text("label") })
            }
            RemovalCost(cost.getBoolean("done"), followers)
        },
        unlocks = if (row.isNull("unlocks")) null else row.getInt("unlocks"),
    )

    // What stands in the card and in the review, in the order of the cases' own fields.
    @Composable
    private fun said(input: JSONObject): List<String?> {
        input.within("row")?.let { row ->
            val details = details(row)
            val after = input.getJSONObject("after").run { Counts(getInt("done"), getInt("total")) }
            val facts = details.facts(isRecord = false).map { "${it.label}: ${it.value.orEmpty()}" }

            return listOf(details.change.line(), details.change.headline.words(isRecord = false)) + facts + details.price(after)
        }

        val standing = when (input.text("outcome").takeIf { input.has("outcome") }) {
            "applied" -> ProposalStanding.Applied
            "rejected" -> ProposalStanding.Rejected
            "stale" -> ProposalStanding.Outdated
            "replaced" -> ProposalStanding.Replaced
            "undone" -> ProposalStanding.Undone
            else -> null
        }
        val refusal = when (input.optString("refused")) {
            "roadmap-unavailable" -> ProposalRefusal.RoadmapArriving
            "gone" -> ProposalRefusal.RoadmapGone
            else -> null
        }

        return listOf(
            when {
                standing != null -> standing.words()
                refusal != null -> refusal.words()
                input.has("count") -> counted(OfCoach.plurals.suggested_changes, input.getInt("count"))
                input.has("more") -> counted(R.plurals.and_others, input.getInt("more"))
                else -> {
                    val deleted = input.list("deleted").map { it.text("label") }
                    Proposal("big", ProposalStanding.Outdated, changes = emptyList(), deleted = deleted).reason()
                }
            },
        )
    }

    private fun expected(expect: JSONObject): List<String?> {
        val line = expect.getString("line")
        if (!expect.has("subtitle")) return listOf(line)

        val details = expect.list("details").map { "${it.getString("label")}: ${it.getString("value")}" }
        return listOf(line, expect.getString("subtitle")) + details + expect.text("footer")
    }

    @Test
    fun `a card and a review read as they do on the iPhone`() = runComposeUiTest {
        // On this phone a delete is final at once, so what holds an apply up is a change that is not written yet; and a record's
        // title says itself that its changes are applied.
        val otherwise = setOf("an Apply refused: roadmap-not-ready", "the band once 1 applied", "the band once 3 applied")
        val cases = JSONArray(File("../../../packages/api-contract/roadmap/coach/changes.json").readText())
            .run { List(length()) { getJSONObject(it) } }
            .filter { it.getString("name") !in otherwise }

        lateinit var read: List<List<String?>>
        setContent { read = cases.map { said(it.getJSONObject("input")) } }
        waitForIdle()

        assertEquals(34, cases.size)
        val names = cases.map { it.getString("name") }
        assertEquals(names.zip(cases.map { expected(it.getJSONObject("expect")) }), names.zip(read))
    }

    @Test
    fun `a record says what was done, and has the words that stand nowhere else any more`() = runComposeUiTest {
        val ownLink = StepLink("https://example.com/list", "Checklist", "example.com", opens = null)
        val sharedLink = StepLink("https://example.com/knots", "", "example.com", opens = null)
        val removed = ProposedDetails(
            ProposedChange("Big task", Headline.Removes),
            "big",
            isRemoved = true,
            cost = RemovalCost(isDone = true, listOf(Follower("Last task", listOf("Small task", null)))),
            before = WordsBefore("Take all day", "Ask the neighbour", listOf("Buy nails", "Buy wood"), listOf(sharedLink), listOf(ownLink)),
        )
        val rewritten = ProposedDetails(
            ProposedChange("Small task", Headline.Describes),
            "small",
            described = Rewritten("All day", "Half a day"),
            hasNewLinks = true,
            drops = listOf(NamedStep("Big task")),
            merged = listOf(GoneStep("Tiny task", WordsBefore(note = "Bring a lamp"))),
            before = WordsBefore(sharedLinks = listOf(sharedLink)),
        )

        lateinit var passages: List<List<String>>
        lateinit var facts: List<List<Fact>>
        lateinit var prices: List<String?>
        setContent {
            val changes = listOf(removed, rewritten)
            passages = changes.map { change -> change.passages().map { "${it.label}: ${it.text}${if (it.isEarlier) "" else " (now)"}" } }
            facts = changes.map { it.facts(isRecord = true) }
            prices = changes.map { it.price(Counts(done = 1, total = 4)) }
        }
        waitForIdle()

        val before = listOf(
            "Description: Take all day",
            "Note: Ask the neighbour",
            "Subtasks: Buy nails\nBuy wood",
            "Links: https://example.com/knots\nChecklist\nhttps://example.com/list",
        )
        val changed = listOf(
            "Before: All day",
            "Now: Half a day (now)",
            "Links · Before: https://example.com/knots",
            "Tiny task · Note: Bring a lamp",
        )
        assertEquals(listOf(before, changed), passages)

        val factsOfRemoved = listOf(Fact("Progress", "Your Done mark goes"), Fact("Last task", "Follows Small task and Untitled step"))
        val factsOfRewritten = listOf(Fact("Removed", "Link from Big task"), Fact("Links changed"), Fact("Takes in", "Tiny task"))
        assertEquals(listOf(factsOfRemoved, factsOfRewritten), facts)
        assertEquals(
            listOf(
                "The roadmap would read 1 of 4 done. Its note, 2 subtasks, and 1 link go with it.",
                "Removing this link loses no progress. Not kept: Tiny task’s note.",
            ),
            prices,
        )
    }
}
