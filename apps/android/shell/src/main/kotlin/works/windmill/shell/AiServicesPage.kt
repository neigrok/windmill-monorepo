package works.windmill.shell

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import works.windmill.core.AiAnswers
import works.windmill.core.AiFeature
import works.windmill.design.acts.OnOff
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space

// Which of the three may work with an AI service, each with what goes there. The account would not take
// the answers about those `refused`. `isUnkept` says that the last switch could not be kept and stands
// where it stood.
@Composable
fun AiServicesPage(
    answers: AiAnswers?,
    refused: List<AiFeature>,
    isUnkept: Boolean,
    onTurn: (AiFeature, isOn: Boolean) -> Unit,
    onBack: () -> Unit,
) {
    Scaffold(topBar = { TopBar(stringResource(R.string.ai_services), lead = { BackButton(onBack) }) }) { bars ->
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(bars)
                .padding(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group)
                .wrapContentWidth()
                .widthIn(max = ColumnWidth)
                .fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(Space.close),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
                for (feature in AiFeature.entries) {
                    val isOn = answers.isOn(feature)
                    ListRow(
                        RowWords(stringResource(feature.words.name), second = stringResource(feature.words.goes)),
                        Modifier.semantics {
                            role = Role.Switch
                            toggleableState = ToggleableState(isOn)
                        },
                        voice = RowVoice.Body,
                        place = RowPlace.at(feature.ordinal, AiFeature.entries.size),
                        acts = RowActs(onTap = { onTurn(feature, !isOn) }),
                        trail = { OnOff(isOn) },
                    )
                }
            }

            for (feature in refused) Unsaved(feature.refusal(answers.isOn(feature)), Modifier.padding(horizontal = Space.side))
            if (isUnkept) Unsaved(stringResource(R.string.ai_choice_not_saved), Modifier.padding(horizontal = Space.side))
            PolicyLink()
        }
    }
}

// The names of those that are on, in the order of the page, or that none is.
@Composable
internal fun AiAnswers?.named(): String {
    val on = AiFeature.entries.filter { isOn(it) }.map { stringResource(it.words.name) }

    return if (on.isEmpty()) stringResource(R.string.ai_off) else on.joinToString(", ")
}

// What holds where the account did not take the answer. Coach and Talk go by this phone's, and echoes are made by the account's.
@Composable
private fun AiFeature.refusal(isOn: Boolean): String = when (this) {
    AiFeature.COACH, AiFeature.TALK -> stringResource(R.string.ai_choice_only_here, stringResource(words.name))
    AiFeature.ECHOES -> stringResource(if (isOn) R.string.ai_echoes_on_refused else R.string.ai_echoes_off_refused)
}

// Where the phone cannot say, nothing is on.
private fun AiAnswers?.isOn(feature: AiFeature): Boolean {
    val answers = this ?: return false

    return when (feature) {
        AiFeature.COACH -> answers.isCoachOn
        AiFeature.TALK -> answers.isTalkOn
        AiFeature.ECHOES -> answers.isEchoesOn
    }
}
