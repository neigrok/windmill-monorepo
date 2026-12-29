package works.windmill.gym.coach.answer

// A last word this long is shown while it still comes.
private const val LONG_WORD = 24

// One answer, read again each time that more of it has come. What nothing below can change any more is read once.
class GrowingAnswer {
    private var shown = ""
    private var settled = ""
    private var settledBlocks = emptyList<AnswerBlock>()

    fun blocks(text: String, growing: Boolean): List<AnswerBlock> {
        val before = shown
        val words = if (growing) wholeWords(text) else text
        // The full stop in 82.5 looked like the end of a word, which is no reason to take back the 82 that was in sight.
        shown = if (growing && words.length < before.length && text.startsWith(before)) before else words

        if (!shown.startsWith(settled)) {
            settled = ""
            settledBlocks = emptyList()
        }

        val rest = shown.substring(settled.length)
        val boundary = lastBoundary(rest) ?: return settledBlocks + AnswerBlocks(rest, growing).read()

        settledBlocks = settledBlocks + AnswerBlocks(rest.substring(0, boundary), growing = false).read()
        settled += rest.substring(0, boundary)
        return settledBlocks + AnswerBlocks(rest.substring(boundary), growing).read()
    }
}

// Without a last word that is still coming, which may not fit the line it began on, and without a bracket that may begin a
// link. A link is shown once its label is whole.
internal fun wholeWords(text: String): String {
    val word = text.takeLastWhile { !it.isWhitespace() }
    val last = word.lastOrNull() ?: return text
    val mayGoOn = last.isLetterOrDigit() || last == '['

    return if (mayGoOn && word.length < LONG_WORD && "](" !in word) text.dropLast(word.length) else text
}

// Where the last block begins that nothing above it can change: a line without an indent after an empty one, and in no code.
private fun lastBoundary(text: String): Int? {
    var boundary: Int? = null
    var isInCode = false
    var isAfterEmpty = false
    var start = 0

    for (line in text.split('\n')) {
        val begins = line.firstOrNull()?.isWhitespace() == false
        if (isAfterEmpty && !isInCode && begins && start > 0) boundary = start
        if (line.trim().startsWith("```")) isInCode = !isInCode

        isAfterEmpty = line.isBlank()
        start += line.length + 1
    }
    return boundary
}

// From which sign on a block shows words that the one before it in this place did not, or none where it shows no more.
internal fun firstArrived(before: AnswerBlock?, now: AnswerBlock): Int? {
    val shown = if (before != null && before::class == now::class) before.words.length else 0

    return shown.takeIf { it < now.words.length }
}

internal val AnswerBlock.words: String
    get() = when (this) {
        is AnswerBlock.Paragraph -> text.words
        is AnswerBlock.Heading -> text.words
        is AnswerBlock.Item -> text.words
        is AnswerBlock.Quote -> text.words
        is AnswerBlock.Code -> text
        is AnswerBlock.Table -> (listOf(head) + rows).joinToString("\n") { row -> row.joinToString("\t", transform = AnswerText::words) }
        AnswerBlock.Divider -> ""
    }
