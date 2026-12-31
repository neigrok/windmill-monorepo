package works.windmill.app.account

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.TimeSource
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.app.BrokenStores
import works.windmill.app.PhoneDevice
import works.windmill.app.ServiceCalls
import works.windmill.app.syncing.Shown
import works.windmill.core.AccountProgress
import works.windmill.core.AccountTurn
import works.windmill.core.AccountWaiting
import works.windmill.core.ApiFailure
import works.windmill.core.AppEvent
import works.windmill.core.ClientOperation
import works.windmill.core.DeletionStep
import works.windmill.core.Device
import works.windmill.core.DoorCall
import works.windmill.core.FirstHello
import works.windmill.core.HelloAnswer
import works.windmill.core.JoinChoice
import works.windmill.core.LaneName
import works.windmill.core.LeaveAnswer
import works.windmill.core.PhoneHoldings
import works.windmill.core.RestoreDoor
import works.windmill.core.RestoreOutcome
import works.windmill.core.Restored
import works.windmill.core.SignInDoor
import works.windmill.core.SignInOutcome
import works.windmill.core.SignedIn
import works.windmill.core.TimedAnswer
import works.windmill.system.Credential
import works.windmill.system.GoogleSheet
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.ServiceRequest
import works.windmill.system.Session
import works.windmill.system.SessionVault

// Takes down what the phone shows of a product outside the app.
fun interface OutsideApp {
    suspend fun clear(lane: LaneName)
}

// Who is signed in, as the screens name them. One who is paused signs in again before anything of theirs goes on.
data class Person(val account: String, val name: String, val email: String, val isPaused: Boolean) {
    // The name and the address are for their own pages alone.
    override fun toString() = "Person"
}

// Whose the rooms are.
sealed interface Whose {
    data object Phones : Whose

    data class Persons(val person: Person) : Whose
}

// Whose place at the services it is that a request is made from.
interface Seat {
    // Whoever is signed in, paused or not, as far as that is known now.
    val account: String?

    // Returns once it is certain, and the phone could read what it keeps. Where it cannot just now, whoever asks waits for the next try.
    suspend fun untilSettled()
}

// Carries a change of account from one standstill to the next, does for the library what only the phone can, and shows where it waits for the person. It decides nothing.
class AccountKeeper(
    private val phone: PhoneDevice,
    private val network: Network,
    private val vault: SessionVault,
    private val outside: OutsideApp,
    private val shown: Shown,
    val stores: BrokenStores,
    private val tell: (AppEvent) -> Unit,
    // It is known whose the phone is, and nothing of the account is under way.
    private val rested: () -> Unit,
    private val scope: CoroutineScope,
    // None where the phone has no way to show it.
    private val google: GoogleSheet? = null,
) : Seat {
    private val lane = phone.Lane()
    private val doors = AccountDoors(network, tell)
    private val calls = ServiceCalls(network, tell)
    private val ending = Mutex()

    // One sign-in is saved and begun before the next is looked at.
    private val entering = Mutex()
    private var carrying: Job? = null
    private var leaving: Leaving? = null
    private var isSigningIn = false

    // Whoever is on their way in since this process, for as long as it may have to be begun again.
    private var opened: OpenedSession? = null

    // The way that the last sign-in of this process came by.
    var signInDoor: SignInDoor? = null
        private set

    // Whether the stores and the file of the credentials have said who is here, with no change of account under way.
    private val isSettled = MutableStateFlow(false)

    // Where the change of account came to rest, and none while it is under way.
    var progress by mutableStateOf<AccountProgress?>(null)
        private set

    // Where it came to rest the last time, which stands while a new try is under way.
    var lastRest by mutableStateOf<AccountProgress?>(null)
        private set

    // None until the stores have said so.
    var whose by mutableStateOf<Whose?>(null)
        private set

    // Somebody began to sign in, and no store has taken them in yet. Where the stores do not say, it stands as it was.
    var isJoining by mutableStateOf(false)
        private set

    // Whether the account has all that was made on this phone, and none until the stores have said so.
    var isBackedUp by mutableStateOf<Boolean?>(null)
        private set

    // What the phone holds that nobody is signed in on, and none until that was counted since the last person was here.
    var holdings by mutableStateOf<PhoneHoldings?>(null)
        private set

    // The last sign-out came to nothing, and its person is still signed in.
    var couldNotLeave by mutableStateOf(false)
        private set

    // Its person deletes the account, and nothing has come of it yet.
    var isDeleting by mutableStateOf(false)
        private set

    // Until when the account that was deleted here can be brought back, in milliseconds since 1970, also where the phone could not let go of it yet. None once somebody signs in, or where the stores do not say.
    var closedUntil by mutableStateOf<Long?>(null)
        private set

    // Something of the account that was deleted is on this phone yet. A store may hold it though nobody is signed in any more.
    val isStillHere: Boolean get() = closedUntil != null && progress != AccountProgress.Rests

    // Somebody was signed in, and nobody is now, or was deleted here before this process and nobody has read it. It stands until the pages have followed.
    var hasLeft by mutableStateOf(false)
        private set

    // What a process before this one left undone. It returns once the stores know whether they may ask anything, and the rest goes on beside the app.
    suspend fun resume() {
        val isKnown = CompletableDeferred<Unit>()
        carry(isKnown) { device, kept -> device.resumeAccount(kept) }

        isKnown.await()
        scope.launch {
            carrying?.join()
            tell(AppEvent.AuthRestore(restored(), isNewPhone = lane.ask { it.shell() }.isCopied))
        }
    }

    override val account: String? get() = (whose as? Whose.Persons)?.person?.account

    override suspend fun untilSettled() {
        isSettled.first { it }
    }

    // It returns where the sign-in came to rest, and whether there was one.
    suspend fun signIn(session: OpenedSession, door: SignInDoor = SignInDoor.EMAIL): Boolean {
        val begun = entering.withLock { enter(session, door) }
        begun?.join()

        return begun != null
    }

    // By the key that came along from the last phone, once its door is over. Whoever was quicker by hand stays, and the session that the key opened is ended.
    suspend fun signIn(door: RestoreDoor): Boolean {
        val begun = entering.withLock {
            val kept = vault.sessions().orEmpty().map(Session::account)
            val ended = lane.ask { it.endRestore(door, kept) }
            phone.tell(ended.turn)

            when (val restored = ended.restored) {
                is Restored.SignsIn -> restored.session.use { enter(OpenedSession(it), SignInDoor.RESTORE_KEY) }
                is Restored.EndsSession -> {
                    val unwanted = restored.session.use { Credential(it.credential()) }
                    scope.launch { doors.end(unwanted) }
                    null
                }
                Restored.Nothing -> null
            }
        }
        begun?.join()

        return begun != null
    }

    // The credential is on the disk before any store hears of the account. Where it cannot be written nobody signs in, and the session is ended again.
    private suspend fun enter(session: OpenedSession, door: SignInDoor): Job? {
        signInDoor = door
        if (!vault.keep(Session(session.account, session.credential))) {
            tell(AppEvent.ClientError(ClientOperation.KEEP_SESSION))
            tell(AppEvent.AuthSignedIn(door, SignInOutcome.FAILED))
            scope.launch { doors.end(session.credential) }
            return null
        }

        isSigningIn = true
        isJoining = true
        opened = session
        return begin(session)
    }

    private fun begin(session: OpenedSession) = carry { device, kept -> device.beginSignIn(session.account, session.name, session.email, kept) }

    fun answer(choice: JoinChoice) {
        val asked = (progress as? AccountProgress.Asks)?.asked.orEmpty()
        asked.forEach { tell(AppEvent.RoomAdoptionAnswered(it.lane, isAdded = choice == JoinChoice.ADD)) }

        carry { device, kept -> device.answerJoinQuestion(choice, kept) }
    }

    // Whoever is on their way in is the last whose credential was saved. Where it is gone already nothing holds the sign-in up.
    fun turnAway() {
        endSignIn(SignInOutcome.CANCELLED)

        carry { device, kept ->
            kept.lastOrNull()?.let { account -> device.cancelSignIn(account, kept) } ?: device.resumeAccount(kept)
        }
    }

    // Held for as long as the person sees that they are asked, and over with their answer. While the question stands no store asks a service for anything, so whoever goes without a word stays signed in, and the stores go on. An answer that was given goes on too.
    suspend fun askToLeave(account: String) {
        val asked = Leaving()
        leaving = asked
        couldNotLeave = false
        carry { device, kept -> device.beginSignOut(account, kept) }

        try {
            asked.isOver.await()
        } finally {
            if (leaving === asked) leaving = null
            if (!asked.isOver.isCompleted) goOnAsBefore()
        }
    }

    // Where more was made since it was counted, the person is asked once more, and the question is held on.
    fun answer(answer: LeaveAnswer) {
        carry { device, kept -> device.answerSignOut(answer, kept) }
    }

    // Its person deletes the account. What follows goes on though nobody looks, and nothing here is touched before the server said that the account is closed.
    fun delete(account: String) {
        carry { device, kept -> device.beginClosing(account, kept) }
        isDeleting = true
    }

    // Its person has read until when a sign-in brings it back.
    fun forgetClosedUntil() {
        closedUntil = null
        scope.launch { phone.tell(lane.ask(Device::forgetClosedUntil)) }
    }

    // Whatever is shut is tried first, and may be broken for good. A sign-in that a shut store held up is one that no store heard of, so whoever is on their way in begins again.
    fun tryAgain() = stores.tryAgain((lastRest as? AccountProgress.Shut)?.stores.orEmpty()) {
        val held = opened.takeIf { isJoining } ?: return@tryAgain goOnAsBefore()

        begin(held)
    }

    fun followLeaving() {
        hasLeft = false
    }

    // The stores send, and may be refused, while nobody changes the account. So whoever shows how it stands looks again. What a change of account says of it meanwhile is newer.
    suspend fun look() {
        val looked = lane.ask { it.isBackedUp() }
        phone.tell(looked.turn)
        isBackedUp = looked.isBackedUp

        val before = whose
        val found = whose()
        if (before is Whose.Persons && found is Whose.Persons && whose === before) whose = found
    }

    // The rooms fill behind the pages that tell of them, so each of these counts anew as it comes to the front.
    suspend fun count() {
        val counted = lane.ask(Device::holdings)
        phone.tell(counted.turn)
        holdings = counted.holdings
    }

    // Whatever waits is tried again.
    fun goOnAsBefore() {
        carry { device, kept -> device.resumeAccount(kept) }
    }

    // What the phone could not read the last time may be readable now, a deletion that brought no answer may bring one, and a closed account that could not leave may leave. A sign-in that is held up waits for its person's own word.
    fun lookAgain() {
        val rest = progress ?: return

        val isUnread = !isSettled.value && !isJoining
        val isUnanswered = (rest as? AccountProgress.NotClosed)?.isUnanswered == true
        if (isUnread || isUnanswered || isStillHere) goOnAsBefore()
    }

    // Of all the sessions that the server is still to end. Asked as one ends, and as the network or the person comes back.
    fun endSessions() {
        scope.launch {
            if (!ending.tryLock()) return@launch
            try {
                for (ended in vault.ended()) if (doors.end(ended)) vault.strikeOff(ended)
            } finally {
                ending.unlock()
            }
        }
    }

    // What is said last takes the place of whatever was still under way: the library reads anew where that stands. Each word reaches the library, in its order, though another follows in the same moment: the scope runs them on one thread, as they came.
    private fun carry(isKnown: CompletableDeferred<Unit>? = null, said: (Device, List<String>) -> AccountTurn): Job {
        val carried = carrying
        progress = null
        isDeleting = false
        isSettled.value = false

        return scope.launch {
            try {
                var reached = withContext(NonCancellable) {
                    carried?.cancelAndJoin()
                    say(said)
                }
                if (isKnown != null) closedUntil = closedUntil()
                isKnown?.complete(Unit)

                val waiting = Patience()
                while (true) {
                    ensureActive()
                    reached = onward(reached, waiting) ?: break
                }
                val until = closedUntil()
                val found = whose()

                // Nothing is waited for between these, so no page sees that nobody is here before it is told that somebody left.
                val wasHere = whose is Whose.Persons || isKnown != null && until != null
                whose = found
                if (found is Whose.Persons) holdings = null
                closedUntil = until
                if (wasHere && found == Whose.Phones) hasLeft = true

                val sessions = vault.sessions()
                if (whose != null) isJoining = whose == Whose.Phones && sessions.orEmpty().isNotEmpty()
                if (!isJoining) opened = null
                isSettled.value = whose != null && sessions != null
                progress = reached
                lastRest = reached
                told(reached)
                isDeleting = false

                val isAsked = reached is AccountProgress.AsksToLeave
                if (!isAsked) leaving?.isOver?.complete(Unit)
                if (isAsked && leaving == null) goOnAsBefore()
            } finally {
                isKnown?.complete(Unit)
            }
        }.also { carrying = it }
    }

    private suspend fun whose(): Whose? = when (val found = signedIn()) {
        null -> null
        SignedIn.Nobody -> Whose.Phones
        is SignedIn.Account -> Whose.Persons(Person(found.account, found.name, found.email, isPaused = false))
        is SignedIn.Paused -> Whose.Persons(Person(found.account, found.name, found.email, isPaused = true))
    }

    private suspend fun closedUntil(): Long? {
        val found = lane.ask { it.closedUntil() }
        phone.tell(found.turn)

        return found.epochMillis
    }

    private suspend fun signedIn(): SignedIn? {
        val found = lane.ask { it.signedIn() }
        phone.tell(found.turn)

        return found.signedIn
    }

    private fun endSignIn(outcome: SignInOutcome) {
        val door = signInDoor
        if (isSigningIn && door != null) tell(AppEvent.AuthSignedIn(door, outcome))
        isSigningIn = false
    }

    // A sign-in is told once it is whole, and what holds up either change as it stands.
    private fun told(reached: AccountProgress) = when (reached) {
        is AccountProgress.Rests -> {
            endSignIn(SignInOutcome.OK)
            rested()
        }
        is AccountProgress.Shut, is AccountProgress.Failed -> {
            if (leaving != null) {
                couldNotLeave = true
                tell(AppEvent.AuthSignOutRefused)
            }
            tellDeletionFailed()
            if (isSigningIn) tell(AppEvent.ClientError(ClientOperation.SIGN_IN))
            isSigningIn = false
        }
        is AccountProgress.NotClosed -> tellDeletionFailed()
        is AccountProgress.Waits, is AccountProgress.Taken -> {
            endSignIn(SignInOutcome.FAILED)
        }
        is AccountProgress.Asks,
        is AccountProgress.AsksToLeave,
        is AccountProgress.Greets,
        is AccountProgress.Forgets,
        is AccountProgress.Sends,
        is AccountProgress.Clears,
        is AccountProgress.Calls,
        -> Unit
    }

    // Once for each time that its person asked for it, and not for what the phone asks by itself afterwards.
    private fun tellDeletionFailed() {
        if (isDeleting) tell(AppEvent.AccountDelete(DeletionStep.FAILED))
    }

    // Whoever's session is not on this phone is paused from the first request on, which may not have been made yet.
    private suspend fun restored(): RestoreOutcome = when (val found = signedIn()) {
        null -> RestoreOutcome.FAILED
        SignedIn.Nobody -> RestoreOutcome.ANONYMOUS
        is SignedIn.Paused -> RestoreOutcome.PAUSED
        is SignedIn.Account -> when (vault.holding(found.account)) {
            is Holding.Kept, Holding.Unknown -> RestoreOutcome.SIGNED_IN
            Holding.Nothing -> RestoreOutcome.PAUSED
        }
    }

    // What the phone does at a standstill, and how far the change came then. None where it is the person's turn, or nobody's.
    private suspend fun onward(reached: AccountProgress, waiting: Patience): AccountProgress? = when (reached) {
        is AccountProgress.Greets -> greet(reached.hellos, reached.longestMillis.toLong().milliseconds)
        is AccountProgress.Forgets -> forget(reached.account)
        is AccountProgress.Sends -> send(reached.longestMillis.toLong().milliseconds, waiting)
        is AccountProgress.Clears -> {
            outside.clear(reached.lane)
            say { device, kept -> device.clearShowings(reached.lane, kept) }
        }
        is AccountProgress.Calls -> reached.call.use { call -> close(call, reached.account) }
        is AccountProgress.Rests,
        is AccountProgress.Asks,
        is AccountProgress.AsksToLeave,
        is AccountProgress.Waits,
        is AccountProgress.Taken,
        is AccountProgress.NotClosed,
        is AccountProgress.Shut,
        is AccountProgress.Failed,
        -> null
    }

    // One word to the library, with what comes of it done for the stores: a call that began is told whole, whoever stops waiting.
    private suspend fun say(word: (Device, List<String>) -> AccountTurn): AccountProgress = withContext(NonCancellable) {
        val kept = vault.sessions() ?: return@withContext AccountProgress.Failed

        say(kept, word)
    }

    private suspend fun say(kept: List<Session>, word: (Device, List<String>) -> AccountTurn): AccountProgress = withContext(NonCancellable) {
        val said = lane.ask { device -> word(device, kept.map(Session::account)).also { phone.tell(it.turn) } }
        said.turn.changed.forEach { lane -> scope.launch { shown.readAgain(lane) } }

        said.progress
    }

    private suspend fun greet(hellos: List<FirstHello>, longest: Duration): AccountProgress {
        val account = hellos.first().account
        val credential = when (val holding = vault.holding(account)) {
            is Holding.Kept -> holding.credential
            // It was refused and let go of, and a sign-in that no credential is left for ends there.
            Holding.Nothing -> return say { device, kept -> device.cancelSignIn(account, kept) }
            Holding.Unknown -> return AccountProgress.Failed
        }

        val answers = coroutineScope {
            hellos.map { hello -> async { HelloAnswer(hello.lane, withTimeoutOrNull(longest) { answer(hello, credential) }) } }.awaitAll()
        }
        val reached = say { device, kept -> device.hearFirstHellos(account, answers, kept) }

        // One that was refused is let go of at once, so that no start greets a service with it again.
        if (reached == AccountProgress.Waits(AccountWaiting.CREDENTIAL)) vault.end(account)
        return reached
    }

    private suspend fun answer(hello: FirstHello, credential: Credential): TimedAnswer? {
        val request = hello.request
        val headers = mapOf("Sync-Schema" to request.schema.toString())
        val addressed = ServiceRequest(request.path, headers, credential, request.body, request.longestAnswer.toLong())

        val sentAt = phone.moment()
        val answer = network.send(addressed) ?: return null
        return TimedAnswer(answer.status.toUShort(), answer.body, sentAt, phone.moment())
    }

    // One call of a deletion, with the session of its account where the phone keeps one. Nothing takes it back once it is sent, and the server may say only once that the account is closed. So the answer is heard whoever stops waiting, though the phone cannot read just then what it keeps.
    private suspend fun close(call: DoorCall, account: String): AccountProgress = withContext(NonCancellable) {
        val credential = when (val holding = vault.holding(account)) {
            is Holding.Kept -> holding.credential
            // The library asks without a session where the phone keeps none.
            Holding.Nothing -> null
            Holding.Unknown -> return@withContext AccountProgress.Failed
        }

        calls.carry(call, credential) { status, body ->
            var failure: ApiFailure? = null
            val reached = say(vault.sessions().orEmpty()) { device, kept ->
                device.hearClosing(status, body, kept).also { failure = it.failure }.accountTurn
            }
            reached to failure
        }
    }

    private suspend fun forget(account: String): AccountProgress {
        if (!vault.end(account)) return AccountProgress.Failed

        endSessions()
        google?.let { scope.launch { it.forget() } }
        return say { device, kept -> device.goOnWithAccount(kept) }
    }

    // The driver sends meanwhile, and the library is asked again and again whether anything is left.
    private suspend fun send(longest: Duration, waiting: Patience): AccountProgress {
        if (waiting.isOver(longest)) return say { device, kept -> device.stopSending(kept) }

        delay(BETWEEN_LOOKS)
        return say { device, kept -> device.goOnWithAccount(kept) }
    }

    // One asking, for as long as somebody shows it.
    private class Leaving {
        val isOver = CompletableDeferred<Unit>()
    }

    // Counts from the first time it is asked.
    private class Patience {
        private var since: TimeSource.Monotonic.ValueTimeMark? = null

        fun isOver(longest: Duration): Boolean {
            val began = since ?: TimeSource.Monotonic.markNow().also { since = it }

            return began.elapsedNow() >= longest
        }
    }

    private companion object {
        val BETWEEN_LOOKS = 100.milliseconds
    }
}
