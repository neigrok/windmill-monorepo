package works.windmill.roadmap.sharing

import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch
import works.windmill.roadmap.R
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.SharingWish
import works.windmill.roadmap.kept.Fork
import works.windmill.roadmap.kept.ForkEnd
import works.windmill.roadmap.kept.RoadmapStore

// A copy of somebody else's roadmap as it is being made, and what stood against it the last time.
internal class Forking(val isUnderWay: Boolean, val trouble: Trouble?, val ask: () -> Unit) {
    // `asks` and `fork` tell one time from the next that a person was told the same.
    data class Trouble(@param:StringRes val words: Int, val asks: Int, val fork: Fork?)
}

// The copy has its name before it is asked for. Whoever asks holds on to that, since a copy is made once under each.
@Composable
internal fun forking(
    roadmap: String,
    copyId: String?,
    room: Roadmap,
    onAsked: (copyId: String) -> Unit,
    onMade: suspend (copyId: String) -> Unit,
): Forking {
    val work = room.work
    val seat = room.sharing
    val scope = rememberCoroutineScope()
    val fork = work.fork?.takeIf { it.copyId == copyId }
    var asksOffline by rememberSaveable(roadmap, seat.isOffline) { mutableIntStateOf(0) }

    LaunchedEffect(fork) {
        when (val end = fork?.end) {
            is ForkEnd.Made -> onMade(end.copyId)
            ForkEnd.SignedOut -> {
                work.leaveFork()
                seat.onSignIn(SharingWish.Fork)
            }
            ForkEnd.NoSource, ForkEnd.Refused, ForkEnd.Unknown, null -> Unit
        }
    }

    fun ask() {
        if (seat.isOffline) {
            asksOffline++
            return
        }
        if (!seat.isSignedIn) return seat.onSignIn(SharingWish.Fork)

        scope.launch {
            val lastId = copyId.takeUnless { fork?.end == ForkEnd.Refused }
            val name = lastId ?: work.minted(RoadmapStore::newRoadmapId) ?: return@launch

            onAsked(name)
            work.fork(roadmap, name)
        }
    }

    val isUnderWay = fork != null && (fork.end == null || fork.end is ForkEnd.Made)
    val lacksNetwork = seat.isOffline && (asksOffline > 0 || fork?.end == ForkEnd.Unknown)
    val trouble = when {
        isUnderWay -> null
        lacksNetwork -> R.string.forking_needs_connection
        fork?.end == ForkEnd.NoSource -> R.string.cannot_be_opened
        fork != null -> R.string.not_forked
        else -> null
    }
    return Forking(isUnderWay, trouble?.let { Forking.Trouble(it, asksOffline, fork) }, ::ask)
}
