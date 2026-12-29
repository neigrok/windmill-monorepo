package works.windmill.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.Reached
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.Whose
import works.windmill.core.AccountAction
import works.windmill.core.AccountProgress
import works.windmill.core.AccountScreen
import works.windmill.core.AccountWaiting
import works.windmill.core.AppEvent
import works.windmill.core.JoinChoice
import works.windmill.shell.AddressPage
import works.windmill.shell.Appearance
import works.windmill.shell.BrokenStoreQuestion
import works.windmill.shell.CodePage
import works.windmill.shell.JoinQuestion
import works.windmill.shell.Owner
import works.windmill.shell.SignInSheet
import works.windmill.shell.SignInStand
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

    if (signIn.isOffering) Viewed(signIn, AccountScreen.KEEP)
    SignInSheet(
        signIn.offer,
        signIn.isOffering,
        signIn.isOffline,
        onEmail = {
            signIn.choose(AccountScreen.KEEP, AccountAction.EMAIL)
            signIn.lowerOffer()
            pages.open(Page.EmailAddress)
        },
        onClose = {
            signIn.choose(AccountScreen.KEEP, AccountAction.CLOSE)
            signIn.declineOffer()
        },
    )

    // It stands over whatever page is there, so a question that was cut short is asked again.
    (account.progress as? AccountProgress.Asks)?.let { KeptJoinQuestion(signIn, it) }
    account.stores.asked?.let { BrokenStoreQuestion(it, account.stores::setAside, account.stores::leave) }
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
fun KeptYou(signIn: SignInKeeper, pages: Pages, appearance: Appearance, onAppearance: (Appearance) -> Unit) {
    val account = signIn.account
    val stand = account.standsBeforeItsEnd
    Viewed(signIn, AccountScreen.YOU)
    if (stand != null) Viewed(signIn, AccountScreen.AUTH_PENDING)

    YouPage(
        appearance,
        onAppearance,
        onAbout = { pages.open(Page.AboutWindmill) },
        onBack = pages::back,
        owner = when (val whose = account.whose) {
            is Whose.Persons -> Owner.Person(whose.person.name, whose.person.email)
            // One sign-in is brought to its end before another begins.
            Whose.Phones, null -> Owner.Phone(
                onEmail = {
                    signIn.choose(AccountScreen.YOU, AccountAction.EMAIL)
                    pages.open(Page.EmailAddress)
                }.takeIf { stand == null },
            )
        },
        isOffline = signIn.isOffline,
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
    )
}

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
