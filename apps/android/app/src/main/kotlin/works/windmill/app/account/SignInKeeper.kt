package works.windmill.app.account

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import works.windmill.app.ArrivalKeeper
import works.windmill.app.Page
import works.windmill.app.UpdateKeeper
import works.windmill.app.coversPage
import works.windmill.app.isOfSignIn
import works.windmill.app.person
import works.windmill.core.AccountProgress
import works.windmill.core.AccountWaiting
import works.windmill.core.AppEvent
import works.windmill.core.AppleEnd
import works.windmill.core.AppleWish
import works.windmill.core.Provider
import works.windmill.core.ProviderRefusal
import works.windmill.core.QuestionRefusal
import works.windmill.core.RestoreDoor
import works.windmill.core.SignInDoor
import works.windmill.core.WalkHint
import works.windmill.shell.AppleQuestion
import works.windmill.shell.CODE_DIGITS
import works.windmill.shell.CodeUse
import works.windmill.shell.SignInOffer
import works.windmill.shell.SignInRefusal

// Where the way in has led, for the pages to follow.
sealed interface Reached {
    data class Code(val address: String) : Reached

    // Apple's question stands again, or the walk is over.
    data object Question : Reached

    data object End : Reached
}

// What comes of an offer, for whoever made it. One that is declined, or whose person comes out on another page, is over.
enum class OfferTurn { SignedIn, Declined, Strayed }

// The account that Apple opens from now on, and the code that proved it.
data class AppleReceipt(val address: String, val code: String)

// Carries a person from the offer of an account to the account itself. It outlives a phone that is turned meanwhile, so
// that no code is spent for nothing.
@Stable
class SignInKeeper(
    private val doors: AccountDoors,
    val account: AccountKeeper,
    val update: UpdateKeeper,
    val arrivals: ArrivalKeeper,
    val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
    // None where the phone has no way to Apple's page. Then nobody is offered to continue with Apple.
    val apple: AppleWalkKeeper? = null,
    // None where the phone has no way to Google's sheet.
    val google: GoogleSignInKeeper? = null,
) {
    private var counting: Job? = null

    // The page that the offer was made on, and whoever made it, who hears what comes of it.
    private var offeredOn: Page? = null
    private var onTurn: (OfferTurn) -> Unit = {}

    // The page the person is on and how many they came to before it, the code as it stands in its field, and the last one
    // of it that the server was asked about.
    var standing by mutableStateOf<Page?>(null)
        private set
    private var visits = 0
    private var typed = ""
    private var asked: String? = null

    // The code that proves an account to Apple's door now, and the last address that was tried there.
    private var proving: AppleReceipt? = null
    private var proven by mutableStateOf("")

    // Why whom Apple or Google opened an account for is not signed in by it.
    private var unkept by mutableStateOf<SignInRefusal?>(null)

    // What an account is offered for. The sheet still says it while it goes down.
    var offer by mutableStateOf(SignInOffer.PickUp)
        private set

    var isOffering by mutableStateOf(false)
        private set

    var isUnderWay by mutableStateOf(false)
        private set

    var refusal by mutableStateOf<SignInRefusal?>(null)
        private set

    // How many seconds go by before another code may be sent.
    var resendsIn by mutableIntStateOf(0)
        private set

    var reached by mutableStateOf<Reached?>(null)
        private set

    var isOffline by mutableStateOf(false)
        private set

    var receipt by mutableStateOf<AppleReceipt?>(null)
        private set

    // Whose account it is that Apple shall open, or that Apple's word ran out before anybody said so.
    val appleQuestion: AppleQuestion?
        get() {
            val stand = apple?.stand
            if (stand is AppleStand.AsksWhose) return if (stand.refusal == QuestionRefusal.NoAccount) AppleQuestion.NoAccount(proven) else AppleQuestion.Whose

            return AppleQuestion.Again.takeIf { apple?.ended?.isRunOut == true }
        }

    // Whether something is done now, at Apple's or Google's door, that the person waits for.
    val isFinishing: Boolean get() = apple?.isUnderWay == true || google?.isUnderWay == true

    // Why the door that was pressed last has not opened, for the page that it was pressed on. Whoever adds Apple to an account hears of it on that account's page.
    val doorRefusal: SignInRefusal?
        get() {
            google?.refusal?.let { return it.told(Provider.GOOGLE) }
            if (unkept != null || (apple?.wish ?: apple?.ended?.wish) == AppleWish.ADD) return unkept

            return when (val stand = apple?.stand) {
                is AppleStand.Away -> stand.hint?.told
                is AppleStand.AsksWhose -> stand.refusal?.told
                is AppleStand.Rests -> stand.why.told(Provider.APPLE)
                null -> (apple?.ended?.end as? AppleEnd.Refused)?.why?.told(Provider.APPLE)
            }
        }

    // An address that is asked for by Apple's question proves an account that is there, and makes none.
    val codeUse: CodeUse
        get() = if (apple?.stand is AppleStand.AsksWhose) CodeUse.AppleAccount else CodeUse.SignIn

    // A code that had no connection is checked once there is one.
    fun hearNetwork(isThere: Boolean) {
        isOffline = !isThere
        if (!isThere) return

        if (refusal == SignInRefusal.NoConnection) checkAgain()
        apple?.hearNetwork()
    }

    // Whoever is signed in and paused is asked in again, whatever they were at.
    fun offer(offered: SignInOffer, onTurn: (OfferTurn) -> Unit = {}) {
        offer = if (account.person == null) offered else SignInOffer.Again
        offeredOn = standing
        this.onTurn = onTurn
        isOffering = true
    }

    fun lowerOffer() {
        isOffering = false
    }

    fun declineOffer() {
        leaveDoors()
        lowerOffer()
        endOffer(OfferTurn.Declined)
    }

    // Nothing more comes of it.
    private fun endOffer(turn: OfferTurn) {
        val tell = onTurn
        onTurn = {}
        tell(turn)
    }

    fun continueWithApple(offered: SignInOffer) {
        unkept = null
        google?.leave()
        apple?.press(offered.wish)
    }

    fun continueWithGoogle() {
        unkept = null
        apple?.leave()
        google?.press()
    }

    // Whoever goes another way, or none, is done with Apple's page and its question, and with Google's sheet.
    fun leaveDoors() {
        unkept = null
        apple?.leave()
        google?.leave()
    }

    // Google's door opened the account of the session.
    suspend fun signInByGoogle(session: OpenedSession) {
        unkept = signIn(session, SignInDoor.GOOGLE)
    }

    // Apple's door opened the account of the session, for whoever made it or proved it by a code.
    suspend fun signInByApple(session: OpenedSession) {
        receipt = proving
        unkept = signIn(session, SignInDoor.APPLE)
        if (unkept != null) receipt = null
    }

    // The key from the last phone may have opened the account. Whoever has begun to sign in by hand goes on, and the key waits until they are through or have turned back.
    suspend fun signInByKey(door: RestoreDoor) {
        snapshotFlow { coversPage || isFinishing }.first { isInTheWay -> !isInTheWay }

        // They may have begun while the account opened, and are done then. Nobody else is told.
        if (account.signIn(door) && (isOffering || standing?.isOfSignIn == true)) finish()
    }

    // What went wrong on one page is over on the next. A phone that is turned shows the same page, and what went wrong on it.
    fun standOn(page: Page) {
        if (page == standing) return

        standing = page
        visits += 1
        refusal = null
        typed = ""
        asked = null
        if (page is Page.EmailCode) receipt = null
        if (page != offeredOn && !page.isOfSignIn) endOffer(OfferTurn.Strayed)
    }

    fun send(address: String) {
        standOn(Page.EmailAddress)
        begin { request(address) }
    }

    fun sendAgain(address: String) {
        standOn(Page.EmailCode(address))
        if (!isUnderWay) typed = ""
        begin { request(address) }
    }

    // The code as it stands in the field now. It is checked at its last digit, and what was said of another is over.
    fun typeCode(address: String, code: String) {
        standOn(Page.EmailCode(address))
        if (code == typed) return

        typed = code
        refusal = null
        if (!isUnderWay) asked = null
        checkCode()
    }

    // Asks about the same code once more, where the server may not have judged it.
    fun checkAgain() {
        when (refusal) {
            SignInRefusal.NoConnection, SignInRefusal.NotNow, SignInRefusal.TooManyCodes -> asked = null
            SignInRefusal.WrongCode,
            SignInRefusal.UnfinishedAddress,
            SignInRefusal.NewerAppAlone,
            SignInRefusal.NotKept,
            SignInRefusal.AnotherAccount,
            SignInRefusal.AppleFailed,
            SignInRefusal.AppleNeedsBrowser,
            SignInRefusal.GoogleFailed,
            SignInRefusal.GoogleNeedsAccount,
            null,
            -> return
        }

        checkCode()
    }

    // The pages stand where the way led.
    fun follow() {
        reached = null
    }

    // A second tap, while the first is still on its way, asks for nothing. What went wrong is told where it was tried
    // alone, and a code that was typed meanwhile is checked next.
    private fun begin(step: suspend () -> SignInRefusal?) {
        if (isUnderWay) return

        val visit = visits
        isUnderWay = true
        refusal = null
        scope.launch {
            try {
                val refused = step()
                if (visits == visit) refusal = refused
            } finally {
                isUnderWay = false
            }
            checkCode()
        }
    }

    // Whoever went on meanwhile is not led back to the code.
    private suspend fun request(address: String): SignInRefusal? {
        val visit = visits

        return when (val answer = doors.requestCode(address)) {
            CodeRequest.Sent -> {
                countDown()
                if (visits == visit) reached = Reached.Code(address)
                null
            }
            is CodeRequest.Refused -> refused(answer.why)
        }
    }

    // A code is spent by the sign-in, and its page may still stand for a moment.
    private fun checkCode() {
        if (reached == Reached.End) return
        val page = standing as? Page.EmailCode ?: return
        val code = typed
        if (isUnderWay || code.length < CODE_DIGITS || code == asked) return

        asked = code
        begin {
            when (codeUse) {
                CodeUse.SignIn -> when (val answer = doors.verifyCode(page.address, code)) {
                    is CodeAnswer.SignedIn -> signIn(answer.session, SignInDoor.EMAIL)
                    is CodeAnswer.Refused -> refused(answer.why).takeIf { typed == code }
                }
                CodeUse.AppleAccount -> prove(page.address, code).takeIf { typed == code }
            }
        }
    }

    // The code goes with Apple's word for the person, and the two open an account together or not at all.
    private suspend fun prove(address: String, code: String): SignInRefusal? {
        val visit = visits
        proving = AppleReceipt(address, code)
        proven = address
        val refused = apple?.proveAccount(address, code)
        proving = null

        val isJudged = refused != null && refused != QuestionRefusal.NoAccount
        if (isJudged) return refused.told

        // The account is not there, or the walk is over. The page that was typed on has nothing more to say.
        val isOver = refused != null || apple?.ended != null
        if (isOver && visits == visit) reached = Reached.Question
        return unkept.also { unkept = null }
    }

    private fun refused(why: DoorRefusal): SignInRefusal {
        if (why == DoorRefusal.NewerAppAlone) update.refuseSignIn()

        return why.told
    }

    private suspend fun signIn(session: OpenedSession, door: SignInDoor): SignInRefusal? {
        if (!account.signIn(session, door)) return SignInRefusal.NotKept

        // Whoever is paused holds the phone's work, so another account ends here again.
        if (account.lastRest is AccountProgress.Taken) {
            account.turnAway()
            return SignInRefusal.AnotherAccount
        }
        if (account.lastRest == AccountProgress.Waits(AccountWaiting.UPDATE)) update.refuseSignIn()

        if (receipt != null) delay(RECEIPT_STANDS)
        finish()
        return null
    }

    // Whoever made the offer hears of it, and the pages of the sign-in are left.
    private fun finish() {
        lowerOffer()
        onTurn(OfferTurn.SignedIn)
        reached = Reached.End
    }

    private fun countDown() {
        counting?.cancel()
        counting = scope.launch {
            for (left in SECONDS_BETWEEN_CODES downTo 0) {
                resendsIn = left
                delay(1.seconds)
            }
        }
    }

    private companion object {
        const val SECONDS_BETWEEN_CODES = 30
        val RECEIPT_STANDS = 1200.milliseconds
    }
}

private val DoorRefusal.told: SignInRefusal
    get() = when (this) {
        DoorRefusal.UnfinishedAddress -> SignInRefusal.UnfinishedAddress
        DoorRefusal.TooManyCodes -> SignInRefusal.TooManyCodes
        DoorRefusal.WrongCode -> SignInRefusal.WrongCode
        DoorRefusal.NewerAppAlone -> SignInRefusal.NewerAppAlone
        DoorRefusal.NotNow -> SignInRefusal.NotNow
        DoorRefusal.NoAnswer -> SignInRefusal.NoConnection
    }

private fun ProviderRefusal.told(provider: Provider): SignInRefusal = when (this) {
    ProviderRefusal.PROVIDER_FAILED, ProviderRefusal.OPENS_ANOTHER, ProviderRefusal.SIGNED_OUT -> when (provider) {
        Provider.GOOGLE -> SignInRefusal.GoogleFailed
        Provider.APPLE -> SignInRefusal.AppleFailed
    }
    ProviderRefusal.NOT_ON_PHONE -> when (provider) {
        Provider.GOOGLE -> SignInRefusal.GoogleNeedsAccount
        Provider.APPLE -> SignInRefusal.AppleNeedsBrowser
    }
    ProviderRefusal.NEWER_APP_ALONE -> SignInRefusal.NewerAppAlone
    ProviderRefusal.NOT_NOW -> SignInRefusal.NotNow
    ProviderRefusal.NO_ANSWER -> SignInRefusal.NoConnection
}

// That there is no account at the address is a question of its own.
private val QuestionRefusal.told: SignInRefusal?
    get() = when (this) {
        QuestionRefusal.WrongCode -> SignInRefusal.WrongCode
        QuestionRefusal.TooManyCodes -> SignInRefusal.TooManyCodes
        QuestionRefusal.NoAccount -> null
        is QuestionRefusal.Provider -> why.told(Provider.APPLE)
    }

// Whoever cancelled at Apple's page knows it.
private val WalkHint.told: SignInRefusal?
    get() = when (this) {
        WalkHint.CANCELLED -> null
        WalkHint.FAILED, WalkHint.EXPIRED -> SignInRefusal.AppleFailed
    }

private val AppleWalkEnd.isRunOut: Boolean
    get() = end == AppleEnd.Expired && wish != AppleWish.ADD

val SignInOffer.wish: AppleWish
    get() = when (this) {
        SignInOffer.KeepPages -> AppleWish.KEEP_PAGES
        SignInOffer.KeepLog -> AppleWish.KEEP_LOG
        SignInOffer.KeepRoutines -> AppleWish.KEEP_ROUTINES
        SignInOffer.PickUp -> AppleWish.PICK_UP
        SignInOffer.Talk -> AppleWish.TALK
        SignInOffer.ShareRoadmap -> AppleWish.SHARE_ROADMAP
        SignInOffer.ForkRoadmap -> AppleWish.FORK_ROADMAP
        SignInOffer.OpenRoadmap -> AppleWish.OPEN_ROADMAP
        SignInOffer.BlockPerson -> AppleWish.BLOCK_PERSON
        SignInOffer.Again -> AppleWish.SIGN_IN_AGAIN
    }

// None where the walk adds a door to an account that is signed in.
val AppleWish.offer: SignInOffer?
    get() = when (this) {
        AppleWish.KEEP_PAGES -> SignInOffer.KeepPages
        AppleWish.KEEP_LOG -> SignInOffer.KeepLog
        AppleWish.KEEP_ROUTINES -> SignInOffer.KeepRoutines
        AppleWish.PICK_UP -> SignInOffer.PickUp
        AppleWish.TALK -> SignInOffer.Talk
        AppleWish.SHARE_ROADMAP -> SignInOffer.ShareRoadmap
        AppleWish.FORK_ROADMAP -> SignInOffer.ForkRoadmap
        AppleWish.OPEN_ROADMAP -> SignInOffer.OpenRoadmap
        AppleWish.BLOCK_PERSON -> SignInOffer.BlockPerson
        AppleWish.SIGN_IN_AGAIN -> SignInOffer.Again
        AppleWish.ADD -> null
    }
