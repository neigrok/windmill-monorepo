package works.windmill.journal

import android.content.ClipData
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem

// A day gone by, which is read and no longer written. Its date line holds what can be done with it, and `count` its echoes.
// TalkBack begins with that line where `comesHere` says that the person has come to this page by an echo.
@Composable
fun EarlierPage(
    page: DayPage,
    isBackedUp: Boolean,
    comesHere: Boolean,
    lit: IntRange?,
    onDim: () -> Unit,
    onDelete: () -> Unit,
    count: @Composable () -> Unit,
) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()

    DisableSelection {
        Box(contentAlignment = Alignment.CenterEnd) {
            DateMenu(
                page,
                comesHere,
                onCopy = { scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", page.words))) } },
                onDelete = onDelete,
            )
            count()
        }
    }
    PageWords(page.words, lit, onDim)
    if (!isBackedUp) DisableSelection { NotKept(Writing.Trouble.NotBackedUp, comesIntoSight = false) }
}

// The line carries no mark, so that the page stays paper: a press on it opens the menu. TalkBack has what the menu holds
// as the line's own actions. While a phone is used by hand, what is pressed takes no focus, so the line gets a place for
// it where somebody `comesHere`. A keyboard would stop at that place too, so no other line has one.
@Composable
private fun DateMenu(page: DayPage, comesHere: Boolean, onCopy: () -> Unit, onDelete: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    val presses = remember { MutableInteractionSource() }
    val copy = stringResource(R.string.copy)
    val delete = stringResource(R.string.delete_page)

    // The line is in sight as somebody arrives, so its focus leaves the list where it is, and only the lit words move it.
    LaunchedEffect(comesHere) { if (comesHere) focus.requestFocus() }

    Box(
        Modifier
            .fillMaxWidth()
            .focusRequester(focus)
            .focusable(enabled = comesHere)
            .combinedClickable(
                interactionSource = presses,
                indication = null,
                role = Role.Button,
                onLongClick = { open = true },
                onClick = { open = true },
            )
            .semantics {
                customActions = listOf(
                    CustomAccessibilityAction(copy) { onCopy(); true },
                    CustomAccessibilityAction(delete) { onDelete(); true },
                )
            },
    ) {
        // What shows a press lies behind the date: letters lean out of their box, and corners would cut them.
        Box {
            Box(Modifier.matchParentSize().clip(MaterialTheme.shapes.small).indication(presses, LocalIndication.current))
            DateLine(page.day, heard = stringResource(R.string.read_only, page.day.inFull()))
        }

        // The menu hangs under what a finger can press, which is higher than the line is to the eye.
        Box(Modifier.matchParentSize().requiredHeight(Touched)) {
            Menu(open, onDismiss = { open = false }, Modifier.widthIn(min = 224.dp)) {
                MenuItem(copy, { open = false; onCopy() }, symbol = works.windmill.design.R.drawable.content_copy)
                MenuItem(
                    delete,
                    { open = false; onDelete() },
                    symbol = works.windmill.design.R.drawable.delete,
                    destroys = true,
                )
            }
        }
    }
}

private val Touched = 48.dp
