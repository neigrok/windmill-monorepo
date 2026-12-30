package works.windmill.coach.answer

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration

// A shorter name is found in too many words.
private const val SHORTEST_NAME = 3

// The names that a product's answers may say, each with what it leads to.
class AnswerNames(names: Map<String, String>) {
    private class Known(val name: String, val leadsTo: String)

    // By their first signs, and of those the longest first.
    private val known: Map<String, List<Known>> = names
        .filterKeys { it.length >= SHORTEST_NAME }
        .map { (name, leadsTo) -> Known(name, leadsTo) }
        .sortedByDescending { it.name.length }
        .groupBy { it.name.take(SHORTEST_NAME) }

    // One walk over the words: at each place the longest name that stands there, clear of the links that the answer has itself.
    fun marked(text: AnswerText): AnswerText {
        if (known.isEmpty()) return text

        val taken = text.marks.filter { it.style is MarkStyle.Link }
        val found = mutableListOf<Mark>()
        var at = 0

        while (at + SHORTEST_NAME <= text.words.length) {
            val named = known[text.words.substring(at, at + SHORTEST_NAME)].orEmpty().find { known ->
                val end = at + known.name.length
                text.words.startsWith(known.name, at) && taken.none { it.start < end && at < it.end }
            }

            if (named != null) found += Mark(MarkStyle.Name(named.leadsTo), at, at + named.name.length)
            at += named?.name?.length ?: 1
        }
        return if (found.isEmpty()) text else text.copy(marks = (text.marks + found).sortedBy(Mark::start))
    }
}

// Where the words of an answer lead: an address out of the app, and a name to what goes by it.
internal class AnswerLinks(private val names: AnswerNames?, private val onAddress: (String) -> Unit, private val onName: (String) -> Unit) {
    fun annotated(text: AnswerText, accent: Color): AnnotatedString {
        val marked = names?.marked(text) ?: text
        val built = AnnotatedString.Builder(marked.words)
        val look = TextLinkStyles(SpanStyle(color = accent, textDecoration = TextDecoration.Underline))

        for (mark in marked.marks) {
            when (val style = mark.style) {
                MarkStyle.Strong -> built.addStyle(SpanStyle(fontWeight = FontWeight.Bold), mark.start, mark.end)
                MarkStyle.Emphasis -> built.addStyle(SpanStyle(fontStyle = FontStyle.Italic), mark.start, mark.end)
                MarkStyle.Struck -> built.addStyle(SpanStyle(textDecoration = TextDecoration.LineThrough), mark.start, mark.end)
                MarkStyle.Code -> built.addStyle(SpanStyle(fontFamily = FontFamily.Monospace), mark.start, mark.end)
                is MarkStyle.Link -> built.addLink(LinkAnnotation.Url(style.address, look) { onAddress(style.address) }, mark.start, mark.end)
                is MarkStyle.Name -> built.addLink(LinkAnnotation.Clickable(style.leadsTo, look) { onName(style.leadsTo) }, mark.start, mark.end)
            }
        }
        return built.toAnnotatedString()
    }
}
