package works.windmill.app.account

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.app.ArrivalKeeper
import works.windmill.app.Page
import works.windmill.app.UpdateKeeper
import works.windmill.core.AccountProgress
import works.windmill.core.AccountWaiting
import works.windmill.core.AppEvent
import works.windmill.shell.CODE_DIGITS
import works.windmill.shell.SignInOffer
import works.windmill.shell.SignInRefusal
import works.windmill.system.Session

// Where the way in has led, for the pages to follow.
sealed interface Reached {
    data class Code(val address: String) : Reached

    data object End : Reached
}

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
) {
    private var counting: Job? = null
    private var onDeclined: () -> Unit = {}

    // The page the person is on and how many they came to before it, the code as it stands in its field, and the last one
    // of it that the server was asked about.
    private var standing: Page? = null
    private var visits = 0
    private var typed = ""
    private var asked: String? = null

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

    // A code that had no connection is checked once there is one.
    fun hearNetwork(isThere: Boolean) {
        isOffline = !isThere
        if (isThere && refusal == SignInRefusal.NoConnection) checkAgain()
    }

    fun offer(offered: SignInOffer, onDeclined: () -> Unit = {}) {
        offer = offered
        this.onDeclined = onDeclined
        isOffering = true
    }

    fun lowerOffer() {
        isOffering = false
    }

    fun declineOffer() {
        lowerOffer()
        onDeclined()
    }

    // What went wrong on one page is over on the next. A phone that is turned shows the same page, and what went wrong on it.
    fun standOn(page: Page) {
        if (page == standing) return

        standing = page
        visits += 1
        refusal = null
        typed = ""
        asked = null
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
            when (val answer = doors.verifyCode(page.address, code)) {
                is CodeAnswer.SignedIn -> signIn(answer.session)
                is CodeAnswer.Refused -> refused(answer.why).takeIf { typed == code }
            }
        }
    }

    private fun refused(why: DoorRefusal): SignInRefusal {
        if (why == DoorRefusal.NewerAppAlone) update.refuseSignIn()

        return why.told
    }

    private suspend fun signIn(session: Session): SignInRefusal? {
        if (!account.signIn(session)) return SignInRefusal.NotKept

        // Whoever is paused holds the phone's work, so another account ends here again.
        if (account.lastRest is AccountProgress.Taken) {
            account.turnAway()
            return SignInRefusal.AnotherAccount
        }
        if (account.lastRest == AccountProgress.Waits(AccountWaiting.UPDATE)) update.refuseSignIn()

        reached = Reached.End
        return null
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
