package works.windmill.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.over.BottomSheet
import works.windmill.design.theme.Space

// What an account is for, where a person is offered one: it keeps what this phone alone holds, or brings theirs back.
// Whoever is paused signs in again, and sees which account that is in the place of its words.
enum class SignInOffer(@DrawableRes internal val symbol: Int?, @StringRes internal val title: Int, @StringRes internal val words: Int?) {
    KeepPages(Design.drawable.cloud_upload, R.string.keep_your_pages, R.string.keep_your_pages_words),
    KeepLog(Design.drawable.cloud_upload, R.string.keep_your_log, R.string.keep_your_log_words),
    PickUp(Design.drawable.person_check, R.string.pick_up, R.string.pick_up_words),
    Again(symbol = null, R.string.sign_in_again, words = null),
}

// The offer rises over the page it is made on. Back or a drag down lowers it.
@Composable
fun SignInSheet(
    offer: SignInOffer,
    isOpen: Boolean,
    isOffline: Boolean,
    onEmail: () -> Unit,
    onClose: () -> Unit,
    address: String = "",
) {
    BottomSheet(isOpen, onClose) { Offer(offer, isOffline, onEmail, address) }
}

@Composable
internal fun Offer(offer: SignInOffer, isOffline: Boolean, onEmail: () -> Unit, address: String = "") {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant

    Column(
        Modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .navigationBarsPadding()
            .padding(start = Space.group, top = Space.side, end = Space.group, bottom = Space.line),
    ) {
        offer.symbol?.let {
            Icon(
                painterResource(it),
                contentDescription = null,
                Modifier.padding(bottom = Space.line).size(32.dp),
                tint = MaterialTheme.colorScheme.primary,
            )
        }
        Text(
            stringResource(offer.title),
            Modifier.semantics { heading() },
            color = MaterialTheme.colorScheme.onSurface,
            style = MaterialTheme.typography.titleLargeEmphasized,
        )
        Text(
            offer.words?.let { stringResource(it) } ?: address,
            Modifier.padding(top = Space.close, bottom = 20.dp),
            color = quiet,
            style = MaterialTheme.typography.bodyLarge,
        )
        EmailDoor(ButtonSize.Large, isOffline, onEmail)
        if (isOffline) {
            Text(
                stringResource(R.string.sign_in_needs_connection),
                Modifier.padding(top = Space.close),
                color = quiet,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}

// The way in by email. It rests while there is no connection, and whoever shows it says why.
@Composable
internal fun EmailDoor(size: ButtonSize, isOffline: Boolean, onEmail: () -> Unit) = Button(
    stringResource(R.string.continue_with_email),
    onEmail,
    Modifier.fillMaxWidth(),
    size = size,
    state = if (isOffline) ButtonState.Disabled else ButtonState.Enabled,
)
