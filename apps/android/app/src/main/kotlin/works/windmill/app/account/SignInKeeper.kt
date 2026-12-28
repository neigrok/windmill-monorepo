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
import works.windmill.core.AccountProgress
import works.windmill.core.AppEvent
import works.windmill.shell.SignInOffer
import works.windmill.shell.SignInRefusal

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
    val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
) {
    private var counting: Job? = null
    private var onDeclined: () -> Unit = {}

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

    fun hearNetwork(isThere: Boolean) {
        isOffline = !isThere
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

    // A page of the way in is opened anew, and what went wrong on the last one is over.
    fun openPage() {
        if (!isUnderWay) refusal = null
    }

    fun send(address: String) = begin {
        when (val asked = doors.requestCode(address)) {
            CodeRequest.Sent -> {
                countDown()
                reached = Reached.Code(address)
            }
            is CodeRequest.Refused -> refusal = asked.why.told
        }
    }

    fun check(address: String, code: String) = begin {
        when (val answer = doors.verifyCode(address, code)) {
            is CodeAnswer.SignedIn -> when {
                !account.signIn(answer.session) -> refusal = SignInRefusal.NotKept
                // Whoever is paused holds the phone's work, so another account ends here again.
                account.lastRest is AccountProgress.Taken -> {
                    account.turnAway()
                    refusal = SignInRefusal.AnotherAccount
                }
                else -> reached = Reached.End
            }
            is CodeAnswer.Refused -> refusal = answer.why.told
        }
    }

    // The pages stand where the way led.
    fun follow() {
        reached = null
    }

    // A second tap, while the first is still on its way, asks for nothing.
    private fun begin(step: suspend () -> Unit) {
        if (isUnderWay) return

        isUnderWay = true
        refusal = null
        scope.launch {
            try {
                step()
            } finally {
                isUnderWay = false
            }
        }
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
