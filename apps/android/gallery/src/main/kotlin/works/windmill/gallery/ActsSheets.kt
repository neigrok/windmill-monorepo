package works.windmill.gallery

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import works.windmill.design.R
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.Field
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.acts.OnOff
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.acts.SearchField
import works.windmill.design.acts.TwoChoices
import works.windmill.design.theme.Space

internal val actsSheets = listOf(
    Sheet("Button") { InColumn { Buttons() } },
    Sheet("Icon button and progress") { InColumn { Rounds() } },
    Sheet("Field") { InColumn { Fields() } },
    Sheet("Search field") { InColumn { SearchFields() } },
    Sheet("Choices") { InColumn { Choices() } },
)

@Composable
private fun Buttons() {
    val between = Arrangement.spacedBy(Space.close)

    for (style in ButtonStyle.entries) {
        for (size in ButtonSize.entries) {
            FlowRow(horizontalArrangement = between, verticalArrangement = between) {
                Button("Save", {}, style = style, size = size)
                Button("Save", {}, style = style, size = size, state = ButtonState.Disabled)
                Button("Saving…", {}, style = style, size = size, state = ButtonState.Working)
            }
        }
    }

    Button("New step", {}, style = ButtonStyle.Filled, symbol = R.drawable.add)
    Button("Frag Coach", {}, Modifier.fillMaxWidth())
    Button("Änderungen am Trainingsplan übernehmen und speichern", {}, Modifier.fillMaxWidth())
    Button("কোচকে জিজ্ঞেস করো", {}, Modifier.fillMaxWidth())
}

@Composable
private fun Rounds() {
    for (enabled in listOf(true, false)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
            for (style in IconButtonStyle.entries) {
                IconButton(R.drawable.add, "New step", {}, style = style, enabled = enabled)
            }
        }
    }

    Row(horizontalArrangement = Arrangement.spacedBy(Space.side), verticalAlignment = Alignment.CenterVertically) {
        for (size in ProgressSize.entries) {
            Progress(size)
        }
    }
}

@Composable
private fun Fields() {
    Field(rememberTextFieldState(), "Name")
    Field(rememberTextFieldState("Learn to sail"), "Name")
    Field(rememberTextFieldState("Learn to sail"), "Name", support = "Up to 80 characters.")
    Field(rememberTextFieldState(), "Name", error = "Name it to save it.")
    Field(rememberTextFieldState("Learn to sail"), "Name", enabled = false)
    Field(
        rememberTextFieldState("Only heavy sets on Mondays, and nothing over the head while the shoulder heals."),
        "A note for Coach",
        labelShown = false,
        severalLines = true,
    )
}

@Composable
private fun SearchFields() {
    SearchField(rememberTextFieldState(), "Search movements")
    SearchField(rememberTextFieldState("Row"), "Search movements")
}

@Composable
private fun Choices() {
    for (isSecond in listOf(false, true)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.side), verticalAlignment = Alignment.CenterVertically) {
            TwoChoices("One", "Two", isSecond, onChoose = {})
            OnOff(isSecond)
        }
    }

    TwoChoices("Graph", "Changes", isSecond = false, onChoose = {}, overPage = true)
}
