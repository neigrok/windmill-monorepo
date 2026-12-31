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
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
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
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.LeadsBack
import works.windmill.roadmap.kept.Openable
import works.windmill.roadmap.kept.Opening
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
            val roadmap = words?.let { shared.addressed(it) }?.roadmap ?: return Nowhere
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
internal fun CopiedLinkRow(link: PastedLink?, seen: Opening?, onPaste: () -> Unit) {
    val awaits = (seen as? Opening.OnItsWay)?.awaits
    val trouble = when (link) {
        null, is PastedLink.Copied -> null
        PastedLink.Nowhere -> stringResource(R.string.no_roadmap_at_address)
        is PastedLink.ToOwn -> link.leadsBack?.let { leadsBackWords(it) }
        is PastedLink.ToShared -> when (awaits) {
            Awaits.Network -> stringResource(R.string.needs_a_connection)
            Awaits.SignIn -> stringResource(R.string.sign_in_to_open)
            // It comes by itself, or the app says that it has to be updated.
            Awaits.Answers, Awaits.Update -> null
            null -> when (seen) {
                Opening.Gone -> stringResource(R.string.no_roadmap_at_address)
                Opening.Unread -> stringResource(R.string.roadmap_not_loaded)
                is Opening.Read, is Opening.OnItsWay, null -> null
            }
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
    val forking = forking(
        link.roadmap,
        link.copyId,
        room,
        onAsked = { onChange(link.copy(copyId = it)) },
        onMade = { onChange(PastedLink.Copied(it)) },
    )
    if (forking.isUnderWay) return ForkUnderWay()

    // Each time that it fails is a line of its own, so TalkBack says that too.
    forking.trouble?.let { trouble ->
        key(trouble) { RefusalLine(stringResource(trouble.words), Modifier.padding(horizontal = Space.side)) }
    }
    val words = if (room.sharing.isSignedIn) R.string.fork_roadmap else R.string.sign_in_to_fork
    Button(stringResource(words), forking.ask, Modifier.fillMaxWidth())
}

@Composable
internal fun ForkUnderWay() = Button(stringResource(R.string.forking), onClick = {}, Modifier.fillMaxWidth(), state = ButtonState.Working)
