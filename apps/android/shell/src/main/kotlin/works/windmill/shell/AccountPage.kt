package works.windmill.shell

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import androidx.compose.ui.unit.dp
import works.windmill.core.AppleMethod
import works.windmill.core.Provider
import works.windmill.design.R as Design
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space

// How far somebody is with signing out, as their page shows it.
enum class Leaving { Not, UnderWay, Refused }

// Why a provider was not added or not removed, as its person is told.
enum class MethodRefusal(@StringRes internal val words: Int, internal val isFailure: Boolean = true) {
    GoogleFailed(R.string.google_not_finished),
    GoogleNeedsAccount(R.string.google_needs_account, isFailure = false),
    AppleFailed(R.string.apple_not_finished),
    AppleNeedsBrowser(R.string.apple_needs_browser, isFailure = false),
    SignInToAdd(R.string.sign_in_to_add),
    SignInToRemove(R.string.sign_in_to_remove),
    NewerAppAlone(R.string.update_to_sync),
    NotNow(R.string.sign_in_not_now),
    NoConnection(R.string.sign_in_needs_connection),
}

// How the account is opened. A provider that opens it is asked about by a tap, and one that does not may be added where
// the phone has a way to it.
class SignInWays(
    val email: String,
    val google: String? = null,
    val apple: AppleMethod? = null,
    val isUnderWay: Boolean = false,
    val isOffline: Boolean = false,
    val refusal: MethodRefusal? = null,
    val onRemove: (Provider) -> Unit = {},
    val onAddGoogle: (() -> Unit)? = null,
    val onAddApple: (() -> Unit)? = null,
)

// How the account signs in, and the ways out of it. While it is paused nobody can say how it signs in, so `ways` is none,
// and only whoever is signed in may delete it, so `onDelete` is none too.
@Composable
fun AccountPage(ways: SignInWays?, leaving: Leaving, onSignOut: () -> Unit, onDelete: (() -> Unit)?, onBack: () -> Unit) {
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
            if (ways != null) Ways(ways)

            Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
                Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
                    ActRow(
                        R.string.sign_out,
                        MaterialTheme.colorScheme.error,
                        if (onDelete == null) RowPlace.Alone else RowPlace.Top,
                        onTap = { if (leaving != Leaving.UnderWay) onSignOut() },
                        trail = if (leaving == Leaving.UnderWay) ({ Progress(ProgressSize.QuietLine) }) else null,
                    )
                    onDelete?.let { delete ->
                        ActRow(
                            R.string.delete_account,
                            MaterialTheme.colorScheme.error,
                            RowPlace.Bottom,
                            onTap = { if (leaving != Leaving.UnderWay) delete() },
                        )
                    }
                }
                if (leaving == Leaving.Refused) UnderRows(R.string.could_not_sign_out, isNews = true, isFailure = true)
            }
        }
    }
}

@Composable
private fun Ways(ways: SignInWays) {
    val count = 1 + listOfNotNull(ways.google, ways.apple, ways.onAddGoogle, ways.onAddApple).size
    val isResting = ways.isOffline || ways.isUnderWay

    Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
        Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
            SectionHead(stringResource(R.string.how_you_sign_in), voice = HeadVoice.Quiet)
            ListRow(
                RowWords(stringResource(R.string.email), second = ways.email),
                voice = RowVoice.Body,
                place = RowPlace.at(0, count),
                lead = { Icon(painterResource(Design.drawable.mail), contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant) },
            )
            ways.google?.let { address ->
                ListRow(
                    RowWords(stringResource(R.string.google), second = address),
                    voice = RowVoice.Body,
                    place = RowPlace.at(1, count),
                    acts = RowActs(onTap = { ways.onRemove(Provider.GOOGLE) }, tapSays = stringResource(R.string.remove_google)),
                    lead = { GoogleMark(Modifier.padding(2.dp)) },
                )
            }
            ways.apple?.let { apple ->
                ListRow(
                    RowWords(
                        stringResource(R.string.apple),
                        second = if (apple.isHidden) stringResource(R.string.hide_my_email) else apple.email,
                    ),
                    voice = RowVoice.Body,
                    place = RowPlace.at(if (ways.google == null) 1 else 2, count),
                    acts = RowActs(onTap = { ways.onRemove(Provider.APPLE) }, tapSays = stringResource(R.string.remove_apple)),
                    lead = { AppleMark(24.dp, MaterialTheme.colorScheme.onSurfaceVariant) },
                )
            }
            ways.onAddGoogle?.let { add ->
                val place = if (ways.onAddApple == null) RowPlace.Bottom else RowPlace.Middle
                ListRow(place, padding = PaddingValues(horizontal = Space.side, vertical = Space.close)) {
                    GoogleButton(ButtonSize.Small, isResting, onTap = add)
                }
            }
            ways.onAddApple?.let { add ->
                ListRow(RowPlace.Bottom, padding = PaddingValues(horizontal = Space.side, vertical = Space.close)) {
                    AppleButton(ButtonSize.Small, isResting, onTap = add)
                }
            }
        }

        val refusal = ways.refusal
        if (refusal != null) {
            UnderRows(refusal.words, isNews = true, refusal.isFailure)
        } else {
            if (ways.onAddGoogle != null) UnderRows(R.string.google_opens_this_account)
            if (ways.onAddApple != null) UnderRows(R.string.apple_opens_this_account)
        }
    }
}

// What a row leads to, or why it did not. The second comes while the person stands here, so TalkBack says it.
@Composable
internal fun UnderRows(@StringRes words: Int, isNews: Boolean = false, isFailure: Boolean = false) = Text(
    stringResource(words),
    Modifier.padding(horizontal = Space.side).semantics { if (isNews) liveRegion = LiveRegionMode.Polite },
    color = if (isFailure) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
    style = MaterialTheme.typography.bodyMedium,
)

// Asked before a provider goes. The mail still opens the account.
@Composable
fun RemoveQuestion(provider: Provider, email: String, onRemove: () -> Unit, onCancel: () -> Unit) {
    val (title, words, removes) = when (provider) {
        Provider.GOOGLE -> Triple(R.string.remove_google_question, R.string.remove_google_words, R.string.remove_google)
        Provider.APPLE -> Triple(R.string.remove_apple_question, R.string.remove_apple_words, R.string.remove_apple)
    }

    Dialog(
        title = stringResource(title),
        yes = Answer(stringResource(removes), destroys = true, act = onRemove),
        onNo = onCancel,
        text = stringResource(words, email),
        no = stringResource(R.string.cancel_removing),
    )
}

// Two accounts of Windmill's are never made one, so there is nothing to choose here.
@Composable
fun ProviderInUse(provider: Provider, onClose: () -> Unit) {
    val (title, words) = when (provider) {
        Provider.GOOGLE -> R.string.google_in_use to R.string.google_in_use_words
        Provider.APPLE -> R.string.apple_in_use to R.string.apple_in_use_words
    }

    Dialog(
        title = stringResource(title),
        yes = Answer(stringResource(R.string.ok), act = onClose),
        onNo = onClose,
        text = stringResource(words),
    )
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
