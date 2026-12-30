package works.windmill.app.ai

import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.app.PhoneDevice
import works.windmill.core.ApiOperation
import works.windmill.core.AppEvent
import works.windmill.core.DoorFault
import works.windmill.core.DoorRequest
import works.windmill.core.PassAsked
import works.windmill.core.PassStep
import works.windmill.core.PassUse
import works.windmill.core.SignedIn
import works.windmill.core.SignedPass
import works.windmill.system.Credential
import works.windmill.system.Credentials
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.SessionVault

// What came of asking for a pass.
sealed interface Passed {
    class Ready(val pass: SignedPass) : Passed

    // No answer came.
    data object Lost : Passed

    class Refused(val code: String) : Passed
}

// Carries the requests to the backend's doors that let this phone to the AI service, and keeps what they give. The library decides which is next. One question is asked at a time, so those that come together share what the first of them brought.
class AiPasses(
    private val phone: PhoneDevice,
    private val lane: PhoneDevice.Lane,
    private val network: Network,
    private val vault: SessionVault,
    private val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
) {
    private val asking = Mutex()

    // The backend gave it and the phone could not write it. It is written before anything else is asked.
    private var unwritten: Credential? = null

    // `expired` is the number of the pass that the service would not take any more. Whoever stops waiting stops nothing on its way.
    suspend fun pass(usage: PassUse, expired: ULong?): Passed = scope.async {
        asking.withLock { found(usage, expired) }
    }.await()

    // A pass states the plan that its person had as it was signed, so whoever asks about that needs one signed now.
    suspend fun newPass(usage: PassUse): Passed = scope.async {
        asking.withLock {
            lane.ask { it.forgetPass() }
            found(usage, expired = null)
        }
    }.await()

    // The account has come to rest, or the network is back. The backend is told whose the installation is, once.
    fun settle() {
        scope.launch {
            asking.withLock { bind() }
        }
    }

    private suspend fun found(usage: PassUse, expired: ULong?): Passed {
        while (true) {
            if (!hasWritten()) return UNKEPT
            val held = vault.credentials(usage.account) ?: return UNKEPT
            if (usage.account != null && held.session == null) return SIGNED_OUT

            val next = lane.ask { it.nextPassStep(usage, isInstalled = held.installation != null, expired) }
            phone.tell(next.turn)
            when (val step = next.step) {
                is PassStep.Serves -> return Passed.Ready(step.pass)
                is PassStep.Refused -> return Passed.Refused(step.code)
                is PassStep.NeedsPass -> return signed(step.asked, held)
                is PassStep.NeedsInstallation -> install(step.request)?.let { return it }
            }
        }
    }

    // None where the phone has its installation now.
    private suspend fun install(request: DoorRequest): Passed? {
        val (answer, took) = post(request, Credentials(session = null, installation = null), LONGEST_INSTALLING)
        val given = lane.ask { it.hearInstallation(answer?.status?.toUShort(), answer?.body ?: ByteArray(0)) }
        phone.tell(given.turn)
        given.fault?.let { return failed(ApiOperation.REQUEST_INSTALLATION, it, answer, took) }

        unwritten = given.installation?.let { Credential(it.credential()) }
        return null
    }

    private suspend fun signed(asked: PassAsked, held: Credentials): Passed {
        val (answer, took) = post(asked.request(), held, LONGEST_WAIT)
        val signed = lane.ask { it.hearPass(asked, answer?.status?.toUShort(), answer?.body ?: ByteArray(0)) }
        phone.tell(signed.turn)

        val pass = signed.pass ?: return failed(ApiOperation.REQUEST_PASS, checkNotNull(signed.fault), answer, took)
        return Passed.Ready(pass)
    }

    private suspend fun bind() {
        if (!hasWritten()) return
        val found = lane.ask { it.signedIn() }
        phone.tell(found.turn)
        val account = (found.signedIn as? SignedIn.Account)?.account ?: return
        val held = vault.credentials(account) ?: return
        val installation = held.installation ?: return
        if (installation.isSettled || held.session == null) return

        val request = lane.ask { it.bindingRequest() }
        val (answer, took) = post(request, held, LONGEST_WAIT)
        val settled = lane.ask { it.hearBinding(answer?.status?.toUShort(), answer?.body ?: ByteArray(0)) }
        phone.tell(settled.turn)

        val fault = settled.fault
        if (fault == null) vault.settleInstallation() else failed(ApiOperation.BIND_INSTALLATION, fault, answer, took)
    }

    // Whether what the backend gave is on the disk.
    private suspend fun hasWritten(): Boolean {
        val given = unwritten ?: return true
        if (vault.install(given)) unwritten = null

        return unwritten == null
    }

    private suspend fun post(request: DoorRequest, held: Credentials, longest: Duration): Pair<ServiceAnswer?, Duration> {
        val headers = held.installation?.let { mapOf("X-Windmill-Installation" to it.credential.token) }.orEmpty()
        val began = TimeSource.Monotonic.markNow()
        val sent = ServiceRequest(request.path, headers, held.session, request.body, LONGEST_ANSWER)

        return withTimeoutOrNull(longest) { network.send(sent) } to began.elapsedNow()
    }

    private fun failed(operation: ApiOperation, fault: DoorFault, answer: ServiceAnswer?, took: Duration): Passed {
        tell(AppEvent.ApiRequestFailed(operation, fault.failure, answer?.status?.toUShort(), took.inWholeMilliseconds.toUInt()))

        return fault.code?.let(Passed::Refused) ?: Passed.Lost
    }

    private companion object {
        val LONGEST_WAIT = 10.seconds
        val LONGEST_INSTALLING = 30.seconds
        const val LONGEST_ANSWER = 64L * 1024
        // The library's words for credentials that cannot be read or written, and for a session that is gone.
        val UNKEPT = Passed.Refused("invalid-answer")
        val SIGNED_OUT = Passed.Refused("unauthenticated")
    }
}
