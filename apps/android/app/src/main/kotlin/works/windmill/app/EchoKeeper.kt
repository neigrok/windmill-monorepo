package works.windmill.app

import android.os.SystemClock
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import java.time.LocalDate
import kotlin.time.AbstractLongTimeSource
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.DurationUnit
import kotlin.time.TimeMark
import kotlin.time.TimeSource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.core.AiUse
import works.windmill.core.AppEvent
import works.windmill.core.CallMethod
import works.windmill.core.EchoCall
import works.windmill.core.EchoStep as CountedStep
import works.windmill.core.HeldEchoes
import works.windmill.core.echoRequest
import works.windmill.journal.Echo
import works.windmill.journal.EchoStep
import works.windmill.journal.Echoes
import works.windmill.journal.Verdict
import works.windmill.system.Holding
import works.windmill.system.Method
import works.windmill.system.Network
import works.windmill.system.ServiceRequest
import works.windmill.system.SessionVault

// What the journal's service has found in the pages of whoever is signed in. It is held in memory alone and read anew as
// the journal comes to the front. After that the service is asked only while something may come of what was written last.
class EchoKeeper(
    private val phone: PhoneDevice,
    private val phoneFile: PhoneDevice.Lane,
    private val journal: JournalKeeper,
    private val aiAnswers: AiAnswersKeeper,
    private val network: Network,
    private val vault: SessionVault,
    private val tell: (AppEvent) -> Unit,
    private val clock: TimeSource = SinceBoot,
) : Echoes {
    // The page that was written last, here or on another device, by whom, and since when the service may have its words: none
    // until the network is there to take them.
    private data class Awaited(val account: String?, val day: LocalDate, val since: TimeMark?) {
        // What nobody signed in wrote is of whoever signs in next, as its page is. What somebody else wrote is nobody's here.
        fun leftTo(account: String?): Awaited? = when (this.account) {
            null -> copy(account = account)
            account -> this
            else -> null
        }
    }

    // What it hangs on whether the service is asked. As one of these changes, everything is read anew.
    private data class Grounds(val account: String?, val isOnline: Boolean, val isEchoesOn: Boolean?)

    private val awaited = MutableStateFlow<Awaited?>(null)
    private var isOnline by mutableStateOf(true)

    // One call at a time, so an answer that was asked for before a person said *Not useful* never comes in after it.
    private val carrying = Mutex()

    private var known by mutableStateOf<HeldEchoes?>(null)
    private val pages = mutableMapOf<LocalDate, State<List<Echo>>>()

    override var arrivedOn by mutableStateOf<LocalDate?>(null)
        private set

    override fun on(day: LocalDate): List<Echo> {
        val page = pages.getOrPut(day) { derivedStateOf { known?.let { journal.echoes(day, it) }.orEmpty() } }

        return page.value
    }

    override fun arrivalSeen() {
        arrivedOn = null
    }

    // Nothing is asked for while the person has not said whether an AI service may look for echoes. Where they said no,
    // those found before are still theirs, and no new ones come.
    override suspend fun watch() {
        val grounds = snapshotFlow { Grounds(journal.noEchoes()?.account(), isOnline, aiAnswers.answers?.isEchoesOn) }

        grounds.collectLatest { now ->
            val account = now.account ?: return@collectLatest
            if (!now.isOnline || aiAnswers.ask(AiUse.OPEN_JOURNAL) != null) return@collectLatest

            val today = journal.today()
            read(EchoCall.ReadAll(through = today.toString()), account, today)
            if (now.isEchoesOn == true) awaited.collectLatest { words -> words?.leftTo(account)?.let { lookFor(it, account) } }
        }
    }

    override suspend fun areFirst(): Boolean {
        val said = phoneFile.ask { it.introduceEchoes() }
        phone.tell(said.turn)

        return said.areFirst
    }

    // It is the answer of whoever saw these echoes, also where it has to wait.
    override suspend fun answer(day: LocalDate, verdict: Verdict): Boolean {
        val account = known?.account() ?: return false
        val page = day.toString()

        return when (verdict) {
            Verdict.Useful -> {
                tell(AppEvent.JournalEcho(CountedStep.USEFUL))
                on(day).filterNot(Echo::isUseful).all { carry(EchoCall.MarkUseful(page, it.day.toString()), account) }
            }
            Verdict.NotUseful -> {
                tell(AppEvent.JournalEcho(CountedStep.DISMISSED))
                carry(EchoCall.Dismiss(page), account)
            }
        }
    }

    override suspend fun followed(echo: Echo, from: LocalDate) {
        val account = known?.account() ?: return

        carry(EchoCall.Open(from.toString(), echo.day.toString()), account)
    }

    override fun tell(step: EchoStep) {
        val counted = when (step) {
            EchoStep.Opened -> CountedStep.SHEET_OPENED
            EchoStep.Shown -> CountedStep.SHOWN
            EchoStep.OpenedInFull -> CountedStep.READER_OPENED
            EchoStep.Followed -> CountedStep.FOLLOWED
            EchoStep.WentBack -> CountedStep.WENT_BACK
            EchoStep.Closed -> CountedStep.SHEET_CLOSED
        }
        tell(AppEvent.JournalEcho(counted))
    }

    // Something may come of the words that a page has now.
    fun hearWords(day: LocalDate) {
        awaited.value = Awaited(journal.noEchoes()?.account(), day, since = clock.markNow().takeIf { isOnline })
    }

    fun hearNetwork(isThere: Boolean) {
        if (isThere) awaited.update { it?.copy(since = it.since ?: clock.markNow()) }
        isOnline = isThere
    }

    // Whoever has signed out leaves nothing here. An answer still on its way is waited for, and goes with the rest. Says
    // whether there was anybody to let go of.
    suspend fun letGoOfOthers(): Boolean {
        awaited.update { it?.leftTo(journal.noEchoes()?.account()) }

        carrying.withLock {
            val left = known ?: return false
            if (left.account() == journal.noEchoes()?.account()) return false

            known = null
            arrivedOn = null
            return true
        }
    }

    // A service that does not answer is asked less and less often.
    private suspend fun lookFor(awaited: Awaited, account: String) {
        val since = awaited.since ?: return
        var pause = BETWEEN_LOOKS

        while (since.elapsedNow() < LONGEST_COMING) {
            delay(pause)
            val isAnswered = read(EchoCall.ReadPage(awaited.day.toString()), account, awaited.day)
            pause = if (isAnswered) BETWEEN_LOOKS else (pause * 2).coerceAtMost(LONGEST_PAUSE)
        }
    }

    // Whether the service answered. What the page did not have at the reading before is new there, and nothing is at the first.
    private suspend fun read(call: EchoCall, account: String, page: LocalDate): Boolean {
        val before = known?.takeIf { it.account() == account }?.let { on(page) }
        if (!carry(call, account)) return false

        val days = before?.map(Echo::day) ?: return true
        if (on(page).any { it.day !in days }) arrivedOn = page
        return true
    }

    // Whether the service did what was asked. It is asked for `account` alone: once its person has signed out, or without
    // a credential, it is not asked.
    private suspend fun carry(call: EchoCall, account: String): Boolean = carrying.withLock {
        val none = journal.noEchoes()?.takeIf { it.account() == account } ?: return false
        val before = known?.takeIf { it.account() == account } ?: none
        val credential = when (val holding = vault.holding(account)) {
            is Holding.Kept -> holding.credential
            Holding.Nothing, Holding.Unknown -> return false
        }

        val asked = checkNotNull(echoRequest(call)) { "a day of Kotlin's is none of the journal's" }
        val method = when (asked.method) {
            CallMethod.GET -> Method.GET
            CallMethod.POST -> Method.POST
            CallMethod.DELETE -> Method.DELETE
        }
        val body = if (method == Method.POST) "" else null
        val request = ServiceRequest(asked.path, headers = emptyMap(), credential, body, LONGEST_ANSWER, method)

        val began = TimeSource.Monotonic.markNow()
        val answer = withTimeoutOrNull(LONGEST_WAIT) { network.send(request) }
        val took = began.elapsedNow().inWholeMilliseconds.toUInt()

        val status = answer?.status?.toUShort()
        val heard = withContext(Dispatchers.Default) { before.hear(call, status, answer?.body ?: ByteArray(0)) }
        heard.failure?.let { tell(AppEvent.ApiRequestFailed(asked.operation, it, status, took)) }

        known = heard.echoes ?: return false
        true
    }

    // It goes on while the phone sleeps.
    private object SinceBoot : AbstractLongTimeSource(DurationUnit.NANOSECONDS) {
        override fun read() = SystemClock.elapsedRealtimeNanos()
    }

    private companion object {
        val BETWEEN_LOOKS = 15.seconds
        val LONGEST_PAUSE = 4.minutes

        // The service leaves a page at rest for an hour at most after a save, and then takes seconds to look at it
        // (journal-service.md §7.2). The rest is room for one that is busy.
        val LONGEST_COMING = 70.minutes

        val LONGEST_WAIT = 30.seconds

        // An account's echoes are no longer than 3 MiB in the service's own count.
        const val LONGEST_ANSWER = 4L * 1024 * 1024
    }
}
