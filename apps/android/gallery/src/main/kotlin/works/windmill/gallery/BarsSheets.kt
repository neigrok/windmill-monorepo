package works.windmill.gallery

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import works.windmill.design.R
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.DoorButton
import works.windmill.design.acts.DoorState
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.acts.RoundDoor
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.Tab
import works.windmill.design.bars.TabBadge
import works.windmill.design.bars.TabBar
import works.windmill.design.bars.TabRail
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.TwoAnswers
import works.windmill.design.bars.WideAct
import works.windmill.design.bars.fade
import works.windmill.design.theme.Space

internal val barsSheets = listOf(
    Sheet("Top bar") { TopBars() },
    Sheet("Foot") { Feet() },
    Sheet("Fade", sameEverywhere = false) { Faded() },
    Sheet("Tabs") { Tabs() },
)

@Composable
private fun TopBars() {
    Column {
        TopBar("Learn to sail", line = "3 of 14 done", onTitle = {}, lead = { RoomButton() }) { More() }
        TopBar("You", lead = { BackButton {} })
        TopBar("Edit routine", lead = { CloseButton {} }) {
            Button("Save", {}, style = ButtonStyle.Text, size = ButtonSize.Small)
        }
        TopBar("Lower A", onTitle = {}) {
            IconButton(R.drawable.forum, "Ask Coach", {})
            Button("Finish", {}, style = ButtonStyle.Text, size = ButtonSize.Small)
        }
        TopBar(
            "Segeln lernen, bis zur Überfahrt nach Helgoland",
            line = "Unterwegs seit dem Frühjahr, 3 von 14 Schritten geschafft",
            onTitle = {},
            lead = { RoomButton() },
        ) { More() }
    }
}

@Composable
private fun RoomButton() = IconButton(R.drawable.flag, "Roadmap", {})

@Composable
private fun More() = IconButton(R.drawable.more_vert, "More", {})

@Composable
private fun Feet() {
    Column {
        Foot { AskCoach("Ask Coach") }
        Foot { AskCoach("Trainingsplanänderungen") }
        Foot { Doors() }
        Foot { Button("Apply", {}, Modifier.fillMaxWidth(), ButtonStyle.Filled) }
        Foot {
            TwoAnswers(
                no = { Button("Reject", {}) },
                yes = { Button("Apply", {}, style = ButtonStyle.Filled) },
            )
        }
        Foot {
            TwoAnswers(
                no = { Button("Verwerfen", {}) },
                yes = { Button("Trainingsplanänderungen übernehmen", {}, style = ButtonStyle.Filled) },
            )
        }
    }
}

@Composable
private fun AskCoach(words: String) {
    WideAct({ Button(words, {}) }) {
        IconButton(R.drawable.add, "New step", {}, style = IconButtonStyle.Neutral)
    }
}

// What goes on behind them, and what has come.
@Composable
private fun Doors() {
    WideAct({ DoorButton("Reading your roadmap…", R.drawable.forum, {}, state = DoorState.Working) }) {
        RoundDoor("Ask Coach", R.drawable.forum, {})
    }
    WideAct({ DoorButton("Answer ready", R.drawable.forum, {}, state = DoorState.Waiting) }) {
        RoundDoor("Coach is thinking", R.drawable.forum, {}, DoorState.Working)
        RoundDoor("Answer ready", R.drawable.forum, {}, DoorState.Waiting)
    }
}

@Composable
private fun Faded() {
    val scroll = rememberScrollState(initial = 60)

    Box(Modifier.height(160.dp).fade(scroll).verticalScroll(scroll).padding(horizontal = Space.side)) {
        Text(
            "Long day. The walk home was worth it. ".repeat(12),
            color = MaterialTheme.colorScheme.onSurface,
            style = MaterialTheme.typography.bodyLarge,
        )
    }
}

@Composable
private fun Tabs() {
    val tabs = listOf(
        Tab("Routines", R.drawable.list_alt, R.drawable.list_alt_filled),
        Tab("The log", R.drawable.calendar_month, R.drawable.calendar_month_filled, TabBadge(2, "2 sets wait")),
        Tab("Coach", R.drawable.forum, R.drawable.forum_filled),
    )

    Column {
        TabBar(tabs, chosen = 0, onChoose = {})
        TabRail(tabs, chosen = 1, onChoose = {}, Modifier.height(400.dp)) { RoomButton() }
    }
}
