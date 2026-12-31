package works.windmill.roadmap.cover

import androidx.annotation.StringRes
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.SnackbarPlace
import works.windmill.design.pages.PageStack
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.roadmap.BoardGroup
import works.windmill.roadmap.ListInSight
import works.windmill.roadmap.OpenPages
import works.windmill.roadmap.R
import works.windmill.roadmap.Roadmap
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoadmapRoom
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.SharingWish
import works.windmill.roadmap.board.BoardReading
import works.windmill.roadmap.board.FollowingMap
import works.windmill.roadmap.board.Middle
import works.windmill.roadmap.board.OnItsWay
import works.windmill.roadmap.board.ReadersStepActs
import works.windmill.roadmap.board.Unread
import works.windmill.roadmap.kept.Awaits
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Opening
import works.windmill.roadmap.kept.RoadmapLink
import works.windmill.roadmap.rememberTelling
import works.windmill.roadmap.sharing.forking

// How long the person's own roadmaps are waited for before one that is not among them counts as somebody else's.
private val LONGEST_WAIT_FOR_OWN = 10.seconds

// How long a copy that is made is waited for.
private val LONGEST_ARRIVAL = 15.seconds

private sealed interface CoverPlace {
    data object Views : CoverPlace

    data class Group(val group: BoardGroup) : CoverPlace

    data class Step(val step: String) : CoverPlace
}

// Where an address leads, once that is known.
private class Leads(val to: RoadmapLink?)

// What stands at an address of the site: the room itself where the roadmap is the person's own, and else somebody's roadmap
// to look at. One that is no roadmap's says so. Whoever is done with it goes by `onLeave` to what they came from.
@Composable
fun LinkedRoadmap(address: String, room: Roadmap?, onClose: () -> Unit, onLeave: () -> Unit = onClose) {
    val lead = @Composable { CloseButton(onClose) }
    val leads by produceState<Leads?>(null, address, room == null) {
        if (room != null) value = Leads(room.work.store.shared.addressed(address))
    }

    val known = leads
    if (room == null || known == null) return CoverPage(lead) { LoadingPage() }
    if (known.to == null) return CoverPage(lead) { CannotOpen(onSignIn = null) }

    LinkedRoadmap(known.to, room, lead, onLeave)
}

@Composable
private fun LinkedRoadmap(link: RoadmapLink, room: Roadmap, lead: @Composable () -> Unit, onLeave: () -> Unit) {
    // Once it was the person's own it is not somebody else's again, even if they delete it there.
    var kept by rememberSaveable { mutableStateOf<String?>(null) }
    val own = kept ?: room.roadmaps.root(link.roadmap)
    LaunchedEffect(own) { kept = own }

    var waits by rememberSaveable { mutableStateOf(true) }
    ListInSight(room)

    own?.let { roadmap ->
        val trail = listOfNotNull(link.step.takeIf { roadmap == link.roadmap })
        return RoadmapRoom(lead, room, start = OpenPages(roadmap, trail = trail))
    }
    if (waits && room.roadmaps.awaits == Awaits.Answers) {
        LaunchedEffect(Unit) {
            delay(LONGEST_WAIT_FOR_OWN)
            waits = false
        }
        return CoverPage(lead) { LoadingPage() }
    }

    val snacks = remember { SnackbarHostState() }
    val blocking = blocking(link.roadmap, room, rememberTelling(snacks), onLeave)
    if (blocking.stands) return CoverPage(lead, snacks) { BlockedPage(blocking) }

    BlockQuestion(blocking)
    Cover(link, room, blocking, lead, snacks, onOwn = { kept = it })
}

@Composable
private fun Cover(
    link: RoadmapLink,
    room: Roadmap,
    blocking: Blocking,
    lead: @Composable () -> Unit,
    snacks: SnackbarHostState,
    onOwn: (roadmap: String) -> Unit,
) {
    val shared = room.work.store.shared
    val pages = rememberSaveable(saver = RoadmapPages.Saver) { RoadmapPages(OpenPages(link.roadmap, isGraph = true)) }
    val open = pages.open

    val reading = remember { BoardReading() }
    var opening by remember { mutableStateOf<Opening?>(null) }
    LaunchedEffect(shared, reading.tries) {
        opening = null
        shared.seenWithProgress(link.roadmap).collect { opening = it }
    }
    LaunchedEffect(opening, open.query) { opening?.let { reading.read(it, open.query) } }
    reading.FollowingMap(open.isGraph)

    val door = forkDoor(link.roadmap, room, rememberTelling(snacks), onOwn)
    var isReporting by rememberSaveable { mutableStateOf(false) }
    ReportQuestion(link.roadmap, room, isReporting, onClose = { isReporting = false }, snacks)

    // As somebody is blocked the service closes their roadmap, which may come here before its answer does.
    val roadmap = when (val stands = reading.opening) {
        is Opening.Read -> stands.roadmap
        else -> return CoverPage(lead, snacks) {
            if (blocking.isUnderWay) LoadingPage() else NotOpen(link.roadmap, stands, room, reading::tryAgain, blocking.onHeard)
        }
    }

    var isStepFollowed by rememberSaveable { mutableStateOf(link.step == null) }
    LaunchedEffect(roadmap) {
        val step = link.step.takeUnless { isStepFollowed } ?: return@LaunchedEffect
        isStepFollowed = true
        if (roadmap.page(step) != null) pages.visit(step)
    }

    val acts = ReadersStepActs(door.takeUnless { roadmap.isSubtree }, pages)
    // Until all of the person's own are known, this may be one of them.
    val objections = Objections(onReport = { isReporting = true }, blocking.onAsk).takeIf { room.roadmaps.awaits == null }
    CoverPages(roadmap, reading, acts, objections, pages, room, lead, snacks)
}

@Composable
private fun CoverPages(
    roadmap: OpenRoadmap,
    reading: BoardReading,
    acts: ReadersStepActs,
    objections: Objections?,
    pages: RoadmapPages,
    room: Roadmap,
    lead: @Composable () -> Unit,
    snacks: SnackbarHostState,
) {
    val open = pages.open
    val snackbar = @Composable { SnackbarPlace(snacks) }
    val noLink = stringResource(Design.string.nothing_opens_link)
    val tell = rememberTelling(snacks)

    PageStack(
        pages = buildList {
            add(CoverPlace.Views)
            open.group?.let { add(CoverPlace.Group(it)) }
            for (step in open.trail) add(CoverPlace.Step(step))
        },
        onBack = { if (open.trail.isNotEmpty()) pages.leaveStep() else pages.closeGroup() },
    ) { place ->
        when (place) {
            CoverPlace.Views -> CoverBoard(roadmap, reading, acts, objections, pages, room.clock, lead, snackbar)
            is CoverPlace.Group -> CoverGroup(place.group, roadmap, reading, acts, pages, room.clock, snackbar)
            is CoverPlace.Step -> ReadStepPage(place.step, roadmap, acts, pages, onNothingOpens = { tell(noLink) }, snackbar)
        }
    }
}

// The copy takes the place of what it was made from, once it is among the person's roadmaps.
@Composable
private fun forkDoor(roadmap: String, room: Roadmap, tell: (String) -> Unit, onOwn: (roadmap: String) -> Unit): ForkDoor {
    var copyId by rememberSaveable { mutableStateOf<String?>(null) }
    val now by rememberUpdatedState(room)
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    val forking = forking(
        roadmap,
        copyId,
        room,
        onAsked = { copyId = it },
        // Nothing arrives on a page that is not drawn, so its person's time away does not count.
        onMade = { made ->
            lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                val arrived = withTimeoutOrNull(LONGEST_ARRIVAL) { snapshotFlow { now.roadmaps.root(made) }.filterNotNull().first() }
                room.work.leaveFork()
                arrived?.let(onOwn)
            }
        },
    )
    forking.trouble?.let { trouble ->
        val words = stringResource(trouble.words)
        LaunchedEffect(trouble) { tell(words) }
    }

    return ForkDoor(forking.isUnderWay, forking.ask)
}

@Composable
private fun CoverPage(
    lead: @Composable () -> Unit,
    snacks: SnackbarHostState = remember { SnackbarHostState() },
    content: @Composable () -> Unit,
) = RoomPage(bar = { TopBar(lead = lead) }, snackbar = { SnackbarPlace(snacks) }) { inside -> Middle(inside) { content() } }

// Whoever is signed out may have one that is their own alone.
@Composable
private fun NotOpen(roadmap: String, opening: Opening?, room: Roadmap, onTryAgain: () -> Unit, onBlocked: () -> Unit) {
    val seat = room.sharing
    val signIn = { seat.onSignIn(SharingWish.Open) }.takeIf { !seat.isSignedIn }

    when (opening) {
        is Opening.Read, null -> LoadingPage()
        is Opening.OnItsWay -> when (opening.awaits) {
            Awaits.Answers, Awaits.Network -> OnItsWay(opening.awaits, isOneRoadmap = true)
            Awaits.SignIn -> CannotOpen(signIn)
            Awaits.Update -> CannotOpen(onSignIn = null, words = R.string.update_to_continue)
        }
        Opening.Unread -> Unread(onTryAgain)
        Opening.Gone -> if (seat.isSignedIn) Closed(roadmap, room, onBlocked) else CannotOpen(signIn)
    }
}

// It is closed to this account, which may have blocked the person who made it.
@Composable
private fun Closed(roadmap: String, room: Roadmap, onBlocked: () -> Unit) {
    val shared = room.work.store.shared
    var isHeard by remember { mutableStateOf(false) }

    LaunchedEffect(roadmap) {
        if (shared.isBlocked(roadmap)) onBlocked() else isHeard = true
    }
    if (isHeard) CannotOpen(onSignIn = null) else LoadingPage()
}

@Composable
private fun CannotOpen(onSignIn: (() -> Unit)?, @StringRes words: Int = R.string.private_or_moved) = StatePage(
    Design.drawable.map,
    stringResource(R.string.cannot_be_opened),
    words = stringResource(words),
    button = onSignIn?.let { { Button(stringResource(R.string.share_sign_in), it) } },
)
