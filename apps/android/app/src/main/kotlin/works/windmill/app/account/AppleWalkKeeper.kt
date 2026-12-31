package works.windmill.app.account

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import works.windmill.app.PhoneDevice
import works.windmill.core.AppEvent
import works.windmill.core.AppleEnd
import works.windmill.core.AppleNext
import works.windmill.core.AppleWalk
import works.windmill.core.AppleWish
import works.windmill.core.DoorCall
import works.windmill.core.ProviderRefusal
import works.windmill.core.QuestionRefusal
import works.windmill.core.SignInDoor
import works.windmill.core.SignInOutcome
import works.windmill.core.WalkHint
import works.windmill.system.Attempt
import works.windmill.system.BrowserWalk
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.SessionVault

// Where a walk to Apple's page waits for somebody.
sealed interface AppleStand {
    // For the person at Apple's page, with the last word that came from there without them.
    data class Away(val hint: WalkHint?) : AppleStand

    data class AsksWhose(val refusal: QuestionRefusal?) : AppleStand

    // For another try.
    data class Rests(val why: ProviderRefusal) : AppleStand
}

// How a walk ended that signed nobody in, and what it was for.
data class AppleWalkEnd(val wish: AppleWish, val end: AppleEnd)

// Where a walk has come to a stop. Two that say the same are two, and each is heard, so neither is a data class.
sealed interface AppleStop {
    class Waits(val stand: AppleStand) : AppleStop

    class Over(val end: AppleWalkEnd) : AppleStop
}

// Does for the library what only the phone can on the way to Apple's page and back, in this process or after another that died on it. It decides nothing.
@Stable
class AppleWalkKeeper(
    private val phone: PhoneDevice,
    private val doors: AccountDoors,
    private val vault: SessionVault,
    private val browser: BrowserWalk,
    private val seat: Seat,
    // It writes the credential down, and by that write the attempt is gone.
    private val signIn: suspend (OpenedSession) -> Unit,
    private val onNewerAppAlone: () -> Unit,
    private val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
) {
    private class Way(val walk: AppleWalk) {
        val wish = walk.wish()
        var carrying: Job? = null

        // Apple's account is open, and the phone is writing its session down.
        var isOpen = false
    }

    private val lane = phone.Lane()
    private var way by mutableStateOf<Way?>(null)
    private var beginning: Job? = null

    // An end stands until the pages have followed.
    var stop by mutableStateOf<AppleStop?>(null)
        private set

    val stand: AppleStand? get() = (stop as? AppleStop.Waits)?.stand

    val ended: AppleWalkEnd? get() = (stop as? AppleStop.Over)?.end

    // Whether something is done now that the person waits for.
    var isUnderWay by mutableStateOf(false)
        private set

    // What the walk that is under way is for.
    val wish: AppleWish? get() = way?.wish

    // Whoever presses again where the walk could not go on tries the same code once more. Any other press takes the place of whatever was under way, but for a second one in the same moment, which is one press.
    fun press(wish: AppleWish) {
        if (way?.wish == wish && stand is AppleStand.Rests) goOn() else begin(wish)
    }

    // What had no connection is asked again once there is one.
    fun hearNetwork() {
        if (stand == AppleStand.Rests(ProviderRefusal.NO_ANSWER)) goOn()
    }

    // Asked as the app starts. The walk of a process that died goes on where it stood.
    fun resume() {
        scope.launch {
            seat.untilSettled()
            if (way == null) takeUp(link = null)
        }
    }

    // A link opens the app, and may be what starts it. So it waits until it is known who is here and whether anybody walked. Where no attempt is of this phone, it is nobody's.
    fun hear(link: String) {
        scope.launch {
            seat.untilSettled()
            way?.hear(link) ?: takeUp(link)
        }
    }

    fun createAccount() {
        val asked = way ?: return

        asked.walk.createAccount()
        carry(asked)
    }

    // Returns once the service has judged the code, with why it proves no account.
    suspend fun proveAccount(email: String, code: String): QuestionRefusal? {
        val asked = way ?: return null

        asked.walk.proveAccount(email, code)
        carry(asked)
        asked.carrying?.join()
        return (stand as? AppleStand.AsksWhose)?.refusal
    }

    // The person goes without an answer. Whose account is open already is signed in, and has nothing left to leave.
    fun leave() {
        follow()
        val left = way
        if (left == null || left.isOpen) return

        take(null)
        tell(AppEvent.AuthSignedIn(SignInDoor.APPLE, SignInOutcome.CANCELLED))
        scope.launch { vault.forgetAttempt() }
    }

    fun follow() {
        if (ended != null) stop = null
    }

    private fun begin(wish: AppleWish) {
        if (beginning?.isActive == true) return

        beginning = scope.launch {
            val begun = lane.ask { it.beginAppleWalk(wish, seat.account) }
            phone.tell(begun.turn)

            tell(AppEvent.AuthSignInStarted(SignInDoor.APPLE))
            val walk = begun.walk
            if (walk == null) {
                stop = AppleStop.Over(AppleWalkEnd(wish, AppleEnd.Refused(ProviderRefusal.PROVIDER_FAILED)))
                tell(AppEvent.AuthSignedIn(SignInDoor.APPLE, SignInOutcome.FAILED))
                return@launch
            }
            take(walk)
        }
    }

    private fun goOn() {
        val resting = way ?: return

        resting.walk.goOn(seat.account)
        carry(resting)
    }

    // The attempt that a process before this one left, with the link that may have come back for it.
    private suspend fun takeUp(link: String?) {
        val attempt = vault.attempt() ?: return
        val walk = lane.ask { it.resumeAppleWalk(attempt.text, seat.account, link) }

        // Somebody pressed, or another link came first.
        val newer = way
        if (newer != null) {
            walk?.close()
            link?.let { newer.hear(it) }
            return
        }

        if (walk == null) vault.forgetAttempt() else take(walk)
    }

    private fun Way.hear(link: String) {
        walk.hearLink(link, seat.account)
        carry(this)
    }

    private fun take(walk: AppleWalk?) {
        way?.let { if (it.carrying?.isActive != true) it.walk.close() }
        stop = null
        isUnderWay = false

        way = walk?.let(::Way)
        way?.let(::carry)
    }

    // From one step to the next until it waits for somebody. Whoever says something meanwhile is heard by the step that follows.
    private fun carry(carried: Way) {
        if (carried.carrying?.isActive == true) return

        isUnderWay = true
        carried.carrying = scope.launch {
            while (way === carried && step(carried)) Unit

            if (way === carried) isUnderWay = false else carried.walk.close()
        }
    }

    // Does one step, and says whether another follows at once.
    private suspend fun step(carried: Way): Boolean {
        val walk = carried.walk

        when (val next = walk.next()) {
            AppleNext.KeepsAttempt -> walk.hearKept(vault.keep(Attempt(walk.attempt())))
            is AppleNext.OpensBrowser -> walk.hearBrowser(browser.open(next.path))
            is AppleNext.Calls -> next.call.use { send(carried, it) }
            is AppleNext.AwaitsLink -> return waits(AppleStand.Away(next.hint))
            is AppleNext.AsksWhose -> return waits(AppleStand.AsksWhose(next.refusal), (next.refusal as? QuestionRefusal.Provider)?.why)
            is AppleNext.Rests -> return waits(AppleStand.Rests(next.why), next.why)
            is AppleNext.Over -> {
                end(carried, next.end)
                return false
            }
        }
        return true
    }

    private fun waits(there: AppleStand, why: ProviderRefusal? = null): Boolean {
        stop = AppleStop.Waits(there)
        if (why == ProviderRefusal.NEWER_APP_ALONE) onNewerAppAlone()
        return false
    }

    // Whoever adds a door asks as themselves. Without their credential nothing is asked: the service would take them for somebody new.
    private suspend fun send(carried: Way, call: DoorCall) {
        val isAdding = carried.wish == AppleWish.ADD
        val session = if (isAdding) credential() else null

        if (isAdding && session == null) carried.walk.hearCall(null, ByteArray(0)) else doors.apple(carried.walk, call, session)

        // Whoever left meanwhile signs in by nothing that came after.
        val next = carried.walk.next()
        val opened = ((next as? AppleNext.Over)?.end as? AppleEnd.SignedIn)?.session
        if (way !== carried && opened != null) doors.end(Credential(opened.credential()))
    }

    private suspend fun credential(): Credential? = seat.account?.let { (vault.holding(it) as? Holding.Kept)?.credential }

    private suspend fun end(carried: Way, end: AppleEnd) {
        when (end) {
            is AppleEnd.SignedIn -> {
                carried.isOpen = true
                end.session.use { signIn(OpenedSession(it)) }
                // It is still there where the credential could not be written, and what it holds is spent all the same.
                if (way === carried && vault.attempt() != null) vault.forgetAttempt()
            }
            AppleEnd.Added, AppleEnd.Expired, AppleEnd.Dropped, is AppleEnd.Refused -> {
                vault.forgetAttempt()
                tell(AppEvent.AuthSignedIn(SignInDoor.APPLE, end.outcome))
            }
        }
        if (way !== carried) return

        way = null
        isUnderWay = false
        stop = if (end is AppleEnd.SignedIn) null else AppleStop.Over(AppleWalkEnd(carried.wish, end))
    }
}

private val AppleEnd.outcome: SignInOutcome
    get() = when (this) {
        is AppleEnd.SignedIn -> SignInOutcome.OK
        AppleEnd.Added -> SignInOutcome.LINKED
        AppleEnd.Dropped -> SignInOutcome.CANCELLED
        AppleEnd.Expired, is AppleEnd.Refused -> SignInOutcome.FAILED
    }
