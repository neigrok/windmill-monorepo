package works.windmill.gallery

import androidx.compose.foundation.layout.Box
import androidx.compose.material3.SnackbarData
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarVisuals
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import works.windmill.design.R
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.over.Answer
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.Dialog
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.over.PassingLine
import works.windmill.design.over.SheetHead
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords

internal val overSheets = listOf(
    Sheet("Menu", overPage = true) { Opening("A step’s menu") { StepMenu(it) } },
    Sheet("Menu of rooms", overPage = true) { Opening("Rooms") { RoomMenu(it) } },
    Sheet("Dialog", overPage = true) { Opening("Discard") { DiscardQuestion(it) } },
    Sheet("Dialog with three answers", overPage = true) { Opening("Sign out") { SignOutQuestion(it) } },
    Sheet("Bottom sheet", overPage = true) { Opening("This roadmap") { RoadmapSteps(it) } },
    Sheet("Bottom sheet of a form", overPage = true) { Opening("Rename") { StepForm(it) } },
    Sheet("Snackbar", sameEverywhere = false) { InColumn { PassingLines() } },
)

@Composable
private fun Opening(words: String, over: @Composable (close: () -> Unit) -> Unit) {
    var open by remember { mutableStateOf(true) }

    InColumn {
        Box {
            Button(words, onClick = { open = true })
            if (open) over { open = false }
        }
    }
}

@Composable
private fun StepMenu(close: () -> Unit) {
    Menu(open = true, onDismiss = close) {
        MenuItem("Complete", close, R.drawable.flag)
        MenuItem("Ask Coach", close, R.drawable.forum)
        MenuItem("Edit", close, R.drawable.edit)
        MenuDivider()
        MenuItem("Delete step", close, R.drawable.delete, destroys = true)
    }
}

@Composable
private fun RoomMenu(close: () -> Unit) {
    Menu(open = true, onDismiss = close) {
        MenuChoice("Journal", chosen = false, close, R.drawable.edit)
        MenuChoice("Gym", chosen = true, close, R.drawable.list_alt)
        MenuChoice("Roadmap", chosen = false, close, R.drawable.flag)
        MenuItem("You", close, R.drawable.forum, line = "Syncing paused")
    }
}

@Composable
private fun DiscardQuestion(close: () -> Unit) {
    Dialog(
        "Discard changes?",
        yes = Answer("Discard", destroys = true, act = close),
        onNo = close,
        text = "You can’t undo this.",
        no = "Cancel",
    )
}

@Composable
private fun SignOutQuestion(close: () -> Unit) {
    Dialog(
        "Sign out?",
        yes = Answer("Keep the changes and sign out", act = close),
        onNo = close,
        text = "2 changes are not backed up yet.",
        no = "Cancel",
        other = Answer("Discard the changes", destroys = true, act = close),
    )
}

@Composable
private fun RoadmapSteps(close: () -> Unit) {
    BottomSheet(isOpen = true, onClose = close) {
        SheetHead("This roadmap")
        for (step in listOf("Tie a bowline", "Leave the dock")) ListRow(RowWords(step), voice = RowVoice.Body, place = RowPlace.Bare)
    }
}

@Composable
private fun StepForm(close: () -> Unit) {
    BottomSheet(isOpen = true, onClose = close) {
        SheetHead("Rename", line = "Tie a bowline", onClose = close) {
            Button("Save", close, style = ButtonStyle.Text, size = ButtonSize.Small)
        }
        ListRow(RowWords("Its links stay as they are"), voice = RowVoice.Quiet, place = RowPlace.Bare)
    }
}

@Composable
private fun PassingLines() {
    PassingLine(Said("Copied"))
    PassingLine(Said("Couldn’t load", actionLabel = "Try again"))
    PassingLine(Said("Talk heard no words for a while, so it stopped listening.", actionLabel = "Try again"))
    PassingLine(Said("Talk heard no words for a while, so it stopped listening.", withDismissAction = true))
}

internal class Said(
    override val message: String,
    override val actionLabel: String? = null,
    override val withDismissAction: Boolean = false,
) : SnackbarVisuals, SnackbarData {
    override val duration = SnackbarDuration.Indefinite
    override val visuals = this

    override fun performAction() = Unit

    override fun dismiss() = Unit
}
