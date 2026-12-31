package works.windmill.coach.answer

import java.text.Normalizer

// Words of an answer without the marks they were written with, and what those marks say of them.
data class AnswerText(val words: String, val marks: List<Mark> = emptyList())

// The part of the words from `start` up to `end` wears `style`.
data class Mark(val style: MarkStyle, val start: Int, val end: Int)

sealed interface MarkStyle {
    data object Strong : MarkStyle

    data object Emphasis : MarkStyle

    data object Struck : MarkStyle

    data object Code : MarkStyle

    data class Link(val address: String) : MarkStyle

    // A name that the product knows, with what it leads to there.
    data class Name(val leadsTo: String) : MarkStyle
}

private const val MARKS = "*_~"
private const val ESCAPABLE = "\\`*_~[]()#+-.!|<>{}\"'"

private val WholeLink = Regex("""(!?)\[([^\]\n]*)]\(([^)\s]*)(?:\s+"[^"\n]*")?\)""")
private val HalfLink = Regex("""(!?)\[([^\]\n]*)]\([^)\n]*$""")
private val BareAddress = Regex("""https?://[^\s<>]+""", RegexOption.IGNORE_CASE)

// Reads the marks within a line or a paragraph. While its text is still `growing`, a mark that waits for its other half holds
// to the end, one with nothing after it is not shown, and neither is an address that has only begun. The words of a link
// hold no other.
internal class MarkedWords(private val text: String, private val growing: Boolean, private val isOfLink: Boolean = false) {
    private sealed interface Piece

    private class Plain(val words: AnswerText) : Piece

    // Some of one mark in a row. Those that are `left` over, with no other half, are plain words.
    private class Run(val mark: Char, val length: Int, val mayOpen: Boolean, val mayClose: Boolean) : Piece {
        var left = length
    }

    // What lies between the two, or after the first where the other half has not come.
    private class Span(val style: MarkStyle, val from: Run, val to: Run?)

    private val pieces = mutableListOf<Piece>()
    private val spans = mutableListOf<Span>()
    private val open = mutableListOf<Run>()

    fun read(): AnswerText {
        takeApart(if (growing) text.trimEnd() else text)
        pair()
        if (growing) holdOpenOnes()

        return joined()
    }

    private fun takeApart(line: String) {
        val plain = StringBuilder()
        var at = 0

        fun closePlain() {
            if (plain.isNotEmpty()) pieces += Plain(AnswerText(composed(plain.toString())))
            plain.clear()
        }

        while (at < line.length) {
            val sign = line[at]
            val run = line.runLength(at)
            val address = if (isOfLink) null else line.bareAddress(at)

            when {
                // One that may still grow leads nowhere yet, and none of its signs is a mark.
                address != null -> {
                    val mayGrow = growing && BareAddress.matchAt(line, at)?.range?.last == line.lastIndex
                    if (mayGrow) {
                        plain.append(address)
                    } else {
                        closePlain()
                        pieces += Plain(AnswerText(address, listOf(Mark(MarkStyle.Link(address), 0, address.length))))
                    }
                    at += address.length
                }

                sign == '\\' && ESCAPABLE.contains(line.getOrNull(at + 1) ?: ' ') -> {
                    plain.append(line[at + 1])
                    at += 2
                }

                sign == '`' -> {
                    val close = line.closingTicks(at + run, run)
                    if (close == null && !growing) {
                        plain.append(line, at, at + run)
                        at += run
                    } else {
                        closePlain()
                        code(line.substring(at + run, close ?: line.length))
                        at = close?.plus(run) ?: line.length
                    }
                }

                sign == '[' || sign == '!' -> {
                    val whole = WholeLink.matchAt(line, at)
                    val half = if (growing && whole == null) HalfLink.matchAt(line, at) else null
                    if (whole != null) {
                        closePlain()
                        link(whole)
                        at = whole.range.last + 1
                    } else if (half != null) {
                        closePlain()
                        val (image, label) = half.destructured
                        if (image.isEmpty()) pieces += Plain(MarkedWords(label, growing = false, isOfLink = true).read())
                        at = line.length
                    } else {
                        plain.append(sign)
                        at += 1
                    }
                }

                // One `~` is a tilde, as in *~5 kg*.
                sign in MARKS && (sign != '~' || run == 2) -> {
                    closePlain()
                    pieces += line.run(at, run)
                    at += run
                }

                else -> {
                    plain.append(line, at, at + run)
                    at += run
                }
            }
        }
        closePlain()
    }

    private fun code(inside: String) {
        val isPadded = inside.length > 2 && inside.startsWith(' ') && inside.endsWith(' ') && inside.isNotBlank()
        val words = composed(if (isPadded) inside.substring(1, inside.length - 1) else inside)
        if (words.isNotEmpty()) pieces += Plain(AnswerText(words, listOf(Mark(MarkStyle.Code, 0, words.length))))
    }

    // A picture shows the words it has in its place. Only what a browser opens is a link.
    private fun link(match: MatchResult) {
        val (image, label, address) = match.destructured
        val inside = MarkedWords(label, growing = false, isOfLink = true).read()
        val leads = image.isEmpty() && (address.startsWith("https://", true) || address.startsWith("http://", true))

        val marks = if (leads) inside.marks + Mark(MarkStyle.Link(address), 0, inside.words.length) else inside.marks
        pieces += Plain(inside.copy(marks = marks))
    }

    private fun String.run(at: Int, length: Int): Run {
        val mark = this[at]
        val before = getOrNull(at - 1)
        val after = getOrNull(at + length)
        val afterSpace = before == null || before.isWhitespace()
        val beforeSpace = after == null || after.isWhitespace()
        val isInWord = mark == '_' && before?.isLetterOrDigit() == true && after?.isLetterOrDigit() == true

        // What a mark after a space opens at the very end is still to come.
        val opensLater = growing && after == null && afterSpace
        return Run(mark, length, mayOpen = (!beforeSpace || opensLater) && !isInWord, mayClose = !afterSpace && !isInWord)
    }

    // Each that may close takes the nearest open one of its kind, and what lies between them opens nothing.
    private fun pair() {
        for (run in pieces.filterIsInstance<Run>()) {
            while (run.mayClose && run.left > 0) {
                val at = open.indexOfLast { it.mark == run.mark && it.pairsWith(run) }
                if (at < 0) break

                val opener = open[at]
                open.subList(at + 1, open.size).clear()

                // Its second half has not come yet.
                if (growing && run === pieces.last() && run.left < minOf(opener.left, 2)) {
                    run.left = 0
                    break
                }

                val count = minOf(opener.left, run.left, 2)
                spans += Span(style(run.mark, count), opener, run)
                opener.left -= count
                run.left -= count
                if (opener.left == 0) open.removeAt(at)
            }
            if (run.mayOpen && run.left > 0) open += run
        }
    }

    // As Markdown has it, so that the star within **a*b** does not end the bold.
    private fun Run.pairsWith(closer: Run): Boolean {
        val isEither = mayClose || closer.mayOpen
        val divides = (length + closer.length) % 3 != 0 || length % 3 == 0 && closer.length % 3 == 0

        return !isEither || divides
    }

    private fun style(mark: Char, count: Int): MarkStyle = when {
        mark == '~' -> MarkStyle.Struck
        count == 2 -> MarkStyle.Strong
        else -> MarkStyle.Emphasis
    }

    private fun holdOpenOnes() {
        for (run in open) {
            while (run.left > 0) {
                val count = minOf(run.left, 2)
                spans += Span(style(run.mark, count), run, null)
                run.left -= count
            }
        }
    }

    private fun joined(): AnswerText {
        val words = StringBuilder()
        val marks = mutableListOf<Mark>()
        val begins = mutableMapOf<Run, Int>()
        val ends = mutableMapOf<Run, Int>()

        for (piece in pieces) {
            when (piece) {
                is Plain -> {
                    piece.words.marks.mapTo(marks) { it.copy(start = it.start + words.length, end = it.end + words.length) }
                    words.append(piece.words.words)
                }
                is Run -> {
                    ends[piece] = words.length
                    repeat(piece.left) { words.append(piece.mark) }
                    begins[piece] = words.length
                }
            }
        }

        val shown = if (growing) words.trimEnd().length else words.length
        spans.mapTo(marks) { Mark(it.style, begins.getValue(it.from), it.to?.let(ends::getValue) ?: shown) }

        return AnswerText(
            words.substring(0, shown),
            marks.map { it.copy(end = minOf(it.end, shown)) }.filter { it.start < it.end }.sortedBy(Mark::start),
        )
    }
}

// A letter with its accent can be written as one sign or as two, and a name is found in either.
internal fun composed(words: String): String = Normalizer.normalize(words, Normalizer.Form.NFC)

// An address that stands there as it is. The signs after it that end a sentence, or close what it stands in, are not its own.
private fun String.bareAddress(at: Int): String? {
    if (getOrNull(at - 1)?.isLetterOrDigit() == true) return null

    var address = BareAddress.matchAt(this, at)?.value ?: return null
    while (address.last() in ".,!?:*_~'\"" || address.last() == ')' && address.count { it == ')' } > address.count { it == '(' }) {
        address = address.dropLast(1)
    }
    return address.takeIf(BareAddress::matches)
}

// How many of the same sign stand from there on.
private fun String.runLength(from: Int): Int {
    var end = from + 1
    while (end < length && this[end] == this[from]) end += 1

    return end - from
}

private fun String.closingTicks(from: Int, count: Int): Int? {
    var at = indexOf('`', from)
    while (at >= 0) {
        val run = runLength(at)
        if (run == count) return at
        at = indexOf('`', at + run)
    }
    return null
}
