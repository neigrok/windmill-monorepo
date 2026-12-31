package works.windmill.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.lifecycleScope
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.Person
import works.windmill.app.account.PlanKeeper
import works.windmill.app.account.Reached
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.SignInMethodsKeeper
import works.windmill.app.account.Whose
import works.windmill.app.account.offer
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
import works.windmill.shell.AppleAddedPage
import works.windmill.shell.AppleAnswers
import works.windmill.shell.AppleQuestion
import works.windmill.shell.AppleQuestionSheet
import works.windmill.shell.BlockedDoor
import works.windmill.shell.BrokenStoreQuestion
import works.windmill.shell.CodePage
import works.windmill.shell.CodeUse
import works.windmill.shell.JoinQuestion
import works.windmill.shell.Leaving
import works.windmill.shell.Owner
import works.windmill.shell.Paused
import works.windmill.shell.PlanDoor
import works.windmill.shell.ProviderInUse
import works.windmill.shell.RemoveQuestion
import works.windmill.shell.SignInDoors
import works.windmill.shell.SignInOffer
import works.windmill.shell.SignInSheet
import works.windmill.shell.SignInStand
import works.windmill.shell.SignInWays
import works.windmill.shell.SignOutQuestion
import works.windmill.shell.UnfinishedSignIn
import works.windmill.shell.WhereToStart
import works.windmill.shell.YouPage

// What of the way in stands over every page, and the steps from one of its pages to the next.
@Composable
fun KeptSignIn(signIn: SignInKeeper, pages: Pages) {
    val account = signIn.account
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()

    val page = pages.all.last()
    LaunchedEffect(page) { signIn.standOn(page) }

    LaunchedEffect(signIn.reached) {
        when (val reached = signIn.reached) {
            is Reached.Code -> pages.open(Page.EmailCode(reached.address))
            Reached.Question -> pages.leaveSignIn()
            Reached.End -> {
                pages.leaveSignIn()
                if (account.standsBeforeItsEnd != null) pages.open(Page.You)
                scope.launch { if (account.takesIn()) haptics.performHapticFeedback(HapticFeedbackType.Confirm) }
            }
            null -> return@LaunchedEffect
        }
        signIn.follow()
    }

    val offered = when (signIn.offer) {
        SignInOffer.Talk,
        SignInOffer.ShareRoadmap,
        SignInOffer.ForkRoadmap,
        SignInOffer.OpenRoadmap,
        SignInOffer.BlockPerson,
        SignInOffer.Again,
        -> AccountScreen.ROOM_SIGN_IN
        SignInOffer.KeepPages, SignInOffer.KeepLog, SignInOffer.KeepRoutines, SignInOffer.PickUp -> AccountScreen.KEEP
    }
    if (signIn.isOffering) Viewed(signIn, offered)
    SignInSheet(
        signIn.offer,
        // Apple's question takes its place for as long as it stands. One that rises by itself after a death waits for the answer about a newer app.
        signIn.isOffering && signIn.appleQuestion == null && !signIn.update.stands,
        signIn.isOffline,
        signIn.doors(signIn.offer) {
            signIn.choose(offered, AccountAction.EMAIL)
            signIn.standOn(Page.EmailAddress)
            signIn.lowerOffer()
            pages.open(Page.EmailAddress)
        },
        onClose = {
            signIn.choose(offered, AccountAction.CLOSE)
            signIn.declineOffer()
        },
        address = account.person?.email.orEmpty(),
    )

    KeptAppleQuestion(signIn, pages)

    // They stand over whatever page is there, so a question that was cut short is asked again.
    if (!signIn.update.stands) {
        (account.progress as? AccountProgress.Asks)?.let { KeptJoinQuestion(signIn, it) }
        account.stores.asked?.let { BrokenStoreQuestion(it, account.stores::setAside, account.stores::leave) }
    }

    if (account.standsBeforeItsEnd == SignInStand.NewerAppAlone) LaunchedEffect(Unit) { signIn.update.noticeAtSignIn() }
}

// The walk to Apple's page may have begun in a process that died, and then the offer it began on rises again. The question stands over it, and goes down for the pages that prove an account.
@Composable
private fun KeptAppleQuestion(signIn: SignInKeeper, pages: Pages) {
    val offer = signIn.apple?.wish?.offer
    LaunchedEffect(offer) { if (offer != null && !signIn.isOffering && !pages.showsDoors(signIn)) signIn.offer(offer) }

    val question = signIn.appleQuestion
    val isOpen = question != null && !pages.all.last().isOfSignIn && !signIn.update.stands
    // The sheet still says it while it goes down.
    val last = remember { arrayOfNulls<AppleQuestion>(1) }
    if (isOpen) last[0] = question
    val said = last[0] ?: return

    val screen = when (said) {
        AppleQuestion.Whose -> AccountScreen.APPLE_QUESTION
        is AppleQuestion.NoAccount -> AccountScreen.APPLE_NO_ACCOUNT
        AppleQuestion.Again -> AccountScreen.APPLE_EXPIRED
    }
    if (isOpen) Viewed(signIn, screen)
    AppleQuestionSheet(
        said,
        isOpen,
        isCreating = signIn.apple?.isUnderWay == true,
        signIn.doorRefusal,
        AppleAnswers(
            onOwnAccount = {
                signIn.choose(screen, if (said == AppleQuestion.Whose) AccountAction.USE_ACCOUNT else AccountAction.CHANGE_EMAIL)
                pages.open(Page.EmailAddress)
            },
            onNewAccount = {
                signIn.choose(screen, AccountAction.CREATE_ACCOUNT)
                signIn.apple?.createAccount()
            },
            onApple = { signIn.continueWithApple(signIn.apple?.ended?.wish?.offer ?: signIn.offer) },
            onEmail = {
                signIn.choose(screen, AccountAction.EMAIL)
                signIn.standOn(Page.EmailAddress)
                signIn.leaveDoors()
                signIn.lowerOffer()
                pages.open(Page.EmailAddress)
            },
        ),
        onClose = {
            signIn.choose(screen, AccountAction.CLOSE)
            signIn.leaveDoors()
        },
    )
}

// The doors stand on You itself while nobody is signed in, and need no sheet there.
private fun Pages.showsDoors(signIn: SignInKeeper): Boolean = all.last() == Page.You && signIn.account.whose !is Whose.Persons

// Whoever goes by email is done with the other doors.
private fun SignInKeeper.doors(offered: SignInOffer, onEmail: () -> Unit) = SignInDoors(
    onEmail = {
        leaveDoors()
        onEmail()
    },
    onApple = apple?.let { { continueWithApple(offered) } },
    onGoogle = google?.let { ::continueWithGoogle },
    isFinishing,
    doorRefusal,
)

// Whether a question or a sheet of the way in waits for its person already.
val SignInKeeper.asks: Boolean
    get() = isOffering || appleQuestion != null || account.stores.asked != null || when (account.progress) {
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
        is AccountProgress.Calls,
        is AccountProgress.NotClosed,
        null,
        -> false
    }

// Whether something of the way in lies over the page that it was offered on, or is about to.
val SignInKeeper.coversPage: Boolean
    get() = asks || update.stands || account.isJoining || standing?.isOfSignIn == true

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
    val use = signIn.codeUse
    val screen = when (use) {
        CodeUse.SignIn -> AccountScreen.ADDRESS
        CodeUse.AppleAccount -> AccountScreen.APPLE_ADDRESS
    }
    Viewed(signIn, screen)

    AddressPage(
        isSending = signIn.isUnderWay,
        signIn.refusal,
        onSend = signIn::send,
        onBack = {
            signIn.choose(screen, AccountAction.BACK)
            pages.back()
        },
        known = signIn.account.person?.email.orEmpty(),
        use,
    )
}

@Composable
fun KeptCodePage(address: String, signIn: SignInKeeper, pages: Pages) {
    signIn.receipt?.let {
        Viewed(signIn, AccountScreen.APPLE_ADDED)
        AppleAddedPage(it.address, it.code)
        return
    }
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

// The stores go on sending while a person looks, and may hear that their session has ended.
@Composable
internal fun LookAgain(account: AccountKeeper) = LifecycleStartEffect(account) {
    val looking = lifecycleScope.launch {
        while (true) {
            account.look()
            delay(1.seconds)
        }
    }
    onStopOrDispose { looking.cancel() }
}

// While somebody is signed in the rooms are theirs, and nobody tells of what the phone holds.
@Composable
private fun CountAgain(account: AccountKeeper) = LifecycleStartEffect(account, account.whose) {
    val counting = lifecycleScope.launch { if (account.whose == Whose.Phones) account.count() }
    onStopOrDispose { counting.cancel() }
}

// Whoever is signed in, or on their way, is not asked to sign in again.
private val SignInKeeper.wayBack: (() -> Unit)?
    get() = when (account.whose) {
        Whose.Phones, null -> ({ offer(SignInOffer.PickUp) }).takeIf { !account.isJoining }
        is Whose.Persons -> null
    }

// The way into the rooms, with a word for whoever kept changes here as they signed out.
@Composable
fun KeptWhereToStart(signIn: SignInKeeper, onRoom: (Room) -> Unit) {
    val account = signIn.account
    CountAgain(account)

    WhereToStart(
        onRoom,
        onSignIn = signIn.wayBack,
        keptWork = account.whose == Whose.Phones && account.holdings?.isWorkKept == true,
    )
}

@Composable
fun KeptYou(
    signIn: SignInKeeper,
    pages: Pages,
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    aiAnswers: AiAnswersKeeper? = null,
    plans: PlanKeeper? = null,
    blocked: BlockedPeopleKeeper? = null,
) {
    val account = signIn.account
    val payer = account.person?.takeUnless { it.isPaused }
    val stand = account.standsBeforeItsEnd
    val context = LocalContext.current
    Viewed(signIn, AccountScreen.YOU)
    if (stand != null) Viewed(signIn, AccountScreen.AUTH_PENDING)

    LookAgain(account)
    CountAgain(account)
    if (plans != null && payer != null) {
        LifecycleStartEffect(plans, payer) {
            val reading = lifecycleScope.launch { plans.read(payer) }
            onStopOrDispose { reading.cancel() }
        }
    }
    if (blocked != null && payer != null) {
        LifecycleStartEffect(blocked, payer) {
            val reading = lifecycleScope.launch { blocked.read(payer) }
            onStopOrDispose { reading.cancel() }
        }
    }

    val blockedCount = payer?.let { blocked?.known(it) }?.count?.toInt() ?: 0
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
                account.holdings,
                doors = signIn.doors(SignInOffer.PickUp) {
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
        aiServices = aiAnswers?.let { AiServicesDoor(it.answers) { pages.open(Page.AiServices) } },
        plan = if (plans != null && payer != null) PlanDoor(plans.known(payer)) { pages.open(Page.Plan) } else null,
        // It stands only where it is known to lead to somebody.
        blocked = BlockedDoor(blockedCount) { pages.open(Page.BlockedPeople) }.takeIf { blockedCount > 0 },
    )
}

// The question stands for as long as this page is on the screen, and is asked again only by a new tap. Without an answer
// whoever asked to leave stays.
@Composable
fun KeptAccount(signIn: SignInKeeper, pages: Pages, methods: SignInMethodsKeeper? = null, onDelete: (() -> Unit)? = null) {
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
        LaunchedEffect(methods.apple?.stop) { methods.hearApple() }
    }
    val opens = methods?.methods

    AccountPage(
        SignInWays(
            email = opens?.email ?: person.email,
            google = opens?.google,
            apple = opens?.apple,
            isUnderWay = methods?.isUnderWay == true || methods?.apple?.isUnderWay == true,
            isOffline = signIn.isOffline,
            refusal = methods?.refusal,
            onRemove = { methods?.askToRemove(it) },
            // Each is offered once the account has said that it is missing.
            onAddGoogle = methods?.let { kept -> kept::addGoogle.takeIf { kept.google != null && opens != null && opens.google == null } },
            onAddApple = methods?.let { kept -> kept::addApple.takeIf { kept.apple != null && opens != null && opens.apple == null } },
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
        onDelete,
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

// The question before a provider goes, and why one could not be added.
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

    methods.inUse?.let {
        Viewed(signIn, AccountScreen.METHOD_IN_USE)
        ProviderInUse(it, onClose = methods::leaveInUse)
    }
}

internal fun List<UnsentCount>.inAll(): Int = sumOf { it.changes + it.refused + it.drafts }.toInt()

internal val AccountKeeper.person: Person?
    get() = (whose as? Whose.Persons)?.person

// Whether whoever went through a door comes in, be it after a question about their work or once the service answers.
private suspend fun AccountKeeper.takesIn(): Boolean {
    snapshotFlow { !isJoining || person?.isPaused == false }.first { it }

    return person?.isPaused == false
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
        is AccountProgress.Calls,
        is AccountProgress.NotClosed,
        null,
        -> null
    }

private fun SignInKeeper.choose(screen: AccountScreen, action: AccountAction) = tell(AppEvent.FirstRunChoice(screen, action))

// Told once for as long as the screen stands.
@Composable
private fun Viewed(signIn: SignInKeeper, screen: AccountScreen) {
    LaunchedEffect(screen) { signIn.tell(AppEvent.FirstRunScreenViewed(screen)) }
}
