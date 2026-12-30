package works.windmill.app

import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.lifecycleScope
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.Whose
import works.windmill.core.BlockedRoadmap
import works.windmill.design.R as Design
import works.windmill.design.words.rememberDates
import works.windmill.roadmap.kept.BlockEnd
import works.windmill.shell.BlockedPeople
import works.windmill.shell.BlockedPeoplePage
import works.windmill.shell.BlockedPerson

// They may be blocked or unblocked on another device, so they are read as somebody comes and as they come back.
@Composable
fun KeptBlockedPeople(keeper: BlockedPeopleKeeper, account: AccountKeeper, pages: Pages) {
    val scope = rememberCoroutineScope()
    val snacks = remember { SnackbarHostState() }
    LookAgain(account)
    // Whoever's session has ended signs in again in You.
    val hasEnded = account.whose == Whose.Phones || account.person?.isPaused == true
    if (hasEnded && !account.hasLeft) LaunchedEffect(Unit) { pages.back() }
    val person = account.person ?: return

    LifecycleStartEffect(keeper, person) {
        val reading = lifecycleScope.launch { keeper.read(person) }
        onStopOrDispose { reading.cancel() }
    }

    val outcome = keeper.unblocks.outcome
    val trouble = when (outcome?.end) {
        BlockEnd.Done, null -> null
        BlockEnd.NoConnection -> stringResource(Design.string.this_needs_a_connection)
        BlockEnd.SignedOut, BlockEnd.NoRoom, BlockEnd.NotDone -> stringResource(Design.string.not_unblocked)
    }
    LaunchedEffect(outcome) {
        if (outcome == null) return@LaunchedEffect

        keeper.unblocks.take(outcome)
        if (trouble != null) scope.launch { snacks.showSnackbar(trouble) }
    }

    val known = keeper.known(person)
    BlockedPeoplePage(
        when {
            known != null -> BlockedPeople.Known(
                known.roadmaps.map(::shown),
                known.count.toInt(),
                leaving = keeper.unblocks.underWay.toSet(),
                onUnblock = keeper::unblock,
                onMore = { scope.launch { keeper.readMore(person) } },
            )
            keeper.isUnread -> BlockedPeople.Unread(
                onTryAgain = {
                    keeper.forget()
                    scope.launch { keeper.read(person) }
                },
            )
            else -> BlockedPeople.OnTheirWay
        },
        rememberDates(LocalDate.now()),
        snacks,
        onBack = pages::back,
    )
}

private fun shown(blocked: BlockedRoadmap): BlockedPerson {
    val since = Instant.ofEpochMilli(blocked.blockedAtMs.toLong()).atZone(ZoneId.systemDefault()).toLocalDate()

    return BlockedPerson(blocked.id, blocked.title, since)
}
