package works.windmill.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.core.AiChoice
import works.windmill.core.AiFeature
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.fade
import works.windmill.design.over.BottomSheet
import works.windmill.design.theme.Space

// How each of the three is named, asked for and refused, and what of a person's goes to the service: `goes` in the short
// words of its switch, `asked` in those of its question.
internal class AiWords(
    @StringRes val name: Int,
    @StringRes val goes: Int,
    @StringRes val title: Int,
    @StringRes val asked: Int,
    @StringRes val no: Int,
    val refusal: AiChoice,
    @DrawableRes val symbol: Int,
)

internal val AiFeature.words: AiWords
    get() = when (this) {
        AiFeature.COACH -> AiWords(
            R.string.ai_coach,
            R.string.ai_coach_shares,
            R.string.turn_on_coach,
            R.string.ai_coach_shares_asked,
            R.string.ai_not_now,
            AiChoice.NOT_NOW,
            Design.drawable.forum,
        )
        AiFeature.TALK -> AiWords(
            R.string.ai_talk,
            R.string.ai_talk_shares,
            R.string.turn_on_talk,
            R.string.ai_talk_shares,
            R.string.ai_not_now,
            AiChoice.NOT_NOW,
            Design.drawable.mic,
        )
        AiFeature.ECHOES -> AiWords(
            R.string.ai_echoes,
            R.string.ai_echoes_shares,
            R.string.turn_on_echoes,
            R.string.ai_echoes_shares,
            R.string.leave_off,
            AiChoice.LEAVE_OFF,
            Design.drawable.format_quote,
        )
    }

// The question before the first use of an AI service. Neither answer is chosen beforehand. `isUnkept` says that the last
// one could not be kept, so the question still stands. Where the page under it waits, `onLeave` is what Back does there,
// and nothing but an answer puts the question away. Elsewhere Back and a drag down put it away unanswered.
@Composable
fun AiServicesAsk(
    feature: AiFeature,
    isOpen: Boolean,
    isUnkept: Boolean,
    onAnswer: (AiChoice) -> Unit,
    onLeave: (() -> Unit)? = null,
) {
    BottomSheet(isOpen, onClose = { onAnswer(AiChoice.DISMISSED) }, onLeave = onLeave) { AiQuestion(feature, isUnkept, onAnswer) }
}

// What it says goes under the answers where it is longer than the phone. They stand at the thumb whatever its length.
@Composable
internal fun AiQuestion(feature: AiFeature, isUnkept: Boolean, onAnswer: (AiChoice) -> Unit) {
    val words = feature.words
    val scroll = rememberScrollState()

    Column(Modifier.fillMaxWidth().navigationBarsPadding()) {
        Column(
            Modifier
                .weight(1f, fill = false)
                .fade(scroll, MaterialTheme.colorScheme.surfaceContainerLow)
                .verticalScroll(scroll)
                .padding(start = Space.group, top = Space.side, end = Space.group),
        ) {
            Text(
                stringResource(words.title),
                Modifier.semantics { heading() },
                color = MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.titleLargeEmphasized,
            )
            Text(
                stringResource(R.string.works_with_ai_service),
                Modifier.padding(top = Space.close, bottom = 20.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyLarge,
            )
            WhatGoes(words)
            PolicyLink(Modifier.padding(top = Space.hair))
        }

        Column(
            Modifier.padding(start = Space.group, top = Space.line, end = Space.group, bottom = Space.line),
            Arrangement.spacedBy(Space.close),
        ) {
            if (isUnkept) Unsaved(stringResource(R.string.ai_choice_not_saved))
            Button(stringResource(R.string.turn_on), { onAnswer(AiChoice.TURN_ON) }, Modifier.fillMaxWidth(), style = ButtonStyle.Filled)
            Button(stringResource(words.no), { onAnswer(words.refusal) }, Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun WhatGoes(words: AiWords) {
    Surface(Modifier.fillMaxWidth(), MaterialTheme.shapes.large, MaterialTheme.colorScheme.surfaceContainerLowest) {
        Row(
            Modifier
                .semantics(mergeDescendants = true) { }
                .padding(horizontal = Space.side, vertical = Space.line),
            horizontalArrangement = Arrangement.spacedBy(Space.side),
        ) {
            Icon(painterResource(words.symbol), contentDescription = null)
            Column {
                Text(stringResource(words.name), style = MaterialTheme.typography.bodyLarge)
                Text(
                    stringResource(words.asked),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
    }
}

@Composable
internal fun Unsaved(words: String, modifier: Modifier = Modifier) = Text(
    words,
    modifier.semantics { liveRegion = LiveRegionMode.Polite },
    color = MaterialTheme.colorScheme.error,
    style = MaterialTheme.typography.bodyMedium,
)

// Leaves the app for the part of the policy that names the services. Where the phone has nothing to open it with, a line
// says so.
@Composable
internal fun PolicyLink(modifier: Modifier = Modifier) {
    val browser = LocalUriHandler.current
    var nothingOpens by remember { mutableStateOf(false) }

    Column(modifier) {
        TextButton(
            onClick = {
                nothingOpens = try {
                    browser.openUri("https://windmill.works/privacy.html#processors")
                    false
                } catch (_: IllegalArgumentException) {
                    true
                }
            },
            shapes = ButtonDefaults.shapes(),
            contentPadding = ButtonDefaults.contentPaddingFor(40.dp),
        ) {
            Text(stringResource(R.string.privacy_policy), style = MaterialTheme.typography.labelLarge)
            Icon(painterResource(Design.drawable.arrow_outward), contentDescription = null, Modifier.padding(start = Space.close).size(18.dp))
        }

        if (nothingOpens) {
            Text(
                stringResource(R.string.nothing_opens_policy),
                Modifier.padding(horizontal = Space.side).semantics { liveRegion = LiveRegionMode.Polite },
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}
