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
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import works.windmill.design.R as Design
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space

// How far somebody is with signing out, as their page shows it.
enum class Leaving { Not, UnderWay, Refused }

// How the account signs in, and the way out of it. While it is paused nobody can say how it signs in, so `email` is none
// and the way out alone is left.
@Composable
fun AccountPage(email: String?, leaving: Leaving, onSignOut: () -> Unit, onBack: () -> Unit) {
    Scaffold(topBar = { TopBar(stringResource(R.string.account), lead = { BackButton(onBack) }) }) { bars ->
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(bars)
                .padding(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group)
                .wrapContentWidth()
                .widthIn(max = ColumnWidth)
                .fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            if (email != null) {
                Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
                    SectionHead(stringResource(R.string.how_you_sign_in), voice = HeadVoice.Quiet)
                    ListRow(
                        RowWords(stringResource(R.string.email), second = email),
                        voice = RowVoice.Body,
                        lead = { Icon(painterResource(Design.drawable.mail), contentDescription = null) },
                    )
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
                ActRow(
                    R.string.sign_out,
                    MaterialTheme.colorScheme.error,
                    RowPlace.Alone,
                    onTap = { if (leaving != Leaving.UnderWay) onSignOut() },
                    trail = if (leaving == Leaving.UnderWay) ({ Progress(ProgressSize.QuietLine) }) else null,
                )
                if (leaving == Leaving.Refused) {
                    Text(
                        stringResource(R.string.could_not_sign_out),
                        Modifier.padding(horizontal = Space.side).semantics { liveRegion = LiveRegionMode.Polite },
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }
        }
    }
}

// The one question of a sign-out. What the account has not confirmed, `unsent` things in all, is kept here until it signs
// in again, or is discarded.
@Composable
fun SignOutQuestion(unsent: Int, onKeep: () -> Unit, onDiscard: () -> Unit, onCancel: () -> Unit) {
    val cancel = stringResource(R.string.cancel_signing_out)
    if (unsent == 0) {
        Dialog(
            title = stringResource(R.string.sign_out_question),
            yes = Answer(stringResource(R.string.sign_out), destroys = true, act = onKeep),
            onNo = onCancel,
            text = stringResource(R.string.all_stays_in_account),
            no = cancel,
        )
        return
    }

    Dialog(
        title = stringResource(R.string.sign_out_question),
        yes = Answer(stringResource(R.string.keep_unsent), act = onKeep),
        onNo = onCancel,
        text = pluralStringResource(R.plurals.unsent_at_sign_out, unsent, unsent.toString()),
        no = cancel,
        other = Answer(stringResource(R.string.discard_work), destroys = true, act = onDiscard),
    )
}
