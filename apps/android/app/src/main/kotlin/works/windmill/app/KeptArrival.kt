package works.windmill.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import works.windmill.app.account.SignInKeeper
import works.windmill.core.AccountProgress
import works.windmill.core.Arrival
import works.windmill.core.LaneName
import works.windmill.shell.BringingBack
import works.windmill.shell.Room
import works.windmill.shell.RoomBack

// Leads whoever stands at Where to start? after a sign-in to what comes back, and from there into their room.
@Composable
fun FollowArrival(signIn: SignInKeeper, pages: Pages, enter: (Room) -> Unit) {
    val arrivals = signIn.arrivals
    val account = signIn.account

    val isAtTheStart = pages.standAt(Page.WhereToStart)
    // A sign-in that began and ended while no screen was drawn leaves the progress as it was, so who is signed in counts too.
    LaunchedEffect(isAtTheStart, account.progress, account.account) {
        if (isAtTheStart && account.progress == AccountProgress.Rests) arrivals.begin()
    }

    // Whoever went into a room by themselves meanwhile stays there.
    val opening = arrivals.opening
    val isComing = opening != null || arrivals.arrival != null
    val isLed = isAtTheStart || pages.standAt(Page.BringingBack)
    LaunchedEffect(opening, isComing, isLed) {
        when {
            !isComing -> Unit
            !isLed -> arrivals.follow()
            opening == null -> pages.replaceAll(Page.BringingBack)
            else -> {
                enter(opening.room)
                arrivals.follow()
            }
        }
    }
}

// Android may have ended the app on this page. What came is here all the same, and its person chooses a room.
@Composable
fun KeptArrival(signIn: SignInKeeper, pages: Pages) {
    val arrivals = signIn.arrivals
    LaunchedEffect(Unit) { if (arrivals.arrival == null) pages.replaceAll(Page.WhereToStart) }

    // While the room comes in over it, it shows what it showed last.
    val last = remember { arrayOfNulls<Arrival>(1) }
    arrivals.arrival?.let { last[0] = it }
    last[0]?.let { BringingBack(it.step.room.room, it.rooms, signIn.account.signInDoor) }
}

private val Arrival.rooms: List<RoomBack>
    get() = rows.map { RoomBack(it.lane.room, it.landed.toInt(), it.total.toInt(), it.isWhole) }.sortedBy { it.room }

private val LaneName.room: Room
    get() = when (this) {
        LaneName.JOURNAL -> Room.Journal
        LaneName.GYM -> Room.Gym
        LaneName.ROADMAP -> Room.Roadmap
    }
