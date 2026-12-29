package works.windmill.gym.coach.field

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.fade
import works.windmill.design.theme.Space
import works.windmill.gym.R

private enum class Ability(@param:StringRes val term: Int, @param:StringRes val line: Int) {
    Build(R.string.term_build, R.string.coach_builds),
    Goals(R.string.term_goals, R.string.coach_plans),
    Notes(R.string.term_notes, R.string.coach_remembers),
    Changes(R.string.term_changes, R.string.coach_suggests),
}

// Coach's first words, which no model wrote: who it is and what it can do.
@Composable
internal fun Greeting() {
    val ink = MaterialTheme.colorScheme.onSurface
    val style = MaterialTheme.typography.bodyLarge
    val scroll = rememberScrollState()

    Column(
        Modifier
            .fillMaxWidth()
            .fade(scroll)
            .verticalScroll(scroll)
            .padding(horizontal = Space.side, vertical = Space.close),
        Arrangement.spacedBy(Space.line),
    ) {
        Text(stringResource(R.string.coach_hello), color = ink, style = style)
        for (ability in Ability.entries) Text(ability.words(), color = ink, style = style)
    }
}

// Its term stands out, wherever the language puts it.
@Composable
private fun Ability.words(): AnnotatedString {
    val name = stringResource(term)
    val words = stringResource(line, name)
    val at = words.indexOf(name)

    return buildAnnotatedString {
        append(words)
        addStyle(SpanStyle(fontWeight = FontWeight.SemiBold), at, at + name.length)
    }
}

// How one begins, right over the field. They stand under one another where the words are long.
@Composable
internal fun FirstSteps(onScreenshot: () -> Unit, onBuild: (() -> Unit)?) {
    FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(Space.close), Arrangement.spacedBy(Space.close)) {
        FirstStep(R.string.add_screenshot, Design.drawable.add_photo_alternate, onScreenshot)
        onBuild?.let { FirstStep(R.string.build_my_own, Design.drawable.add, it) }
    }
}

@Composable
private fun FirstStep(@StringRes words: Int, symbol: Int, onTap: () -> Unit) =
    Button(stringResource(words), onTap, style = ButtonStyle.Offer, size = ButtonSize.Small, symbol = symbol)
