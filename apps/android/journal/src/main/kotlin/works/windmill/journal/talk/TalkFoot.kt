package works.windmill.journal.talk

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.core.TalkListening
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.journal.R
import works.windmill.design.R as Design

// The foot of tonight's page: Talk beside Write, and while a take runs its line beside Stop. A finger that holds Talk keeps
// it in its place. In large text the line stands over the buttons.
@Composable
internal fun ColumnScope.TalkFoot(talk: Talk, finger: TalkFinger, canPress: Boolean, onPress: () -> Unit, write: @Composable (enabled: Boolean) -> Unit) {
    val stage = talk.shown.stage
    val runs = when (stage) {
        TalkStage.Opens, TalkStage.Listens, TalkStage.Bridges -> true
        TalkStage.Rests, TalkStage.Ends -> false
    }
    val isTouched = when (finger.stand) {
        TalkFinger.Stand.Taps, TalkFinger.Stand.Holds -> true
        TalkFinger.Stand.Away, TalkFinger.Stand.Locked -> false
    }
    val large = largeText

    if (large) {
        AnimatedVisibility(stage != TalkStage.Rests, enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
            StandingLine(stage, talk, Modifier.fillMaxWidth())
        }
    }

    Row(horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) {
            if (!large) {
                this@TalkFoot.AnimatedVisibility(
                    stage != TalkStage.Rests,
                    enter = expandHorizontally(expandFrom = Alignment.Start) + fadeIn(),
                    exit = shrinkHorizontally(shrinkTowards = Alignment.Start) + fadeOut(),
                ) { StandingLine(stage, talk, Modifier.fillMaxWidth()) }
            }
        }

        Box(contentAlignment = Alignment.TopCenter) {
            if (runs && !isTouched) {
                IconButton(Design.drawable.stop_filled, stringResource(R.string.stop), talk::end, style = IconButtonStyle.Neutral)
            } else {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
                    TalkKey(talk, finger, enabled = canPress || isTouched, onPress)
                    write(stage == TalkStage.Rests)
                }
            }
            TalkLock(finger, Modifier.align(if (isTouched) Alignment.TopStart else Alignment.TopCenter))
        }
    }
}

// The line as it was while it leaves.
@Composable
private fun StandingLine(stage: TalkStage, talk: Talk, modifier: Modifier) {
    var stood by remember { mutableStateOf<Pair<TalkStage, TalkListening?>>(stage to talk.shown.listening) }
    if (stage != TalkStage.Rests) stood = stage to talk.shown.listening

    TalkLine(stood.first, stood.second, talk::now, modifier)
}
