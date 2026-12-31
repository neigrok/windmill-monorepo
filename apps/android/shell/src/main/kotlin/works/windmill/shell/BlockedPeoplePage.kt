package works.windmill.shell

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleStartEffect
import java.time.LocalDate
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.SnackbarPlace
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.UnreadPage
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.design.words.Dates

// More are asked for while so many of those who are here lie below.
private const val READS_AHEAD = 10

// Somebody whom the account has blocked. Nobody is told who that is, so the roadmap that they were blocked by stands for
// them, without a title where it is not public now.
data class BlockedPerson(val roadmap: String, val title: String?, val since: LocalDate)

sealed interface BlockedPeople {
    data object OnTheirWay : BlockedPeople

    data class Unread(val onTryAgain: () -> Unit) : BlockedPeople

    // The one blocked last stands first. `count` is of them all, also of those who are not here yet.
    class Known(
        val people: List<BlockedPerson>,
        val count: Int,
        val leaving: Set<String>,
        val onUnblock: (roadmap: String) -> Unit,
        val onMore: () -> Unit,
    ) : BlockedPeople
}

// The way to them, for as long as there is one.
class BlockedDoor(val count: Int, val onOpen: () -> Unit)

@Composable
fun BlockedPeoplePage(blocked: BlockedPeople, dates: Dates, snacks: SnackbarHostState, onBack: () -> Unit) = PageColumn(
    bar = { TopBar(stringResource(R.string.blocked_people), lead = { BackButton(onBack) }) },
    snackbar = { SnackbarPlace(snacks) },
) { inside ->
    val inTheMiddle = @Composable { content: @Composable () -> Unit ->
        Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) { content() }
    }

    when (blocked) {
        BlockedPeople.OnTheirWay -> inTheMiddle { LoadingPage() }
        is BlockedPeople.Unread -> inTheMiddle { UnreadPage(stringResource(R.string.could_not_load), blocked.onTryAgain) }
        is BlockedPeople.Known ->
            if (blocked.people.isEmpty()) {
                inTheMiddle { StatePage(Design.drawable.block, stringResource(R.string.nobody_is_blocked)) }
            } else {
                People(blocked, dates, inside)
            }
    }
}

@Composable
private fun People(blocked: BlockedPeople.Known, dates: Dates, inside: PaddingValues) {
    val people = blocked.people
    val scroll = rememberLazyListState()
    val lastInSight = scroll.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0
    val wantsMore = people.size < blocked.count && lastInSight + READS_AHEAD >= people.size

    // Those who did not come are asked for once more as somebody comes back.
    LifecycleStartEffect(wantsMore, people.size) {
        if (wantsMore) blocked.onMore()
        onStopOrDispose { }
    }

    LazyColumn(
        Modifier.fillMaxSize().padding(inside),
        scroll,
        contentPadding = PaddingValues(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group),
    ) {
        item("whose") {
            Text(
                stringResource(R.string.who_blocked_people_are),
                Modifier.padding(start = Space.side, end = Space.side, bottom = Space.line),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }

        itemsIndexed(people, key = { _, person -> person.roadmap }) { at, person ->
            PersonRow(
                person,
                RowPlace.at(at, people.size),
                dates,
                isLeaving = person.roadmap in blocked.leaving,
                onUnblock = { blocked.onUnblock(person.roadmap) },
                Modifier.animateItem().padding(bottom = RowGap),
            )
        }
    }
}

// In large text the button stands under the words, which have the whole width.
@Composable
private fun PersonRow(
    person: BlockedPerson,
    place: RowPlace,
    dates: Dates,
    isLeaving: Boolean,
    onUnblock: () -> Unit,
    modifier: Modifier,
) {
    val words = RowWords(person.title ?: stringResource(R.string.roadmap_not_public_now), second = dates.spoken(person.since))
    val unblock = @Composable {
        Button(
            stringResource(Design.string.unblock),
            onUnblock,
            style = ButtonStyle.Neutral,
            size = ButtonSize.Small,
            state = if (isLeaving) ButtonState.Working else ButtonState.Enabled,
        )
    }

    if (!largeText) return ListRow(words, modifier, RowVoice.Body, place, trail = unblock)

    ListRow(place, modifier, RowVoice.Body) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
            Text(words.title, style = MaterialTheme.typography.bodyLarge)
            Text(
                words.second.orEmpty(),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
            unblock()
        }
    }
}
