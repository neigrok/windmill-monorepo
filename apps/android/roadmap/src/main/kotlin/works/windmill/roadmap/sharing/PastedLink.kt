package works.windmill.roadmap.sharing

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.SharingWish
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.ForkEnd
import works.windmill.roadmap.kept.LeadsBack
import works.windmill.roadmap.kept.Openable
import works.windmill.roadmap.kept.RoadmapStore
import works.windmill.roadmap.kept.SharedRoadmap
import works.windmill.roadmap.kept.SharedRoadmaps
import works.windmill.roadmap.roadmapTitle
import works.windmill.roadmap.steps.QuietLine
import works.windmill.roadmap.steps.RefusalLine
import works.windmill.roadmap.steps.leadsBackWords

// Where a link that was pasted leads.
@Serializable
internal sealed interface PastedLink {
    @Serializable
    data object Nowhere : PastedLink

    // To one of the person's own, which may lead back to where they are.
    @Serializable
    data class ToOwn(val roadmap: String, val leadsBack: LeadsBack?) : PastedLink

    // To somebody else's. A copy of it has a name once it was asked for.
    @Serializable
    data class ToShared(val roadmap: String, val copyId: String? = null) : PastedLink

    // The copy is made, and is on its way to the person's own.
    @Serializable
    data class Copied(val copyId: String) : PastedLink

    companion object {
        // One that an older version of the app has kept may have another shape, and is pasted once more.
        val Saver = Saver<PastedLink?, SavedState>(
            save = { link -> link?.let { encodeToSavedState(serializer(), it) } },
            restore = { kept ->
                try {
                    decodeFromSavedState(serializer(), kept)
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )

        suspend fun followed(words: String?, own: Openable, shared: SharedRoadmaps): PastedLink {
            val roadmap = words?.let { shared.addressed(it) } ?: return Nowhere
            val row = own.row(roadmap) ?: return ToShared(roadmap)

            return ToOwn(roadmap, row.leadsBack)
        }
    }
}

// Somebody else's roadmap, above the person's own.
internal fun LazyListScope.sharedRoadmap(title: String?) {
    item("pasted link") { SectionHead(stringResource(R.string.pasted_link), voice = HeadVoice.Quiet) }
    item("shared roadmap") {
        Column {
            ListRow(
                RowWords(roadmapTitle(title), second = stringResource(R.string.someone_elses_readable)),
                voice = RowVoice.Body,
                lead = { Icon(painterResource(Design.drawable.language), contentDescription = null, tint = MaterialTheme.colorScheme.primary) },
            )
            QuietLine(stringResource(R.string.fork_it_first))
        }
    }
}

// The way to paste a link, and beneath it what stands against the one that was pasted.
@Composable
internal fun CopiedLinkRow(link: PastedLink?, seen: SharedRoadmap?, onPaste: () -> Unit) {
    val awaits = (seen as? SharedRoadmap.OnItsWay)?.awaits
    val trouble = when (link) {
        null, is PastedLink.Copied -> null
        PastedLink.Nowhere -> stringResource(R.string.no_roadmap_at_address)
        is PastedLink.ToOwn -> link.leadsBack?.let { leadsBackWords(it) }
        is PastedLink.ToShared -> when (awaits) {
            Awaits.Network -> stringResource(R.string.needs_a_connection)
            Awaits.SignIn -> stringResource(R.string.sign_in_to_open)
            // It comes by itself, or the app says that it has to be updated.
            Awaits.Answers, Awaits.Update -> null
            null -> if (seen == SharedRoadmap.Missing) stringResource(R.string.no_roadmap_at_address) else null
        }
    }

    // It is the last row of the page, so what is said beneath it may lie below the edge.
    val place = remember { BringIntoViewRequester() }
    val isSyncing = awaits == Awaits.Answers
    LaunchedEffect(trouble, isSyncing) {
        withFrameNanos { }
        if (trouble != null || isSyncing) place.bringIntoView()
    }

    Column(Modifier.padding(top = Space.side).bringIntoViewRequester(place)) {
        ListRow(
            RowWords(stringResource(R.string.a_copied_link)),
            voice = RowVoice.Body,
            acts = RowActs(onPaste),
            lead = { Icon(painterResource(Design.drawable.content_paste), contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant) },
        )
        trouble?.let { RefusalLine(it, Modifier.padding(horizontal = Space.side)) }
        if (isSyncing) QuietLine(stringResource(R.string.still_syncing))
    }
}

// At the foot of the page, for as long as the link leads to a roadmap that a step can open only as a copy of the person's own.
@Composable
internal fun ForkFirst(link: PastedLink.ToShared, room: Roadmap, onChange: (PastedLink) -> Unit) {
    val work = room.work
    val seat = room.sharing
    val scope = rememberCoroutineScope()
    val fork = work.fork?.takeIf { it.copyId == link.copyId }
    var wasAskedOffline by rememberSaveable(link.roadmap, seat.isOffline) { mutableStateOf(false) }

    LaunchedEffect(fork) {
        when (val end = fork?.end) {
            is ForkEnd.Made -> onChange(PastedLink.Copied(end.copyId))
            ForkEnd.SignedOut -> {
                work.leaveFork()
                seat.onSignIn(SharingWish.Fork)
            }
            ForkEnd.Refused, ForkEnd.Unknown, null -> Unit
        }
    }

    fun ask() {
        if (seat.isOffline) {
            wasAskedOffline = true
            return
        }
        if (!seat.isSignedIn) return seat.onSignIn(SharingWish.Fork)

        scope.launch {
            val lastId = link.copyId.takeUnless { fork?.end == ForkEnd.Refused }
            val copyId = lastId ?: work.minted(RoadmapStore::newRoadmapId) ?: return@launch

            onChange(link.copy(copyId = copyId))
            work.fork(link.roadmap, copyId)
        }
    }

    val isUnderWay = fork != null && (fork.end == null || fork.end is ForkEnd.Made)
    if (isUnderWay) return Forking()

    val lacksNetwork = seat.isOffline && (wasAskedOffline || fork?.end == ForkEnd.Unknown)
    when {
        lacksNetwork -> RefusalLine(stringResource(R.string.forking_needs_connection), Modifier.padding(horizontal = Space.side))
        fork != null -> RefusalLine(stringResource(R.string.not_forked), Modifier.padding(horizontal = Space.side))
    }
    Button(stringResource(if (seat.isSignedIn) R.string.fork_roadmap else R.string.sign_in_to_fork), ::ask, Modifier.fillMaxWidth())
}

@Composable
internal fun Forking() = Button(stringResource(R.string.forking), onClick = {}, Modifier.fillMaxWidth(), state = ButtonState.Working)
