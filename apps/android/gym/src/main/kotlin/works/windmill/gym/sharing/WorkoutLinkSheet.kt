package works.windmill.gym.sharing

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import java.time.LocalDate
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.SheetHead
import works.windmill.design.over.handOn
import works.windmill.design.over.rememberCopy
import works.windmill.design.pages.whileOpen
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.gym.R
import works.windmill.gym.log.logDates
import works.windmill.gym.log.notOnAccountYet

// The link of one workout: made, handed on, and ended. It waits beneath a sign-in that it led to.
@Composable
internal fun WorkoutLinkSheet(sharing: WorkoutSharing, today: LocalDate) {
    val work = sharing.work
    val seat = sharing.seat
    val open = sharing.shared
    val shared = whileOpen(open) ?: return

    // What was asked for is asked for once more by the person, when they are back.
    LaunchedEffect(shared.trouble) {
        if (shared.trouble != LinkTrouble.SignedOut) return@LaunchedEffect

        work.forgetTrouble()
        seat.onSignIn()
    }

    BottomSheet(isOpen = open != null && !seat.isCovered, onClose = work::close) {
        Column(Modifier.animateContentSize().verticalScroll(rememberScrollState()).padding(bottom = Space.line)) {
            SheetHead(stringResource(shared.link.title))

            Column(
                Modifier.fillMaxWidth().padding(horizontal = Space.side),
                verticalArrangement = Arrangement.spacedBy(Space.side),
            ) {
                Text(
                    shared.link.words(today),
                    Modifier.padding(horizontal = Space.close).semantics { liveRegion = LiveRegionMode.Polite },
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyLarge,
                )
                (shared.link as? LinkStands.Live)?.let { Address(it.link.address) }
                shared.troubleWords?.let { words ->
                    Text(
                        words,
                        Modifier.padding(horizontal = Space.close).semantics { liveRegion = LiveRegionMode.Polite },
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }

                val account = seat.account
                val link = shared.link
                when {
                    account == null -> Primary(stringResource(R.string.sign_in_to_share_workout), seat.onSignIn)
                    link is LinkStands.Live -> LiveActs(link, shared.isUnderWay, work::copied) { work.revokeLink(account) }
                    else -> Primary(
                        stringResource(if (shared.trouble == null) R.string.get_link else Design.string.try_again),
                        { work.getLink(account) },
                        if (shared.isUnderWay) ButtonState.Working else ButtonState.Enabled,
                    )
                }
            }
        }
    }
}

@Composable
private fun Address(address: String) {
    Surface(
        Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
        contentColor = MaterialTheme.colorScheme.primary,
    ) {
        SelectionContainer { Text(address, Modifier.padding(Space.side), style = MaterialTheme.typography.bodyMedium) }
    }
}

@Composable
private fun Primary(words: String, onClick: () -> Unit, state: ButtonState = ButtonState.Enabled) =
    Button(words, onClick, Modifier.fillMaxWidth(), ButtonStyle.Filled, state = state)

// The two ways to hand it on stand side by side, or under one another in large text. All rest while it is being ended.
@Composable
private fun LiveActs(live: LinkStands.Live, isEnding: Boolean, onCopied: () -> Unit, onRevoke: () -> Unit) {
    val context = LocalContext.current
    val copy = rememberCopy { onCopied() }
    val address = live.link.address
    val copied = stringResource(Design.string.copied)
    val state = if (isEnding) ButtonState.Disabled else ButtonState.Enabled

    val copyLink = @Composable { modifier: Modifier ->
        Button(
            stringResource(R.string.copy_workout_link),
            { copy(address) },
            modifier.semantics { if (live.isCopied) stateDescription = copied },
            state = if (live.isCopied && !isEnding) ButtonState.Done else state,
        )
    }
    val share = @Composable { modifier: Modifier ->
        Button(stringResource(R.string.share_workout_link), { context.handOn(address) }, modifier, ButtonStyle.Filled, state = state)
    }

    Column {
        if (largeText) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
                share(Modifier.fillMaxWidth())
                copyLink(Modifier.fillMaxWidth())
            }
        } else {
            Row(Modifier.height(IntrinsicSize.Min), Arrangement.spacedBy(Space.line)) {
                copyLink(Modifier.weight(1f).fillMaxHeight())
                share(Modifier.weight(1f).fillMaxHeight())
            }
        }
        Button(
            stringResource(R.string.revoke_workout_link),
            onRevoke,
            Modifier.fillMaxWidth().padding(top = Space.close),
            ButtonStyle.Danger,
            state = if (isEnding) ButtonState.Working else ButtonState.Enabled,
        )
    }
}

private val LinkStands.title: Int
    get() = when (this) {
        LinkStands.Unasked -> R.string.share_workout
        is LinkStands.Live -> R.string.workout_link_live
        LinkStands.Revoked -> R.string.workout_link_dead
    }

@Composable
private fun LinkStands.words(today: LocalDate): String = when (this) {
    LinkStands.Unasked -> stringResource(R.string.workout_link_opens)
    is LinkStands.Live -> stringResource(R.string.workout_link_until, logDates(today).inSentence(link.endsAt))
    LinkStands.Revoked -> stringResource(R.string.workout_link_opens_nothing)
}

// What stands in place of what was asked for. The sign-in that a session needs rises by itself.
private val SharedWorkout.troubleWords: String?
    @Composable get() {
        val isLive = link is LinkStands.Live

        return when (trouble) {
            LinkTrouble.NoWorkout -> notOnAccountYet
            LinkTrouble.NoConnection -> stringResource(if (isLive) R.string.link_live_offline else R.string.link_not_made_offline)
            LinkTrouble.Failed -> stringResource(if (isLive) R.string.link_live_still else R.string.link_not_made)
            LinkTrouble.SignedOut, null -> null
        }
    }
