package works.windmill.coach.answer

import org.junit.Assert.assertEquals
import org.junit.Test

class AnswerNamesTest {
    private fun texts(block: AnswerBlock): List<AnswerText> = when (block) {
        is AnswerBlock.Paragraph -> listOf(block.text)
        is AnswerBlock.Heading -> listOf(block.text)
        is AnswerBlock.Item -> listOf(block.text)
        is AnswerBlock.Quote -> listOf(block.text)
        is AnswerBlock.Table -> block.head + block.rows.flatten()
        is AnswerBlock.Code, AnswerBlock.Divider -> emptyList()
    }

    // What leads somewhere in an answer, in the order in which it is read.
    private fun links(names: AnswerNames, answer: String): List<String> {
        val texts = AnswerBlocks(answer, growing = false).read().flatMap(::texts).map(names::marked)

        return texts.flatMap { text ->
            text.marks.mapNotNull { mark ->
                val said = text.words.substring(mark.start, mark.end)
                when (val style = mark.style) {
                    is MarkStyle.Name -> "$said -> ${style.leadsTo}"
                    is MarkStyle.Link -> "$said -> ${style.address}"
                    MarkStyle.Strong, MarkStyle.Emphasis, MarkStyle.Struck, MarkStyle.Code -> null
                }
            }
        }
    }

    // As the iPhone's StreamedAnswerTests ask, with the same names and the same answer.
    @Test
    fun `names that hold marks, begin alike, stand in one another or spell an accent the other way are found`() {
        val steps = listOf(
            "CI/CD pipeline", "M1: first page", "M1: second page", "T-2 floor", "Don't break the build", "Caf\u00E9 visit", "Sail",
            "Sail at night", "night watch", "Go",
        )
        val names = AnswerNames(steps.withIndex().associate { (at, name) -> name to "$at" })
        val answer = """
            ## M1: second page
            Go with **CI/CD pipeline**, then M1: first page. Don't break the build!

            - A Cafe${'\u0301'} visit, then Sail at night
            - [Sail at night watch](https://example.com), then Sail [at night](https://example.com)

            ```
            T-2 floor
            ```

            | Step | Next |
            | --- | --- |
            | `T-2 floor` | Sail, M1: third page |
        """.trimIndent()

        val expected = listOf(
            "M1: second page -> 2", "CI/CD pipeline -> 0", "M1: first page -> 1", "Don't break the build -> 4", "Caf\u00E9 visit -> 5",
            "Sail at night -> 7", "Sail at night watch -> https://example.com", "Sail -> 6", "at night -> https://example.com",
            "T-2 floor -> 3", "Sail -> 6",
        )
        assertEquals(expected, links(names, answer))
    }

    @Test
    fun `a name is found where it stands by itself, and in no word that only holds it`() {
        val steps = listOf("Run", "Run far", "C++", "-5 kg", "Don't break the build!", "Парус", "কাজ", "Cafe")
        val names = AnswerNames(steps.associateWith { "step" })
        val found = listOf(
            "Running, Rerun, ReRun and Run2" to emptyList(),
            "Run, then \"Run\", (Run) and Run" to listOf("Run", "Run", "Run", "Run"),
            "Run far, or Run farther" to listOf("Run far", "Run"),
            "Learn C++, not C++11" to listOf("C++"),
            "Take -5 kg. Don't break the build! Rest" to listOf("-5 kg", "Don't break the build!"),
            "Парусник, «Парус» и Парусом" to listOf("Парус"),
            "কাজের আগে কাজ।" to listOf("কাজ"),
            "A Cafe\u0301 is no Cafe" to listOf("Cafe"),
        )

        val expected = found.map { (answer, said) -> answer to said.map { "$it -> step" } }
        assertEquals(expected, found.map { (answer, _) -> answer to links(names, answer) })
    }
}
