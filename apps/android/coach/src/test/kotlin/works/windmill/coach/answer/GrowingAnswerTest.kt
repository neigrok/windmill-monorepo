package works.windmill.coach.answer

import org.junit.Assert.assertEquals
import org.junit.Test

// The first seven answer what the iPhone's StreamedAnswerTests ask, with the same texts.
class GrowingAnswerTest {
    private fun lines(blocks: List<AnswerBlock>) = blocks.map { block ->
        when (block) {
            is AnswerBlock.Paragraph -> "p ${block.text.words}"
            is AnswerBlock.Heading -> "h${block.level} ${block.text.words}"
            is AnswerBlock.Item -> "${block.level}${block.marker} ${block.text.words}"
            is AnswerBlock.Quote -> "> ${block.text.words}"
            is AnswerBlock.Code -> "code ${block.text}"
            is AnswerBlock.Table -> "table " + (listOf(block.head) + block.rows).joinToString(";") { it.joinToString(",", transform = AnswerText::words) }
            AnswerBlock.Divider -> "---"
        }
    }

    private fun read(text: String, growing: Boolean) = lines(GrowingAnswer().blocks(text, growing))

    private fun marked(text: String, growing: Boolean = false): String {
        val block = AnswerBlocks(text, growing).read().single() as AnswerBlock.Paragraph

        return block.text.marks.joinToString { mark ->
            val style = when (val style = mark.style) {
                MarkStyle.Strong -> "strong"
                MarkStyle.Emphasis -> "emphasis"
                MarkStyle.Struck -> "struck"
                MarkStyle.Code -> "code"
                is MarkStyle.Link -> style.address
                is MarkStyle.Name -> style.leadsTo
            }
            "$style ${block.text.words.substring(mark.start, mark.end)}"
        }
    }

    @Test
    fun `an answer reads into its blocks`() {
        val text = """
            ## Big plan
            Start **light**.
            Then add.

            1. First step
               still the first
              - Small step
            2. Second step

            > A quiet word

            | Day | Load |
            | --- | ---: |
            | Mon | 60 \| 70 |

            ```swift
            let a = 1

            let b = 2
            ```
            ---
            #114 stays prose
        """.trimIndent()

        val expected = listOf(
            "h2 Big plan", "p Start light.\nThen add.", "01. First step\nstill the first", "1• Small step", "02. Second step",
            "> A quiet word", "table Day,Load;Mon,60 | 70", "code let a = 1\n\nlet b = 2", "---", "p #114 stays prose",
        )
        assertEquals(expected, read(text, growing = false))
    }

    @Test
    fun `an answer that came sign by sign ends as it reads whole`() {
        val text = "# Plan\n\nLift **heavy** and `rest`.\n\n- One\n\n- Two\n  - Deep\n\n```\na\n\nb\n```\n\n| A | B |\n|---|---|\n" +
            "| 1 | 2 |\n\nDone, [see](https://example.com)."
        val answer = GrowingAnswer()

        for (end in text.indices) answer.blocks(text.substring(0, end), growing = true)

        assertEquals(AnswerBlocks(text, growing = false).read(), answer.blocks(text, growing = false))
    }

    @Test
    fun `half written marks never show`() {
        val drawn = listOf(
            "**bol", "a **", "a *it", "`co", "a [the plan](https://exa", "**bold *both", "~5 kg", "2 * 3", "snake_case", "**done** and", "**a** `b",
        ).map { lines(AnswerBlocks(it, growing = true).read()).joinToString("") }

        val expected = listOf(
            "p bol", "p a", "p a it", "p co", "p a the plan", "p bold both", "p ~5 kg", "p 2 * 3", "p snake_case", "p done and", "p a b",
        )
        assertEquals(expected, drawn)
    }

    @Test
    fun `a line that cannot be told yet waits`() {
        val drawn = listOf(
            "Hi\n-", "Hi\n##", "Hi\n1.", "Hi\n``", "Hi\n***", "Hi\n~~", "Hi\n\n| Day | Load |", "Hi\n\n| Day | Load |\n",
            "Hi\n\n| Day | Load |\n| --", "Hi\n\n- **",
        ).map { lines(AnswerBlocks(it, growing = true).read()) }

        assertEquals(List(10) { listOf("p Hi") }, drawn)
    }

    @Test
    fun `what waited comes out once it is told or the answer ends`() {
        val told = listOf("Pick [ or ", "Pick [one or ", "Hi\n***\n", "Hi\n***now or ", "Hi\n~~ so ", "Hi\n| 1 |\nso ", "Hi\n| 1 |\n\n")
            .map { read(it, growing = true).joinToString(" / ") }
        val ended = listOf("Pick [", "Pick [one](https://exa", "Hi\n***", "Hi\n~~", "Hi\n| 1 |", "Hi\n| 1 |\n")
            .map { read(it, growing = false).joinToString(" / ") }

        val expected = listOf(
            "p Pick [ or", "p Pick [one or", "p Hi / ---", "p Hi\nnow or", "p Hi\n~~ so", "p Hi / p | 1 |\nso", "p Hi / p | 1 |",
        )
        assertEquals(expected, told)
        assertEquals(listOf("p Pick [", "p Pick [one](https://exa", "p Hi / ---", "p Hi\n~~", "p Hi / p | 1 |", "p Hi / p | 1 |"), ended)
    }

    @Test
    fun `only what has just arrived fades in`() {
        val one = AnswerBlock.Paragraph(AnswerText("One."))
        val two = AnswerBlock.Paragraph(AnswerText("One. Two."))
        val heading = AnswerBlock.Heading(2, AnswerText("One. Two. Three."))

        assertEquals(listOf(0, 4, null, null, 0), listOf(null to one, one to two, two to two, two to one, two to heading).map { firstArrived(it.first, it.second) })
    }

    @Test
    fun `a word that still arrives waits for its end`() {
        val shown = listOf("Lift hea", "Lift heavy ", "Lift heavy.", "Lift [", "Lift [one](ht", "https://example.com/a/long/address").map(::wholeWords)

        assertEquals(listOf("Lift ", "Lift heavy ", "Lift heavy.", "Lift ", "Lift [one](ht", "https://example.com/a/long/address"), shown)
    }

    @Test
    fun `what was in sight of a word stays while more of it comes`() {
        val answer = GrowingAnswer()
        val shown = listOf("Lift 82", "Lift 82.", "Lift 82.5", "Lift 82.5 kg").map { lines(answer.blocks(it, growing = true)).single() }

        assertEquals(listOf("p Lift", "p Lift 82.", "p Lift 82.", "p Lift 82.5"), shown)
    }

    // Whatever has come so far, no block that a reader has seen goes away again, and none is taken for another kind.
    @Test
    fun `blocks that are shown stay as more of a broken answer arrives`() {
        val broken = listOf(
            "Before\n\n| Day | Load |\n| --- | --- |\n| Mon | 60\n| Tue\n\nAfter",
            "Before\n\n| Day | Load\n| --- |\n| Mon |",
            "- One\n  - Two\n- **Three\n\n```\nnever closed\n\n- not an item",
            "1. One\n\n   more of it\n\n10. Ten\n\n> \n> said\n\n***\n___ \n\n#\n\n####### seven",
            "**a*b** _c [d](javascript:alert) ![e](https://example.com/f.png) \\* `g",
            "\n\n\u200B\n|\n||\n|-|\n`",
        )

        for (text in broken) {
            val answer = GrowingAnswer()
            var before = emptyList<AnswerBlock>()

            for (end in 0..text.length) {
                val now = answer.blocks(text.substring(0, end), growing = true)
                val kept = now.take(before.size).map { it::class }
                assertEquals(text.substring(0, end), before.map { it::class }, kept)
                before = now
            }
            assertEquals(AnswerBlocks(text, growing = false).read(), answer.blocks(text, growing = false))
        }
    }

    @Test
    fun `a table with too few cells or none at its end is a table still`() {
        val text = "| Day | Load |\n| --- | --- |\n| Mon |\n| Tue | 60 | 70 |\n| Wed | 6"

        assertEquals(listOf("table Day,Load;Mon;Tue,60,70;Wed,6"), read(text, growing = false))
        assertEquals(listOf("table Day,Load;Mon;Tue,60,70;Wed"), read(text, growing = true))
    }

    @Test
    fun `marks lie on the words they stand around`() {
        assertEquals("strong Rest:", marked("**Rest:** 2 min"))
        assertEquals("strong a, emphasis a", marked("***a***"))
        assertEquals("strong foobarbaz, emphasis bar", marked("**foo*bar*baz**"))
        assertEquals("struck old, code a * b", marked("~~old~~ `a * b`"))
        assertEquals("strong the plan, https://example.com the plan", marked("[**the plan**](https://example.com)"))
        assertEquals("", marked("2 * 3 * 4, \\*five\\*, snake_case_name"))
        assertEquals("strong bold", marked("**bold*", growing = true))
    }

    // An answer is no way to open whatever an app on the phone answers to.
    @Test
    fun `only an address of the web is a link`() {
        assertEquals("", marked("[a](intent:open) [b](file:///c) ![d](https://example.com/e.png)"))
        assertEquals("https://example.com a", marked("[a](https://example.com \"Title\")"))
    }

    // As a workout's link comes from its tool.
    @Test
    fun `an address that stands as it is leads there, with every sign of its own and none of the sentence's`() {
        val address = "https://example.com/#/s/a_b_c-1"
        val link = "$address $address"

        assertEquals(link, marked("Your link: $address."))
        assertEquals(link, marked("It is here ($address), for 30 days"))
        assertEquals("$link, strong $address", marked("**$address**"))
        assertEquals("https://example.com/a_(b) https://example.com/a_(b)", marked("https://example.com/a_(b)!"))
        assertEquals("https://example.com $address", marked("[$address](https://example.com)"))
        assertEquals("code $address", marked("`$address`"))
        assertEquals("", marked("nohttps://example.com, https:// and http://..."))
    }

    @Test
    fun `an address leads nowhere while more of it may come, and none of its signs is lost`() {
        val growing = listOf("Here: https://example.com/s/a_b", "Here: https://example.com/s/a_b_", "Here: https://example.com/s/a_b_c, for")
        val words = growing.map { (AnswerBlocks(it, growing = true).read().single() as AnswerBlock.Paragraph).text.words }

        assertEquals(growing, words)
        val address = "https://example.com/s/a_b_c"
        assertEquals(listOf("", "", "$address $address"), growing.map { marked(it, growing = true) })
    }
}
