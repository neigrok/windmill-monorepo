package works.windmill.coach.answer

// A piece of an answer that is drawn by itself, from the top down.
sealed interface AnswerBlock {
    data class Paragraph(val text: AnswerText) : AnswerBlock

    data class Heading(val level: Int, val text: AnswerText) : AnswerBlock

    // Its marker is a bullet, or its number. The outermost level is none.
    data class Item(val marker: String, val level: Int, val text: AnswerText) : AnswerBlock

    data class Quote(val text: AnswerText) : AnswerBlock

    data class Code(val text: String) : AnswerBlock

    // Its last row may still be on its way.
    data class Table(val head: List<AnswerText>, val rows: List<List<AnswerText>>, val isLastOpen: Boolean = false) : AnswerBlock

    data object Divider : AnswerBlock
}

private const val FENCE = "```"
private const val BULLET = "•"
private const val DEEPEST = 3
private const val TAB = 4

private val Bullets = listOf("- ", "* ", "$BULLET ")
private val Number = Regex("""(\d+)\. (.*)""", RegexOption.DOT_MATCHES_ALL)
private val HeadingLine = Regex("""(#{1,6})\s+(.*)""")
private val MarkerBegun = Regex("""#{1,6}|\*{1,3}|_{1,3}|`{1,2}|-{1,2}|~{1,2}|$BULLET|>|\d{1,3}\.?""")
private val TableMarks = Regex("[:-]*-[:-]*")

// Markdown as a model writes it. While an answer is `growing`, what cannot be told yet waits: the start of a marker, and a
// table's head until the line under it says that it is one.
internal class AnswerBlocks(text: String, private val growing: Boolean) {
    private val lines = text.replace("\r\n", "\n").split('\n').let { all ->
        if (growing && MarkerBegun.matches(all.last().trim())) all.dropLast(1) else all
    }
    private val blocks = mutableListOf<AnswerBlock>()
    private val indents = ArrayDeque<Int>()

    fun read(): List<AnswerBlock> {
        var at = 0
        while (at < lines.size) at = readFrom(at)

        return blocks
    }

    // Reads the block that begins there, and answers where the next one may.
    private fun readFrom(at: Int): Int {
        val line = lines[at].trim()
        val heading = HeadingLine.matchEntire(line)

        return when {
            line.isEmpty() -> at + 1
            line.startsWith(FENCE) -> code(at)
            line.isDivider -> {
                blocks += AnswerBlock.Divider
                at + 1
            }
            heading != null -> {
                val (hashes, words) = heading.destructured
                marked(words, isLast = at == lines.lastIndex)?.let { blocks += AnswerBlock.Heading(hashes.length, it) }
                at + 1
            }
            line.startsWith("|") -> table(at)
            line.startsWith(">") -> quote(at)
            else -> words(at)
        }
    }

    private fun code(at: Int): Int {
        val end = endOf(at + 1) { !it.startsWith(FENCE) }
        if (end > at + 1) blocks += AnswerBlock.Code(lines.subList(at + 1, end).joinToString("\n"))

        return end + 1
    }

    private fun table(at: Int): Int {
        val end = endOf(at) { it.startsWith("|") }
        val rows = lines.subList(at, end).map(::cells)
        val isLast = end == lines.size

        if (rows.size > 1 && rows[1].size == rows[0].size && rows[1].all(TableMarks::matches)) {
            val drawn = rows.filterIndexed { row, _ -> row != 1 }.mapIndexed { row, cells ->
                cells.mapIndexed { cell, words ->
                    val isGrowing = isLast && row == rows.size - 2 && cell == cells.lastIndex
                    marked(words, isGrowing) ?: AnswerText("")
                }
            }
            blocks += AnswerBlock.Table(drawn.first(), drawn.drop(1), isLastOpen = growing && isLast && drawn.size > 1)
            return end
        }

        val mayBecomeOne = isLast || rows.size == 1 && end == lines.lastIndex && lines[end].isEmpty()
        return if (growing && rows.size <= 2 && mayBecomeOne) lines.size else words(at)
    }

    private fun quote(at: Int): Int {
        val end = endOf(at) { it.startsWith(">") }
        val words = lines.subList(at, end).joinToString("\n") { it.trim().drop(1).trim() }
        marked(words, isLast = end == lines.size)?.let { blocks += AnswerBlock.Quote(it) }

        return end
    }

    // A paragraph or an item of a list runs to the line that begins another block.
    private fun words(at: Int): Int {
        val end = endOf(at + 1) { !it.beginsBlock }
        val isLast = end == lines.size
        val item = lines[at].trim().item

        if (item == null) {
            indents.clear()
            val words = (listOf(lines[at].trim()) + lines.subList(at + 1, end)).joinToString("\n")
            marked(words, isLast)?.let { blocks += AnswerBlock.Paragraph(it) }
            return end
        }

        val indent = lines[at].takeWhile { it == ' ' || it == '\t' }.sumOf { if (it == '\t') TAB else 1 }
        while (indents.isNotEmpty() && indents.last() > indent) indents.removeLast()
        if (indents.lastOrNull() != indent) indents.addLast(indent)

        val (marker, first) = item
        val words = (listOf(first) + lines.subList(at + 1, end).map(String::trim)).joinToString("\n")
        marked(words, isLast)?.let { blocks += AnswerBlock.Item(marker, minOf(indents.size - 1, DEEPEST), it) }

        return end
    }

    private inline fun endOf(from: Int, holds: (String) -> Boolean): Int {
        var end = from
        while (end < lines.size && holds(lines[end].trim())) end += 1

        return end
    }

    // None where nothing of it can be shown yet.
    private fun marked(words: String, isLast: Boolean): AnswerText? =
        MarkedWords(words, growing && isLast).read().takeIf { it.words.isNotBlank() }
}

private val String.beginsBlock: Boolean
    get() = isEmpty() || startsWith(FENCE) || startsWith(">") || startsWith("|") || HeadingLine.matches(this) || isDivider || item != null

// Three or more of the same sign, with spaces between them or not.
private val String.isDivider: Boolean
    get() {
        val signs = filterNot(Char::isWhitespace)
        return signs.length >= 3 && signs.first() in "-*_" && signs.all { it == signs.first() }
    }

private val String.item: Pair<String, String>?
    get() {
        val bullet = Bullets.find(::startsWith)
        if (bullet != null) return BULLET to drop(bullet.length)

        return Number.matchEntire(this)?.destructured?.let { (number, words) -> "$number." to words }
    }

// The cells of a row. A bar after a stroke stays in its cell.
private fun cells(row: String): List<String> {
    val cells = mutableListOf(StringBuilder())
    var isEscaped = false

    for (sign in row.trim().drop(1)) {
        val cell = cells.last()
        when {
            sign == '|' && isEscaped -> cell[cell.lastIndex] = sign
            sign == '|' -> cells += StringBuilder()
            else -> cell.append(sign)
        }
        isEscaped = sign == '\\' && !isEscaped
    }
    if (cells.size > 1 && cells.last().isBlank()) cells.removeAt(cells.lastIndex)

    return cells.map { it.trim().toString() }
}
