package works.windmill.app.account

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.app.PhoneDevice
import works.windmill.core.AccountDoorCall
import works.windmill.core.AppEvent
import works.windmill.core.AppleEnd
import works.windmill.core.AppleNext
import works.windmill.core.AppleWalk
import works.windmill.core.AppleWish
import works.windmill.core.ProviderRefusal
import works.windmill.core.QuestionRefusal
import works.windmill.core.SignInDoor
import works.windmill.core.SignInOutcome
import works.windmill.core.WalkHint
import works.windmill.system.Attempt
import works.windmill.system.BrowserWalk
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Session
import works.windmill.system.SessionVault

// Where a walk to Apple's page waits for somebody.
sealed interface AppleStand {
    // For the person at Apple's page, with the last word that came from there without them.
    data class Away(val hint: WalkHint?) : AppleStand

    data class AsksWhose(val refusal: QuestionRefusal?) : AppleStand

    // For another try.
    data class Rests(val why: ProviderRefusal) : AppleStand
}

// Does for the library what only the phone can on the way to Apple's page and back, in this process or after another that died on it. It decides nothing.
@Stable
class AppleWalkKeeper(
    private val phone: PhoneDevice,
    private val doors: AccountDoors,
    private val vault: SessionVault,
    // None where the phone has no way to open one. Then nobody is offered to continue with Apple.
    val browser: BrowserWalk?,
    // The account that is signed in here, paused or not.
    private val account: () -> String?,
    // It writes the credential down, and by that write the attempt is gone.
    private val signIn: suspend (Session) -> Unit,
    private val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
) {
    private class Way(val walk: AppleWalk) {
        val wish = walk.wish()
        var isCarried = false
    }

    private val lane = phone.Lane()
    private var way: Way? = null

    var stand by mutableStateOf<AppleStand?>(null)
        private set

    // Whether something is done now that the person waits for.
    var isUnderWay by mutableStateOf(false)
        private set

    // How the last walk ended where it signed nobody in, until the pages have followed.
    var ended by mutableStateOf<AppleEnd?>(null)
        private set

    // What the walk that is under way is for.
    val wish: AppleWish? get() = way?.wish

    // A new press takes the place of whatever was under way.
    fun begin(wish: AppleWish) {
        scope.launch {
            val begun = lane.ask { it.beginAppleWalk(wish, account()) }
            phone.tell(begun.turn)

            tell(AppEvent.AuthSignInStarted(SignInDoor.APPLE))
            val walk = begun.walk
            if (walk == null) {
                ended = AppleEnd.Refused(ProviderRefusal.PROVIDER_FAILED)
                tell(AppEvent.AuthSignedIn(SignInDoor.APPLE, SignInOutcome.FAILED))
                return@launch
            }
            take(walk)
        }
    }

    // Asked as the app starts, once it is known who is signed in, with the link that started it.
    suspend fun resume(link: String? = null) {
        val attempt = vault.attempt() ?: return
        val walk = lane.ask { it.resumeAppleWalk(attempt.text, account(), link) }

        // Somebody pressed, or another link came first.
        if (way != null) {
            walk?.close()
            link?.let(::hear)
            return
        }

        if (walk == null) vault.forgetAttempt() else take(walk)
    }

    // A link opened the app while it ran. Where no attempt is of this phone, it is nobody's.
    fun hear(link: String) {
        val waiting = way
        if (waiting == null) {
            scope.launch { resume(link) }
            return
        }

        waiting.walk.hearLink(link, account())
        carry(waiting)
    }

    fun goOn() = say { it.goOn(account()) }

    fun createAccount() = say { it.createAccount() }

    fun proveAccount(email: String, code: String) = say { it.proveAccount(email, code) }

    // The person goes without an answer.
    fun leave() {
        if (way == null) return

        take(null)
        tell(AppEvent.AuthSignedIn(SignInDoor.APPLE, SignInOutcome.CANCELLED))
        scope.launch { vault.forgetAttempt() }
    }

    fun follow() {
        ended = null
    }

    private fun say(word: (AppleWalk) -> Unit) {
        val under = way ?: return

        word(under.walk)
        carry(under)
    }

    private fun take(walk: AppleWalk?) {
        way?.let { if (!it.isCarried) it.walk.close() }
        stand = null
        isUnderWay = false
        ended = null

        way = walk?.let(::Way)
        way?.let(::carry)
    }

    // From one step to the next until it waits for somebody. Whoever says something meanwhile is heard by the step that follows.
    private fun carry(carried: Way) {
        if (carried.isCarried) return

        carried.isCarried = true
        isUnderWay = true
        scope.launch {
            try {
                while (way === carried && step(carried)) Unit
            } finally {
                carried.isCarried = false
                if (way === carried) isUnderWay = false else carried.walk.close()
            }
        }
    }

    // Does one step, and says whether another follows at once.
    private suspend fun step(carried: Way): Boolean {
        val walk = carried.walk

        when (val next = walk.next()) {
            AppleNext.KeepsAttempt -> walk.hearKept(vault.keep(Attempt(walk.attempt())))
            is AppleNext.OpensBrowser -> walk.hearBrowser(browser?.open(next.path) == true)
            is AppleNext.Calls -> next.call.use { send(carried, it) }
            is AppleNext.AwaitsLink -> return waits(AppleStand.Away(next.hint))
            is AppleNext.AsksWhose -> return waits(AppleStand.AsksWhose(next.refusal))
            is AppleNext.Rests -> return waits(AppleStand.Rests(next.why))
            is AppleNext.Over -> {
                end(carried, next.end)
                return false
            }
        }
        return true
    }

    private fun waits(there: AppleStand): Boolean {
        stand = there
        return false
    }

    // Whoever adds a door asks as themselves. Without their credential nothing is asked: the service would take them for somebody new.
    private suspend fun send(carried: Way, call: AccountDoorCall) {
        val isAdding = carried.wish == AppleWish.ADD
        val session = if (isAdding) credential() else null

        if (isAdding && session == null) carried.walk.hearCall(null, ByteArray(0)) else doors.apple(carried.walk, call, session)

        // Whoever left meanwhile signs in by nothing that came after.
        val next = carried.walk.next()
        val opened = ((next as? AppleNext.Over)?.end as? AppleEnd.SignedIn)?.session
        if (way !== carried && opened != null) doors.end(Credential(opened.credential()))
    }

    private suspend fun credential(): Credential? = account()?.let { (vault.holding(it) as? Holding.Kept)?.credential }

    private suspend fun end(carried: Way, end: AppleEnd) {
        when (end) {
            is AppleEnd.SignedIn -> end.session.use { signIn(Session(it.account(), Credential(it.credential()), it.name(), it.email())) }
            AppleEnd.Added, AppleEnd.Expired, AppleEnd.Dropped, is AppleEnd.Refused -> {
                vault.forgetAttempt()
                tell(AppEvent.AuthSignedIn(SignInDoor.APPLE, end.outcome))
            }
        }
        if (way !== carried) return

        way = null
        stand = null
        isUnderWay = false
        ended = end.takeIf { it !is AppleEnd.SignedIn }
    }
}

private val AppleEnd.outcome: SignInOutcome
    get() = when (this) {
        is AppleEnd.SignedIn -> SignInOutcome.OK
        AppleEnd.Added -> SignInOutcome.LINKED
        AppleEnd.Dropped -> SignInOutcome.CANCELLED
        AppleEnd.Expired, is AppleEnd.Refused -> SignInOutcome.FAILED
    }
