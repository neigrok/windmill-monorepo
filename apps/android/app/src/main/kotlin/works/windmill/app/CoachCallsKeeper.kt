package works.windmill.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountDoors
import works.windmill.app.account.Person
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.ai.AllowanceReader
import works.windmill.app.ai.AskedTurn
import works.windmill.app.ai.CoachTurns
import works.windmill.app.ai.RunningTurn
import works.windmill.coach.AnswerReport
import works.windmill.coach.AwaitedAnswer
import works.windmill.coach.CoachCalls
import works.windmill.coach.CoachRefusal
import works.windmill.coach.CoachStands
import works.windmill.coach.FieldKey
import works.windmill.core.AiAsk
import works.windmill.core.AiChoice
import works.windmill.core.AiUse
import works.windmill.core.CoachAccess
import works.windmill.core.LaneName
import works.windmill.core.TurnOver
import works.windmill.core.TurnRefusal
import works.windmill.design.over.ReportTrouble
import works.windmill.system.Holding
import works.windmill.system.SessionVault

// Whose Coach is asked, and what an account can do for it.
class CoachSeat(
    val person: Person?,
    val isChanging: Boolean,
    val isOffline: Boolean,
    val onSignIn: () -> Unit,
    val onUpdate: () -> Unit,
)

// Asks one product's Coach, from the tap to the end of the answer, and knows why the last question was not taken and whether the
// next one would be. The first one waits for a person's word about the AI service. It outlives the screen, on the main thread.
class CoachCallsKeeper(
    private val product: LaneName,
    private val store: CoachQuestions,
    private val turns: CoachTurns,
    private val aiAnswers: AiAnswersKeeper,
    private val allowances: AllowanceReader,
    private val doors: AccountDoors,
    private val vault: SessionVault,
    private val scope: CoroutineScope,
) {
    // What a question waits for, until its person has chosen.
    class Consent(val ask: AiAsk) {
        internal val choice = CompletableDeferred<AiChoice>()

        fun answer(choice: AiChoice) {
            this.choice.complete(choice)
        }
    }

    var consent by mutableStateOf<Consent?>(null)
        private set

    // Why the last question was not taken, for whoever asked it and for nobody after them. A turn may end as the account changes.
    private class Refused(val account: String?, val why: NotTaken)

    private sealed interface NotTaken {
        data class ByService(val refusal: TurnRefusal) : NotTaken

        data class HeldUp(val by: RunningTurn) : NotTaken
    }

    private var refused by mutableStateOf<Refused?>(null)

    fun calls(seat: CoachSeat): CoachCalls {
        val person = seat.person
        val notTaken = refused?.takeIf { it.account == person?.account }?.why
        val running = turns.running
        val own = running?.takeIf { it.lane == product }
        val others = running?.takeIf { it.lane != product }
        val isPaused = person?.isPaused == true
        val stands = when {
            seat.isChanging -> CoachStands.AccountChanges
            person != null && notTaken is NotTaken.ByService && notTaken.refusal.why == CoachAccess.SWITCHED_OFF -> CoachStands.Absent
            else -> CoachStands.Open
        }

        return CoachCalls(
            stands,
            isSignedIn = person != null,
            isPaused,
            own?.let { AwaitedAnswer(it.conversation, it.isStopping, it.textWrites, it.isReconnecting) },
            seat.isOffline,
            when (notTaken) {
                is NotTaken.ByService -> shownRefusal(notTaken.refusal)
                is NotTaken.HeldUp -> others?.takeIf { it === notTaken.by }?.let { answersElsewhere(it.lane) }
                null -> null
            },
            onOpen = { if (!isPaused && !seat.isOffline) lookAhead(person?.account) },
            onSend = { field, conversation ->
                if (isPaused) refuse(person.account, CoachAccess.SIGN_IN) else send(person?.account, field, conversation)
            },
            onStop = turns::stop,
            onSignIn = seat.onSignIn.takeIf { person == null || isPaused },
            onUpdate = seat.onUpdate,
            onReport = { report -> sendReport(person?.account, report) },
        )
    }

    // The conversation that the question stands in now, or none where it is still in its field.
    private suspend fun send(account: String?, field: FieldKey, conversation: String?): String? {
        refused = null
        if (!isTurnedOn()) return null

        val question = store.question(field) ?: return refuse(account, CoachAccess.DID_NOT_ANSWER)
        val turn = when (val asked = turns.ask(field) { device, whose -> question.begin(device, conversation, whose) }) {
            is AskedTurn.Runs -> asked.turn
            is AskedTurn.HeldUp -> {
                refused = Refused(account, NotTaken.HeldUp(asked.by))
                return null
            }
            AskedTurn.NotSent -> return refuse(account, CoachAccess.DID_NOT_ANSWER)
        }
        scope.launch { refused = turn.findEnd().refusal?.let { Refused(account, NotTaken.ByService(it)) } }

        return turn.findConversation()
    }

    // What holds the next question up is known before it is typed. The AI service is asked for nothing until its person has
    // turned Coach on.
    private suspend fun lookAhead(account: String?) {
        val before = refused
        val stands = (before?.why as? NotTaken.ByService)?.refusal?.why
        if (stands?.mayBeOver == false || turns.running != null || aiAnswers.ask(AiUse.SEND_TO_COACH) != null) return

        val left = allowances.read(account) ?: return
        if (refused !== before || turns.running != null) return

        refused = left.refusal?.let { Refused(account, NotTaken.ByService(it)) }
    }

    private fun refuse(account: String?, why: CoachAccess): String? {
        refused = Refused(account, NotTaken.ByService(TurnRefusal(why, returnsAtMs = null)))

        return null
    }

    private suspend fun isTurnedOn(): Boolean {
        val ask = aiAnswers.ask(AiUse.SEND_TO_COACH) ?: return true
        val asked = Consent(ask)
        consent = asked

        return try {
            asked.choice.await() == AiChoice.TURN_ON
        } finally {
            if (consent === asked) consent = null
        }
    }

    // Whoever has no session that holds may report an answer too.
    private suspend fun sendReport(account: String?, report: AnswerReport): ReportTrouble? {
        val call = store.report(report) ?: return ReportTrouble.NotTaken
        val session = when (val holding = account?.let { vault.holding(it) }) {
            is Holding.Kept -> holding.credential
            Holding.Nothing, Holding.Unknown, null -> null
        }

        return call.use { doors.report(it, session) }
    }

    fun hearNetworkBack() {
        val notTaken = refused?.why
        if (notTaken is NotTaken.ByService && notTaken.refusal.why == CoachAccess.OFFLINE) refused = null
    }

    // The account has come to rest. What was said to the one before says nothing to this one.
    fun letGoOfOthers() {
        consent?.answer(AiChoice.DISMISSED)
        refused = null
    }
}

// How an answer ended is said in its conversation. Here stands why there is none, and what holds the next question up too.
private val TurnOver.refusal: TurnRefusal?
    get() = when (this) {
        is TurnOver.Withdrawn -> refusal
        is TurnOver.Unrecorded -> refusal
        is TurnOver.Recorded -> refusal?.takeIf { it.why.lasts }
        TurnOver.Gone -> null
    }

private val CoachAccess.lasts: Boolean
    get() = when (this) {
        CoachAccess.ALLOWANCE_USED, CoachAccess.ALLOWANCE_HELD, CoachAccess.ALLOWANCE_TOO_SMALL, CoachAccess.ALLOWANCE_LACKS_ROOM,
        CoachAccess.DAY_USED, CoachAccess.MONTH_USED, CoachAccess.SIGN_IN, CoachAccess.UPDATE, CoachAccess.SWITCHED_OFF -> true
        CoachAccess.PLACES_TAKEN, CoachAccess.BUSY, CoachAccess.OFFLINE, CoachAccess.LOG_ARRIVING, CoachAccess.DID_NOT_ANSWER -> false
    }

// Whether what is left of an allowance can say that it holds no more.
private val CoachAccess.mayBeOver: Boolean
    get() = when (this) {
        CoachAccess.ALLOWANCE_USED, CoachAccess.ALLOWANCE_HELD, CoachAccess.ALLOWANCE_TOO_SMALL, CoachAccess.ALLOWANCE_LACKS_ROOM,
        CoachAccess.DAY_USED, CoachAccess.MONTH_USED, CoachAccess.PLACES_TAKEN, CoachAccess.OFFLINE -> true
        CoachAccess.BUSY, CoachAccess.SIGN_IN, CoachAccess.UPDATE, CoachAccess.SWITCHED_OFF, CoachAccess.LOG_ARRIVING,
        CoachAccess.DID_NOT_ANSWER -> false
    }

private fun answersElsewhere(product: LaneName): CoachRefusal = when (product) {
    LaneName.GYM -> CoachRefusal(CoachRefusal.Why.AnsweringInGym)
    LaneName.ROADMAP -> CoachRefusal(CoachRefusal.Why.AnsweringInRoadmap)
    LaneName.JOURNAL -> error("Journal has no Coach")
}

internal fun shownRefusal(refusal: TurnRefusal): CoachRefusal {
    val why = when (refusal.why) {
        CoachAccess.ALLOWANCE_USED -> CoachRefusal.Why.AllowanceUsed
        CoachAccess.ALLOWANCE_HELD -> CoachRefusal.Why.AllowanceHeld
        CoachAccess.ALLOWANCE_TOO_SMALL -> CoachRefusal.Why.AllowanceTooSmall
        CoachAccess.ALLOWANCE_LACKS_ROOM -> CoachRefusal.Why.AllowanceLacksRoom
        CoachAccess.DAY_USED -> CoachRefusal.Why.DayUsed
        CoachAccess.MONTH_USED -> CoachRefusal.Why.MonthUsed
        CoachAccess.PLACES_TAKEN -> CoachRefusal.Why.PlacesTaken
        CoachAccess.BUSY -> CoachRefusal.Why.Busy
        // Where Coach is off for whoever has no account, an account is what it needs.
        CoachAccess.SIGN_IN, CoachAccess.SWITCHED_OFF -> CoachRefusal.Why.SignIn
        CoachAccess.UPDATE -> CoachRefusal.Why.Update
        CoachAccess.OFFLINE -> CoachRefusal.Why.Offline
        CoachAccess.LOG_ARRIVING -> CoachRefusal.Why.StillArriving
        CoachAccess.DID_NOT_ANSWER -> CoachRefusal.Why.DidNotAnswer
    }
    val until = refusal.returnsAtMs?.let { Instant.ofEpochMilli(it).atZone(ZoneId.systemDefault()).toLocalDate() }

    return CoachRefusal(why, until)
}
