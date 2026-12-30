package works.windmill.roadmap.cover

import android.widget.Toast
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.over.ReportDialog
import works.windmill.design.over.ReportTrouble
import works.windmill.design.state.StatePage
import works.windmill.roadmap.R
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.SharingWish
import works.windmill.roadmap.kept.Block
import works.windmill.roadmap.kept.BlockEnd
import works.windmill.roadmap.kept.RoadmapReport

// What a reader can do against a roadmap, and against the person who made it.
internal class Objections(val onReport: () -> Unit, val onBlock: () -> Unit)

// Whether the person who made a roadmap is blocked, as far as this page has heard, and the way there and back.
internal class Blocking(
    val stands: Boolean,
    val isAsked: Boolean,
    val isUnderWay: Boolean,
    val onAsk: () -> Unit,
    val onNo: () -> Unit,
    val onBlock: () -> Unit,
    val onUnblock: () -> Unit,
    val onHeard: () -> Unit,
)

// An account blocks, so whoever is signed out signs in first, and has blocked nobody. Once it is done a line of the system's
// says so, since the page is left for whatever the person came from, which may be another app.
@Composable
internal fun blocking(roadmap: String, room: Roadmap, tell: (String) -> Unit, onLeave: () -> Unit): Blocking {
    val blocks = room.work.blocks
    val seat = room.sharing
    val context = LocalContext.current
    var stands by rememberSaveable { mutableStateOf(false) }
    var isAsked by rememberSaveable { mutableStateOf(false) }

    val isBlocked = stringResource(R.string.you_blocked_this_person)
    val needsConnection = stringResource(Design.string.this_needs_a_connection)
    val noRoom = stringResource(R.string.no_room_to_block)
    val notBlocked = stringResource(R.string.not_blocked)
    val notUnblocked = stringResource(Design.string.not_unblocked)

    val outcome = blocks.outcome
    LaunchedEffect(outcome) {
        if (outcome == null) return@LaunchedEffect
        blocks.take(outcome)

        val asked = outcome.block
        if (asked.roadmap != roadmap) return@LaunchedEffect

        isAsked = false
        when (outcome.end) {
            BlockEnd.Done -> {
                stands = asked.isBlocked
                if (asked.isBlocked) {
                    Toast.makeText(context, isBlocked, Toast.LENGTH_LONG).show()
                    onLeave()
                }
            }
            BlockEnd.SignedOut -> seat.onSignIn(if (asked.isBlocked) SharingWish.Block else SharingWish.Open)
            BlockEnd.NoRoom -> tell(noRoom)
            BlockEnd.NoConnection -> tell(needsConnection)
            BlockEnd.NotDone -> tell(if (asked.isBlocked) notBlocked else notUnblocked)
        }
    }

    return Blocking(
        stands = stands && seat.isSignedIn,
        isAsked = isAsked,
        isUnderWay = (blocks.underWay + listOfNotNull(outcome?.block)).any { it.roadmap == roadmap },
        onAsk = {
            when {
                seat.isOffline -> tell(needsConnection)
                seat.isSignedIn -> isAsked = true
                else -> seat.onSignIn(SharingWish.Block)
            }
        },
        onNo = { isAsked = false },
        onBlock = { room.work.block(Block(roadmap, isBlocked = true)) },
        onUnblock = { if (seat.isOffline) tell(needsConnection) else room.work.block(Block(roadmap, isBlocked = false)) },
        onHeard = { stands = true },
    )
}

// It stands until the service has answered.
@Composable
internal fun BlockQuestion(blocking: Blocking) {
    if (!blocking.isAsked) return

    Dialog(
        stringResource(R.string.block_question),
        yes = Answer(
            stringResource(R.string.block),
            state = if (blocking.isUnderWay) ButtonState.Working else ButtonState.Enabled,
            act = blocking.onBlock,
        ),
        onNo = { if (!blocking.isUnderWay) blocking.onNo() },
        text = stringResource(R.string.what_blocking_does),
        no = stringResource(Design.string.cancel),
    )
}

// In the place of the roadmap that the person was blocked by.
@Composable
internal fun BlockedPage(blocking: Blocking) = StatePage(
    Design.drawable.block,
    stringResource(R.string.you_blocked_this_person),
    words = stringResource(R.string.unblock_to_open),
) {
    Button(
        stringResource(Design.string.unblock),
        blocking.onUnblock,
        state = if (blocking.isUnderWay) ButtonState.Working else ButtonState.Enabled,
    )
}

// What is typed stays for as long as the question stands, through a turn of the phone too. Where it no longer stands, a line
// says what came of the report.
@Composable
internal fun ReportQuestion(roadmap: String, room: Roadmap, isOpen: Boolean, onClose: () -> Unit, snacks: SnackbarHostState) {
    val reports = room.work.reports
    val scope = rememberCoroutineScope()
    var trouble by rememberSaveable { mutableStateOf<ReportTrouble?>(null) }

    val outcome = reports.outcome
    val told = when (val why = outcome?.trouble) {
        null -> stringResource(Design.string.report_taken)
        ReportTrouble.NoConnection, ReportTrouble.NotTaken -> stringResource(why.words).takeIf { !isOpen }
    }
    LaunchedEffect(outcome) {
        if (outcome == null) return@LaunchedEffect
        reports.take(outcome)
        if (outcome.report.roadmap != roadmap) return@LaunchedEffect

        trouble = outcome.trouble
        if (outcome.trouble == null) onClose()
        if (told != null) scope.launch { snacks.showSnackbar(told, duration = SnackbarDuration.Long) }
    }

    if (!isOpen) return

    val words = rememberTextFieldState()
    ReportDialog(
        stringResource(R.string.report_this_roadmap),
        stringResource(R.string.what_a_roadmap_report_holds),
        words,
        room.work.store.shared.reportLetters,
        trouble,
        isSending = reports.underWay.any { it.roadmap == roadmap },
        onSend = { room.work.report(RoadmapReport(roadmap, words.text.toString())) },
        onNo = {
            trouble = null
            onClose()
        },
    )
}
