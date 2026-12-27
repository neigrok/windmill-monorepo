package works.windmill.journal

private const val REPLACEMENT = '\uFFFD'
private const val NUL = '\u0000'

// How long a text is once it is sent, mended.
internal fun utf8Bytes(text: String): Int {
    var bytes = 0
    var at = 0
    while (at < text.length) {
        val char = text[at]
        val paired = char.isHighSurrogate() && at + 1 < text.length && text[at + 1].isLowSurrogate()
        bytes += when {
            char == NUL -> 3
            char < '\u0080' -> 1
            char < '\u0800' -> 2
            paired -> 4
            else -> 3
        }
        at += if (paired) 2 else 1
    }

    return bytes
}

// Rust holds no half of a surrogate pair, which a text has where an emoji was cut or a keyboard is in the middle of one. No
// page holds U+0000, which a paste may bring.
internal fun wellFormed(text: String): String {
    val mended = StringBuilder(text)
    for (at in text.indices) {
        val whole = when {
            text[at].isHighSurrogate() -> at + 1 < text.length && text[at + 1].isLowSurrogate()
            text[at].isLowSurrogate() -> at > 0 && text[at - 1].isHighSurrogate()
            else -> text[at] != NUL
        }
        if (!whole) mended.setCharAt(at, REPLACEMENT)
    }

    return mended.toString()
}

// The one stretch in which two texts differ, so that what stands around it, and the caret in it, is left alone.
internal data class Difference(val start: Int, val end: Int, val words: String) {
    companion object {
        fun between(old: String, new: String): Difference? {
            if (old == new) return null

            var start = old.commonPrefixWith(new).length
            var same = old.substring(start).commonSuffixWith(new.substring(start)).length
            if (start > 0 && old[start - 1].isHighSurrogate()) start -= 1
            if (same > 0 && old[old.length - same].isLowSurrogate()) same -= 1

            return Difference(start, old.length - same, new.substring(start, new.length - same))
        }
    }
}
