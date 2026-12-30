package works.windmill.roadmap.sharing

import android.content.Context
import android.content.Intent
import androidx.annotation.StringRes
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.OnOff
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.SheetHead
import works.windmill.design.pages.whileOpen
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.SharingSeat
import works.windmill.roadmap.SharingWish
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.Sharing
import works.windmill.roadmap.roadmapTitle

// Who can see the roadmap, and while everybody can, the ways to hand its link on. It waits beneath a sign-in that it led to.
@Composable
internal fun ShareSheet(opened: OpenRoadmap?, room: Roadmap, onCopy: (String) -> Unit) {
    val work = room.work
    val seat = room.sharing
    val shared = opened?.takeIf { it.id == work.sharing && it.sharing != null }
    val roadmap = whileOpen(shared) ?: return
    val sharing = roadmap.sharing ?: return

    val context = LocalContext.current
    val title = roadmapTitle(roadmap.title)

    BottomSheet(isOpen = shared != null && !seat.isCovered, onClose = work::endSharing) {
        Column(Modifier.animateContentSize().verticalScroll(rememberScrollState()).padding(bottom = Space.line)) {
            SheetHead(stringResource(R.string.share))

            Column(Modifier.padding(horizontal = Space.close)) {
                PublicLink(sharing, mayTurn = seat.isSignedIn && !seat.isOffline) { isPublic ->
                    work.change(roadmap.id, RoadmapChange.Share(isPublic))
                }
                Text(
                    stringResource(sharing.sentence(seat)),
                    Modifier
                        .padding(start = Space.side, end = Space.side, bottom = Space.close)
                        .semantics { liveRegion = LiveRegionMode.Polite },
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                )

                sharing.link?.let { link ->
                    LinkRow(R.string.share_link, Design.drawable.share) { context.handOn(link, title) }
                    LinkRow(R.string.copy_link, Design.drawable.link) {
                        work.endSharing()
                        onCopy(link)
                    }
                }
                if (!seat.isSignedIn) {
                    Button(
                        stringResource(R.string.share_sign_in),
                        { seat.onSignIn(SharingWish.Share) },
                        Modifier.fillMaxWidth().padding(Space.close),
                    )
                }
            }
        }
    }
}

@Composable
private fun PublicLink(sharing: Sharing, mayTurn: Boolean, onTurn: (isPublic: Boolean) -> Unit) {
    val isPublic = sharing.link != null

    ListRow(
        RowWords(stringResource(R.string.public_link)),
        Modifier.semantics(mergeDescendants = true) {
            role = Role.Switch
            toggleableState = ToggleableState(isPublic)
            if (!mayTurn) disabled()
        },
        voice = if (mayTurn) RowVoice.Body else RowVoice.Quiet,
        place = RowPlace.Bare,
        acts = if (mayTurn) RowActs(onTap = { onTurn(!isPublic) }) else null,
        trail = { OnOff(isPublic, enabled = mayTurn) },
    )
}

@Composable
private fun LinkRow(@StringRes words: Int, symbol: Int, onTap: () -> Unit) = ListRow(
    RowWords(stringResource(words)),
    voice = RowVoice.Body,
    place = RowPlace.Bare,
    acts = RowActs(onTap),
    lead = { Icon(painterResource(symbol), contentDescription = null, tint = MaterialTheme.colorScheme.primary) },
)

// Only what is true now. A link opens, and stops opening, as Windmill hears of the change.
@StringRes
private fun Sharing.sentence(seat: SharingSeat): Int {
    val isPublic = link != null

    return when {
        !seat.isSignedIn -> R.string.sign_in_to_share
        !isHeard && isPublic -> when {
            seat.isOffline && hasSubtrees -> R.string.link_opens_online_with_subtrees
            seat.isOffline -> R.string.link_opens_online
            hasSubtrees -> R.string.link_opens_soon_with_subtrees
            else -> R.string.link_opens_soon
        }
        !isHeard -> if (seat.isOffline) R.string.link_opens_until_online else R.string.link_opens_until_heard
        seat.isOffline -> R.string.sharing_needs_connection
        !isPublic -> R.string.only_you_can_view
        hasSubtrees -> R.string.anyone_can_view_with_subtrees
        else -> R.string.anyone_can_view
    }
}

// To another app, by the phone's own sheet of them, which shows what it is a link to.
internal fun Context.handOn(link: String, title: String) {
    val send = Intent(Intent.ACTION_SEND)
        .setType("text/plain")
        .putExtra(Intent.EXTRA_TEXT, link)
        .putExtra(Intent.EXTRA_TITLE, title)

    startActivity(Intent.createChooser(send, null))
}
