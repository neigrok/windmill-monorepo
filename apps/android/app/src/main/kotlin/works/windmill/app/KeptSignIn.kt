package works.windmill.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.lifecycleScope
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.Person
import works.windmill.app.account.Reached
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.SignInMethodsKeeper
import works.windmill.app.account.Whose
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.core.AccountAction
import works.windmill.core.AccountProgress
import works.windmill.core.AccountScreen
import works.windmill.core.AccountWaiting
import works.windmill.core.AppEvent
import works.windmill.core.JoinChoice
import works.windmill.core.LeaveAnswer
import works.windmill.core.Provider
import works.windmill.core.UnsentCount
import works.windmill.shell.AccountPage
import works.windmill.shell.AddressPage
import works.windmill.shell.AiServicesDoor
import works.windmill.shell.Appearance
import works.windmill.shell.BrokenStoreQuestion
import works.windmill.shell.CodePage
import works.windmill.shell.GoogleInUse
import works.windmill.shell.JoinQuestion
import works.windmill.shell.Leaving
import works.windmill.shell.Owner
import works.windmill.shell.Paused
import works.windmill.shell.RemoveQuestion
import works.windmill.shell.SignInOffer
import works.windmill.shell.SignOutQuestion
import works.windmill.shell.SignInSheet
import works.windmill.shell.SignInStand
import works.windmill.shell.SignInWays
import works.windmill.shell.UnfinishedSignIn
import works.windmill.shell.YouPage

// What of the way in stands over every page, and the steps from one of its pages to the next.
@Composable
fun KeptSignIn(signIn: SignInKeeper, pages: Pages) {
    val account = signIn.account

    val page = pages.all.last()
    LaunchedEffect(page) { signIn.standOn(page) }

    LaunchedEffect(signIn.reached) {
        when (val reached = signIn.reached) {
            is Reached.Code -> pages.open(Page.EmailCode(reached.address))
            Reached.End -> {
                pages.leaveSignIn()
                if (account.standsBeforeItsEnd != null) pages.open(Page.You)
            }
            null -> return@LaunchedEffect
        }
        signIn.follow()
    }

    val offered = if (signIn.offer == SignInOffer.Again) AccountScreen.ROOM_SIGN_IN else AccountScreen.KEEP
    if (signIn.isOffering) Viewed(signIn, offered)
    SignInSheet(
        signIn.offer,
        signIn.isOffering,
        signIn.isOffline,
        onEmail = {
            signIn.choose(offered, AccountAction.EMAIL)
            signIn.lowerOffer()
            pages.open(Page.EmailAddress)
        },
        onClose = {
            signIn.choose(offered, AccountAction.CLOSE)
            signIn.declineOffer()
        },
        address = account.person?.email.orEmpty(),
    )

    // They stand over whatever page is there, so a question that was cut short is asked again.
    if (!signIn.update.stands) {
        (account.progress as? AccountProgress.Asks)?.let { KeptJoinQuestion(signIn, it) }
        account.stores.asked?.let { BrokenStoreQuestion(it, account.stores::setAside, account.stores::leave) }
    }

    if (account.standsBeforeItsEnd == SignInStand.NewerAppAlone) LaunchedEffect(Unit) { signIn.update.noticeAtSignIn() }
}

// Whether a question or a sheet of the way in waits for its person already.
val SignInKeeper.asks: Boolean
    get() = isOffering || account.stores.asked != null || when (account.progress) {
        is AccountProgress.Asks, is AccountProgress.AsksToLeave -> true
        is AccountProgress.Rests,
        is AccountProgress.Waits,
        is AccountProgress.Taken,
        is AccountProgress.Shut,
        is AccountProgress.Failed,
        is AccountProgress.Greets,
        is AccountProgress.Forgets,
        is AccountProgress.Sends,
        is AccountProgress.Clears,
        null,
        -> false
    }

// A discard that was not said twice is forgotten with the question.
@Composable
private fun KeptJoinQuestion(signIn: SignInKeeper, asks: AccountProgress.Asks) {
    var isDiscarding by remember(asks) { mutableStateOf(false) }
    val screen = if (isDiscarding) AccountScreen.DISCARD_ADOPTION else AccountScreen.ADOPTION
    Viewed(signIn, screen)

    JoinQuestion(
        asks.asked,
        asks.joining,
        isDiscarding,
        onAdd = {
            signIn.choose(screen, AccountAction.ADD)
            signIn.account.answer(JoinChoice.ADD)
        },
        onDiscarding = {
            signIn.choose(screen, if (it) AccountAction.DISCARD else AccountAction.CANCEL)
            isDiscarding = it
        },
        onDiscard = {
            signIn.choose(screen, AccountAction.DISCARD)
            signIn.account.answer(JoinChoice.DISCARD)
        },
        onCancel = {
            signIn.choose(screen, AccountAction.CANCEL)
            signIn.account.turnAway()
        },
    )
}

@Composable
fun KeptAddressPage(signIn: SignInKeeper, pages: Pages) {
    Viewed(signIn, AccountScreen.ADDRESS)

    AddressPage(
        isSending = signIn.isUnderWay,
        signIn.refusal,
        onSend = signIn::send,
        onBack = {
            signIn.choose(AccountScreen.ADDRESS, AccountAction.BACK)
            pages.back()
        },
        known = signIn.account.person?.email.orEmpty(),
    )
}

@Composable
fun KeptCodePage(address: String, signIn: SignInKeeper, pages: Pages) {
    Viewed(signIn, AccountScreen.CODE)

    CodePage(
        address,
        signIn.resendsIn,
        isChecking = signIn.isUnderWay,
        signIn.refusal,
        onCode = { signIn.typeCode(address, it) },
        onDone = signIn::checkAgain,
        onResend = {
            signIn.choose(AccountScreen.CODE, AccountAction.RESEND)
            signIn.sendAgain(address)
        },
        onChange = {
            signIn.choose(AccountScreen.CODE, AccountAction.CHANGE_EMAIL)
            pages.back()
        },
        onBack = {
            signIn.choose(AccountScreen.CODE, AccountAction.BACK)
            pages.back()
        },
    )
}

@Composable
fun KeptYou(
    signIn: SignInKeeper,
    pages: Pages,
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    aiAnswers: AiAnswersKeeper? = null,
) {
    val account = signIn.account
    val stand = account.standsBeforeItsEnd
    val context = LocalContext.current
    Viewed(signIn, AccountScreen.YOU)
    if (stand != null) Viewed(signIn, AccountScreen.AUTH_PENDING)

    // The stores go on sending while a person looks.
    LifecycleStartEffect(account) {
        val looking = lifecycleScope.launch {
            while (true) {
                account.look()
                delay(1.seconds)
            }
        }
        onStopOrDispose { looking.cancel() }
    }

    YouPage(
        appearance,
        onAppearance,
        onAbout = { pages.open(Page.AboutWindmill) },
        onBack = pages::back,
        owner = when (val whose = account.whose) {
            is Whose.Persons -> Owner.Person(
                whose.person.name,
                whose.person.email,
                account.isBackedUp,
                onAccount = { pages.open(Page.Account) },
                paused = Paused {
                    signIn.choose(AccountScreen.YOU, AccountAction.SIGN_IN)
                    signIn.offer(SignInOffer.Again)
                }.takeIf { whose.person.isPaused },
            )
            // One sign-in is brought to its end before another begins.
            Whose.Phones, null -> Owner.Phone(
                onEmail = {
                    signIn.choose(AccountScreen.YOU, AccountAction.EMAIL)
                    pages.open(Page.EmailAddress)
                }.takeIf { stand == null },
            )
        },
        isOffline = signIn.isOffline,
        onUpdate = { signIn.update.getUpdate(context::openStore) }.takeIf { signIn.update.isNeeded },
        unfinished = stand?.let {
            UnfinishedSignIn(
                stand = if (it == SignInStand.NoAnswer && signIn.isOffline) SignInStand.NoConnection else it,
                isUnderWay = account.progress == null,
                onTryAgain = {
                    signIn.choose(AccountScreen.AUTH_PENDING, AccountAction.RETRY)
                    account.tryAgain()
                },
                onSignInAgain = {
                    signIn.choose(AccountScreen.AUTH_PENDING, AccountAction.SIGN_IN)
                    pages.open(Page.EmailAddress)
                },
                onCancel = {
                    signIn.choose(AccountScreen.AUTH_PENDING, AccountAction.CANCEL)
                    account.turnAway()
                },
            )
        },
        // Signed out nothing here works with an AI service yet.
        aiServices = aiAnswers?.let { AiServicesDoor(it.answers) { pages.open(Page.AiServices) } }.takeIf { account.person != null },
    )
}

// The question stands for as long as this page is on the screen, and is asked again only by a new tap. Without an answer
// whoever asked to leave stays.
@Composable
fun KeptAccount(signIn: SignInKeeper, pages: Pages, methods: SignInMethodsKeeper? = null) {
    val account = signIn.account
    // A sign-out that another process began ends under a page that Android kept, and nobody's account is shown there.
    if (account.whose == Whose.Phones && !account.hasLeft) LaunchedEffect(Unit) { pages.back() }
    val person = account.person ?: return
    var isLeaving by remember { mutableStateOf(false) }
    Viewed(signIn, AccountScreen.ACCOUNT)

    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { isLeaving = false }
    if (isLeaving) {
        LaunchedEffect(Unit) {
            account.askToLeave(person.account)
            isLeaving = false
        }
    }

    if (methods != null && !person.isPaused) {
        DisposableEffect(methods, person.account) {
            methods.open(person.account)
            onDispose(methods::leave)
        }
    }

    AccountPage(
        SignInWays(
            email = methods?.methods?.email ?: person.email,
            google = methods?.methods?.google,
            apple = methods?.methods?.apple,
            isUnderWay = methods?.isUnderWay == true,
            isOffline = signIn.isOffline,
            refusal = methods?.refusal,
            onRemove = { methods?.askToRemove(it) },
            // It is offered once the account has said that it is missing.
            onAddGoogle = methods?.let { kept -> kept::addGoogle.takeIf { kept.google != null && kept.methods?.google == null && kept.methods != null } },
        ).takeIf { !person.isPaused },
        leaving = when {
            isLeaving -> Leaving.UnderWay
            account.couldNotLeave -> Leaving.Refused
            else -> Leaving.Not
        },
        onSignOut = {
            signIn.choose(AccountScreen.YOU, AccountAction.SIGN_OUT)
            isLeaving = true
        },
        onBack = pages::back,
    )

    if (methods != null && !signIn.update.stands) KeptMethodQuestions(signIn, methods, person)

    val asks = account.progress as? AccountProgress.AsksToLeave
    if (!isLeaving || asks == null || signIn.update.stands) return

    SignOutQuestion(
        unsent = asks.unsent.inAll(),
        onKeep = {
            signIn.choose(AccountScreen.YOU, AccountAction.KEEP)
            account.answer(LeaveAnswer.KEEP)
        },
        onDiscard = {
            signIn.choose(AccountScreen.YOU, AccountAction.DISCARD)
            account.answer(LeaveAnswer.DISCARD)
        },
        onCancel = {
            signIn.choose(AccountScreen.YOU, AccountAction.CANCEL)
            isLeaving = false
        },
    )
}

// The question before a provider goes, and why Google could not be added.
@Composable
private fun KeptMethodQuestions(signIn: SignInKeeper, methods: SignInMethodsKeeper, person: Person) {
    methods.removing?.let { provider ->
        Viewed(signIn, AccountScreen.REMOVE_METHOD)
        RemoveQuestion(
            provider,
            email = methods.methods?.email ?: person.email,
            onRemove = {
                val removal = when (provider) {
                    Provider.GOOGLE -> AccountAction.REMOVE_GOOGLE
                    Provider.APPLE -> AccountAction.REMOVE_APPLE
                }
                signIn.choose(AccountScreen.REMOVE_METHOD, removal)
                methods.remove()
            },
            onCancel = {
                signIn.choose(AccountScreen.REMOVE_METHOD, AccountAction.CANCEL)
                methods.keep()
            },
        )
    }

    if (methods.isGoogleInUse) {
        Viewed(signIn, AccountScreen.METHOD_IN_USE)
        GoogleInUse(onClose = methods::leaveGoogleInUse)
    }
}

internal fun List<UnsentCount>.inAll(): Int = sumOf { it.changes + it.refused + it.drafts }.toInt()

internal val AccountKeeper.person: Person?
    get() = (whose as? Whose.Persons)?.person

// Why the sign-in that somebody began is not whole, and none where nobody began one.
private val AccountKeeper.standsBeforeItsEnd: SignInStand?
    get() = when (val rest = lastRest) {
        is AccountProgress.Waits -> when (rest.waiting) {
            AccountWaiting.SERVICE -> SignInStand.NoAnswer
            AccountWaiting.UPDATE -> SignInStand.NewerAppAlone
            AccountWaiting.CREDENTIAL -> SignInStand.Refused
        }
        is AccountProgress.Shut, is AccountProgress.Failed -> if (isJoining) SignInStand.Unread else null
        is AccountProgress.Rests,
        is AccountProgress.Asks,
        is AccountProgress.AsksToLeave,
        is AccountProgress.Taken,
        is AccountProgress.Greets,
        is AccountProgress.Forgets,
        is AccountProgress.Sends,
        is AccountProgress.Clears,
        null,
        -> null
    }

private fun SignInKeeper.choose(screen: AccountScreen, action: AccountAction) = tell(AppEvent.FirstRunChoice(screen, action))

// Told once for as long as the screen stands.
@Composable
private fun Viewed(signIn: SignInKeeper, screen: AccountScreen) {
    LaunchedEffect(screen) { signIn.tell(AppEvent.FirstRunScreenViewed(screen)) }
}
