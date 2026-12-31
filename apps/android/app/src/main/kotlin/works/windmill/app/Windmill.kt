package works.windmill.app

import android.app.UiModeManager
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.DeletionKeeper
import works.windmill.app.account.PlanKeeper
import works.windmill.app.account.RestoreKeyKeeper
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.SignInMethodsKeeper
import works.windmill.app.account.Whose
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.outside.Way
import works.windmill.design.bars.underButtons
import works.windmill.design.pages.PageStack
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.shell.AboutWindmill
import works.windmill.shell.Appearance
import works.windmill.shell.Introduction
import works.windmill.shell.Room
import works.windmill.shell.RoomMenu
import works.windmill.shell.SignInOffer
import works.windmill.shell.WhereToStart
import works.windmill.shell.YouPage

// The whole app on the screen: each page in its own colours, as light as a person wants them, and the ways from one to
// another. A `way` from outside the app leads into its room, and the room follows it to its end, or it is a link, which is
// followed once its page is open. Without a `signIn` the phone's rooms are all there is. What a person who signs out leaves
// in the rooms goes by `onLeft`.
@Composable
fun Windmill(
    pages: Pages,
    remembered: Remembered,
    journal: @Composable (menu: @Composable () -> Unit) -> Unit,
    gym: @Composable (menu: @Composable () -> Unit) -> Unit,
    roadmap: @Composable (menu: @Composable () -> Unit) -> Unit,
    ofLink: @Composable (address: String, onClose: () -> Unit, onLeave: () -> Unit) -> Unit = { _, _, _ -> },
    way: Way? = null,
    onLinkOpen: () -> Unit = {},
    signIn: SignInKeeper? = null,
    aiAnswers: AiAnswersKeeper? = null,
    signInMethods: SignInMethodsKeeper? = null,
    deletion: DeletionKeeper? = null,
    plans: PlanKeeper? = null,
    blocked: BlockedPeopleKeeper? = null,
    restoreKey: RestoreKeyKeeper? = null,
    onLeft: () -> Unit = {},
) {
    val appearance = remembered.appearance
    AndroidWears(appearance)
    // Above the pages, for a room that another one takes the place of has none.
    val rooms = rememberRoomsAsLeft()

    fun enter(room: Room) {
        pages.replaceAll(Page.InRoom(room))
        remembered.entered(room)
    }

    // Nobody stands in an account that is deleted, though the phone could not let go of it yet. Its person reads that first.
    val account = signIn?.account
    val isDeleted = account?.closedUntil != null
    LaunchedEffect(isDeleted) { if (isDeleted) pages.replaceAll(Page.AccountDeleted) }

    // Whoever left finds the way in, as on a phone that nobody has signed in to.
    LaunchedEffect(account?.hasLeft) {
        if (account?.hasLeft != true) return@LaunchedEffect

        remembered.left()
        rooms.forget()
        onLeft()
        if (!isDeleted) pages.replaceAll(Page.WhereToStart)
        account.followLeaving()
    }

    LaunchedEffect(way) {
        when (way) {
            is Way.IntoRoom -> if (!isDeleted) enter(way.room)
            is Way.ByLink -> {
                if (!isDeleted) pages.open(Page.OfLink(way.address, way.isFromOtherApp))
                onLinkOpen()
            }
            null -> Unit
        }
    }

    LaunchedEffect(pages.all.last()) { deletion?.standOn(pages.all.last()) }

    WindmillTheme(Palette.Shell, appearance.dark) {
        PageStack(pages.all, onBack = pages::back) { page ->
            WindmillTheme(page.palette) {
                Box(Modifier.fillMaxSize().underButtons()) {
                    when (page) {
                        Page.Introduction -> Introduction(
                            onDone = {
                                pages.replaceAll(Page.WhereToStart)
                                remembered.introductionSeen()
                            },
                        )
                        Page.WhereToStart -> WhereToStart(onRoom = ::enter, onSignIn = signIn?.wayBack)
                        Page.BringingBack -> signIn?.let { KeptArrival(it.arrivals, pages) }
                        is Page.InRoom -> InRoom(
                            page.room,
                            rooms,
                            account,
                            restoreKey,
                            onRoom = ::enter,
                            onYou = { pages.open(Page.You) },
                            journal,
                            gym,
                            roadmap,
                        )
                        is Page.OfLink -> {
                            val close = { pages.close(page) }
                            ofLink(page.address, close, if (page.isFromOtherApp) wayToOtherApp(onGone = close) else close)
                        }
                        Page.You ->
                            if (signIn != null) {
                                KeptYou(signIn, pages, appearance, remembered::choose, aiAnswers, plans, blocked)
                            } else {
                                YouPage(
                                    appearance,
                                    onAppearance = remembered::choose,
                                    onAbout = { pages.open(Page.AboutWindmill) },
                                    onBack = pages::back,
                                )
                            }
                        Page.AboutWindmill -> AboutWindmill(onBack = pages::back)
                        Page.Account -> signIn?.let { kept ->
                            KeptAccount(kept, pages, signInMethods, onDelete = deletion?.let { { pages.open(Page.DeleteAccount) } })
                        }
                        Page.Plan -> if (account != null && plans != null) KeptPlan(plans, account, pages)
                        Page.BlockedPeople -> if (account != null && blocked != null) KeptBlockedPeople(blocked, account, pages)
                        Page.DeleteAccount -> if (signIn != null && deletion != null && plans != null) KeptDeletion(signIn, deletion, plans, pages)
                        Page.AccountDeleted -> account?.let { KeptAccountDeleted(it, pages) }
                        Page.AiServices -> if (account != null && aiAnswers != null) KeptAiServices(aiAnswers, account, pages)
                        Page.EmailAddress -> signIn?.let { KeptAddressPage(it, pages) }
                        is Page.EmailCode -> signIn?.let { KeptCodePage(page.address, it, pages) }
                    }
                }
            }
        }

        signIn?.let {
            KeptSignIn(it, pages)
            FollowArrival(it, pages, ::enter)
            val isAnotherAsked = it.asks || signInMethods?.asks == true || deletion?.asks == true
            Box(Modifier.fillMaxSize().underButtons()) { KeptUpdate(it.update, it.account.person != null, isAnotherAsked) }
        }
    }
}

// Back leads to the app that lies behind this one, as whatever else is done with the page. What was looked at is closed
// once nobody sees it, or as the person is back: Android may stop an app long after they left it, or not at all.
@Composable
private fun wayToOtherApp(onGone: () -> Unit): () -> Unit {
    val activity = requireNotNull(LocalActivity.current)
    var isLeaving by remember { mutableStateOf(false) }

    val leave = {
        isLeaving = activity.moveTaskToBack(true)
        if (!isLeaving) onGone()
    }
    val endLeaving = {
        if (isLeaving) {
            isLeaving = false
            onGone()
        }
    }
    BackHandler(onBack = leave)
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { endLeaving() }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { endLeaving() }

    return leave
}

// Whoever is signed in, or on their way, is not asked to sign in again.
private val SignInKeeper.wayBack: (() -> Unit)?
    get() = when (account.whose) {
        Whose.Phones, null -> ({ offer(SignInOffer.PickUp) }).takeIf { !account.isJoining }
        is Whose.Persons -> null
    }

private val Page.palette: Palette
    get() = when (this) {
        is Page.InRoom -> room.palette
        is Page.OfLink -> Room.Roadmap.palette
        Page.Introduction,
        Page.WhereToStart,
        Page.BringingBack,
        Page.You,
        Page.AboutWindmill,
        Page.Account,
        Page.Plan,
        Page.AiServices,
        Page.BlockedPeople,
        Page.DeleteAccount,
        Page.AccountDeleted,
        Page.EmailAddress,
        is Page.EmailCode,
        -> Palette.Shell
    }

// What Android draws itself is as light as the app: the clock and the buttons over a page and, from Android 12 on, the
// next splash.
@Composable
private fun AndroidWears(appearance: Appearance) {
    val activity = requireNotNull(LocalActivity.current)
    val dark = appearance.dark

    LaunchedEffect(dark) {
        val bars = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
        bars.isAppearanceLightStatusBars = !dark
        bars.isAppearanceLightNavigationBars = !dark
    }

    LaunchedEffect(appearance) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val mode = when (appearance) {
                Appearance.Light -> UiModeManager.MODE_NIGHT_NO
                Appearance.Dark -> UiModeManager.MODE_NIGHT_YES
                Appearance.System -> UiModeManager.MODE_NIGHT_AUTO
            }
            activity.getSystemService(UiModeManager::class.java).setApplicationNightMode(mode)
        }
    }
}

@Composable
private fun InRoom(
    room: Room,
    rooms: RoomsAsLeft,
    account: AccountKeeper?,
    restoreKey: RestoreKeyKeeper?,
    onRoom: (Room) -> Unit,
    onYou: () -> Unit,
    journal: @Composable (menu: @Composable () -> Unit) -> Unit,
    gym: @Composable (menu: @Composable () -> Unit) -> Unit,
    roadmap: @Composable (menu: @Composable () -> Unit) -> Unit,
) {
    var menuOpen by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(menuOpen) { if (menuOpen) account?.look() }

    val isPaused = account?.person?.isPaused == true && restoreKey?.mayOpen != true
    val menu = @Composable {
        RoomMenu(room, menuOpen, onOpen = { menuOpen = it }, onRoom, onYou, isPaused)
    }

    rooms.Standing(room) {
        when (room) {
            Room.Journal -> journal(menu)
            Room.Gym -> gym(menu)
            Room.Roadmap -> roadmap(menu)
        }
    }
}
