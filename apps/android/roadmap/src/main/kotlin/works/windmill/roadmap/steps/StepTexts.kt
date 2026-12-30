package works.windmill.roadmap.steps

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import works.windmill.roadmap.R
import works.windmill.roadmap.kept.Emphasis
import works.windmill.roadmap.kept.NoteBlock
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.StepLink

// A long text at rest: its first lines, and the rest of them once a person asks.
@Composable
internal fun FoldedText(words: AnnotatedString, lines: Int?, onOpen: () -> Unit, modifier: Modifier = Modifier) {
    var isCut by remember(words, lines) { mutableStateOf(false) }

    Column(modifier) {
        Text(
            words,
            maxLines = lines ?: Int.MAX_VALUE,
            onTextLayout = { isCut = it.hasVisualOverflow },
            style = MaterialTheme.typography.bodyLarge,
        )
        if (isCut) {
            Text(
                stringResource(R.string.more),
                Modifier.clickable(role = Role.Button, onClick = onOpen).heightIn(min = 48.dp).wrapContentHeight(),
                color = MaterialTheme.colorScheme.primary,
                style = MaterialTheme.typography.labelLarge,
            )
        }
    }
}

// A note as it reads: paragraphs a blank line apart, and the items of a list each on a line of its own.
@Composable
internal fun noteWords(blocks: List<NoteBlock>, onLink: (String) -> Unit): AnnotatedString {
    val link = TextLinkStyles(SpanStyle(color = MaterialTheme.colorScheme.primary))

    return buildAnnotatedString {
        blocks.forEachIndexed { at, block ->
            if (at > 0) append("\n\n")
            block.lines.forEachIndexed { row, line ->
                if (row > 0) append("\n")
                if (block.isList) append("•\u00A0")
                for (run in line) {
                    val style = when (run.emphasis) {
                        Emphasis.Bold -> SpanStyle(fontWeight = FontWeight.Bold)
                        Emphasis.Italic -> SpanStyle(fontStyle = FontStyle.Italic)
                        null -> SpanStyle()
                    }
                    withStyle(style) {
                        val address = run.opens
                        if (address == null) append(run.text)
                        else withLink(LinkAnnotation.Clickable(address, link) { onLink(address) }) { append(run.text) }
                    }
                }
            }
        }
    }
}

// Opens an address in whatever the phone has for it. Where it has nothing, the room says so.
@Composable
internal fun addressOpener(work: RoadmapWork): (String) -> Unit {
    val opener = LocalUriHandler.current

    return { address ->
        try {
            opener.openUri(address)
        } catch (_: IllegalArgumentException) {
            work.refuse(Refusal.NothingOpens)
        }
    }
}

@Composable
internal fun linkOpener(work: RoadmapWork): (StepLink) -> Unit {
    val open = addressOpener(work)

    return { link -> link.opens?.let(open) }
}
