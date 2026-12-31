package works.windmill.roadmap.cover

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.DoorState
import works.windmill.design.acts.RoundDoor
import works.windmill.roadmap.R
import works.windmill.roadmap.board.FootDoor

// The way to a copy of one's own, in every foot of somebody else's roadmap.
internal class ForkDoor(private val isUnderWay: Boolean, private val onFork: () -> Unit) : FootDoor {
    private val words = if (isUnderWay) R.string.forking else R.string.fork_roadmap

    @Composable
    override fun Wide(step: String?) = Button(
        stringResource(words),
        onFork,
        Modifier.fillMaxWidth(),
        style = ButtonStyle.Neutral,
        state = if (isUnderWay) ButtonState.Working else ButtonState.Enabled,
    )

    @Composable
    override fun Round(step: String?) = RoundDoor(
        stringResource(words),
        Design.drawable.call_split,
        onClick = { if (!isUnderWay) onFork() },
        if (isUnderWay) DoorState.Working else DoorState.Resting,
    )
}
