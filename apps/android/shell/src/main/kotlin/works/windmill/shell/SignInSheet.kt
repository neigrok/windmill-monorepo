package works.windmill.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.over.BottomSheet
import works.windmill.design.theme.Space

// What an account is for, where a person is offered one: it keeps what this phone alone holds, or brings theirs back.
// Where something else needs one, its title says all of it. Whoever is paused signs in again, and sees which account that is.
enum class SignInOffer(@DrawableRes internal val symbol: Int?, @StringRes internal val title: Int, @StringRes internal val words: Int?) {
    KeepPages(Design.drawable.cloud_upload, R.string.keep_your_pages, R.string.keep_your_pages_words),
    KeepLog(Design.drawable.cloud_upload, R.string.keep_your_log, R.string.keep_your_log_words),
    KeepRoutines(Design.drawable.cloud_upload, R.string.keep_your_routines, R.string.keep_your_routines_words),
    PickUp(Design.drawable.person_check, R.string.pick_up, R.string.pick_up_words),
    Talk(symbol = null, R.string.talk_signed_out, R.string.talk_signed_out_words),
    ShareRoadmap(symbol = null, R.string.sign_in_to_share_roadmap, words = null),
    ForkRoadmap(symbol = null, R.string.sign_in_to_fork_roadmap, words = null),
    OpenRoadmap(symbol = null, R.string.sign_in_to_open_roadmap, words = null),
    BlockPerson(symbol = null, R.string.sign_in_to_block_person, words = null),
    Again(symbol = null, R.string.sign_in_again, words = null),
}

// What an offer leads to. Apple's door and Google's stand where the phone has a way to them, and all of them rest while something is done at one.
class SignInDoors(
    val onEmail: () -> Unit,
    val onApple: (() -> Unit)? = null,
    val onGoogle: (() -> Unit)? = null,
    val isFinishing: Boolean = false,
    val refusal: SignInRefusal? = null,
)

// The offer rises over the page it is made on. Back or a drag down lowers it.
@Composable
fun SignInSheet(
    offer: SignInOffer,
    isOpen: Boolean,
    isOffline: Boolean,
    doors: SignInDoors,
    onClose: () -> Unit,
    address: String = "",
) {
    BottomSheet(isOpen, onClose) { Offer(offer, isOffline, doors, address) }
}

@Composable
internal fun Offer(offer: SignInOffer, isOffline: Boolean, doors: SignInDoors, address: String = "") {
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
        (offer.words?.let { stringResource(it) } ?: address).ifEmpty { null }?.let { words ->
            Text(
                words,
                Modifier.padding(top = Space.close),
                color = quiet,
                style = MaterialTheme.typography.bodyLarge,
            )
        }
        Spacer(Modifier.height(20.dp))
        Doors(doors, ButtonSize.Large, isOffline)
        UnderDoors(doors, isOffline, Modifier.padding(top = Space.close))
    }
}

// One under another, and email last. That something is done at another door is said in the place of email, as Google's own
// button and Apple's take no other words.
@Composable
internal fun Doors(doors: SignInDoors, size: ButtonSize, isOffline: Boolean) = Column(verticalArrangement = Arrangement.spacedBy(Space.line)) {
    doors.onGoogle?.let { GoogleButton(size, isResting = isOffline || doors.isFinishing, it) }
    doors.onApple?.let { AppleButton(size, isResting = isOffline || doors.isFinishing, it) }
    EmailDoor(
        size,
        when {
            isOffline -> ButtonState.Disabled
            doors.isFinishing -> ButtonState.Working
            else -> ButtonState.Enabled
        },
        doors.onEmail,
    )
}

// Why the doors rest, or why the last one that was tried has not opened, and what a person agrees to at any of them.
@Composable
internal fun UnderDoors(doors: SignInDoors, isOffline: Boolean, modifier: Modifier) = Column(modifier.fillMaxWidth()) {
    val refusal = doors.refusal
    val words = if (isOffline) R.string.sign_in_needs_connection else refusal?.words
    val isFailure = !isOffline && refusal?.isFailure == true

    if (words != null) {
        Text(
            stringResource(words),
            Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            color = if (isFailure) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
    TermsLink(Modifier.align(Alignment.CenterHorizontally))
}

@Composable
internal fun EmailDoor(size: ButtonSize, state: ButtonState, onEmail: () -> Unit) {
    val isWorking = state == ButtonState.Working

    Button(
        stringResource(if (isWorking) R.string.signing_in else R.string.continue_with_email),
        onEmail,
        Modifier.fillMaxWidth().semantics { if (isWorking) liveRegion = LiveRegionMode.Polite },
        size = size,
        state = state,
    )
}
