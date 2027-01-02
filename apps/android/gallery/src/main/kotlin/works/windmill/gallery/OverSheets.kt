package works.windmill.gallery

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.SnackbarData
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarVisuals
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import works.windmill.design.R
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.TwoAnswers
import works.windmill.design.over.Answer
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.Dialog
import works.windmill.design.over.FormHead
import works.windmill.design.over.LoweredBar
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.over.MenuDivider
import works.windmill.design.over.MenuItem
import works.windmill.design.over.PassingLine
import works.windmill.design.over.SheetHead
import works.windmill.design.over.SheetHeight
import works.windmill.design.over.StandingSheet
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead

// A sheet beside its page, which takes another form in a window that is wide or low.
val standingSheet = Sheet("Standing sheet", window = 640.dp) { Passages(SheetHeight.Half) }

internal val overSheets = listOf(
    Sheet("Menu", window = 480.dp) { Opening("A step’s menu") { StepMenu(it) } },
    Sheet("Menu of rooms", window = 480.dp) { Opening("Rooms") { RoomMenu(it) } },
    Sheet("Dialog", window = 480.dp) { Opening("Discard") { DiscardQuestion(it) } },
    Sheet("Dialog with three answers", window = 480.dp) { Opening("Sign out") { SignOutQuestion(it) } },
    Sheet("Bottom sheet", window = 480.dp) { Opening("This roadmap") { RoadmapSteps(it) } },
    Sheet("Bottom sheet of a form", window = 480.dp) { Opening("Rename") { StepForm(it) } },
    standingSheet,
    Sheet("Standing sheet let down", window = 640.dp) { Passages(SheetHeight.Down, isWalking = true) },
    Sheet("Snackbar", layers = 1) { InColumn { PassingLines() } },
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
    Menu(open = true, onDismiss = close, minWidth = 208.dp) {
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
        FormHead("Rename", close, line = "Tie a bowline") {
            Button("Save", close, style = ButtonStyle.Text, size = ButtonSize.Small)
        }
        ListRow(RowWords("Its links stay as they are"), voice = RowVoice.Quiet, place = RowPlace.Bare)
    }
}

// A page that is read on beside its sheet, and walked through while the bar stands.
@Composable
private fun Passages(at: SheetHeight, isWalking: Boolean = false) {
    var height by remember { mutableStateOf(at) }

    Box(Modifier.fillMaxSize()) {
        Column(Modifier.statusBarsPadding().verticalScroll(rememberScrollState())) {
            SectionHead("Tonight") { Button("Passages", { height = SheetHeight.Half }, size = ButtonSize.Small) }
            for (step in 1..12) ListRow(RowWords("Line $step of the page"), voice = RowVoice.Body, place = RowPlace.Bare)
        }

        Box(Modifier.align(Alignment.BottomCenter)) {
            LoweredBar(isWalking, "14 MAR 2026 · 6 MO", "14 March 2026", "Show the passages", { height = SheetHeight.Half }) {
                Button("Back to tonight", {}, Modifier.fillMaxWidth())
            }
        }

        StandingSheet("From your journal", height, { height = it }) {
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
                for (passage in 1..8) ListRow(RowWords("Passage $passage", "14 MAR"), voice = RowVoice.Body, place = RowPlace.Bare)
            }
            TwoAnswers(
                no = { Button("Not useful", {}, style = ButtonStyle.Text) },
                yes = { Button("Useful", {}, style = ButtonStyle.Text) },
            )
        }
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
