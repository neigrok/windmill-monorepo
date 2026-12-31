package works.windmill.app.account

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import works.windmill.app.ai.AllowanceReader
import works.windmill.core.AiAllowance
import works.windmill.core.HeardSubscription
import works.windmill.shell.KnownPlan
import works.windmill.system.Holding
import works.windmill.system.SessionVault

// What the account holds of Windmill One, for every page that shows it. It is in memory alone and may be old, so nothing
// that the app lets a person do goes by it.
@Stable
class PlanKeeper(
    private val vault: SessionVault,
    private val doors: AccountDoors,
    private val allowances: AllowanceReader,
    private val now: () -> Instant,
) {
    private var payer by mutableStateOf<String?>(null)
    private var plan by mutableStateOf<KnownPlan>(KnownPlan.Loading)
    private var heard: HeardSubscription? = null
    private var left: AiAllowance? = null

    fun known(person: Person): KnownPlan = if (person.account == payer) plan else KnownPlan.Loading

    // Whoever comes to a page that shows it, or back to one, reads how it stands now. What stood there before stands until
    // the account answers.
    suspend fun read(person: Person) {
        turnTo(person)
        val session = (vault.holding(person.account) as? Holding.Kept)?.credential
        val answered = if (session == null) NOBODY_ASKED else doors.plan(session)
        if (person.account != payer) return

        heard = answered
        show()
    }

    // Another service says what is left of their AI, and the rest of the plan does not wait for it.
    suspend fun readWithAllowance(person: Person) = coroutineScope {
        turnTo(person)
        launch { read(person) }

        val told = allowances.read(person.account)?.allowance
        if (person.account != payer) return@coroutineScope

        left = told
        show()
    }

    // Whoever signs out takes their plan with them, and a plan that nobody could say loads anew.
    fun forget() {
        payer = null
        plan = KnownPlan.Loading
        heard = null
        left = null
    }

    private fun turnTo(person: Person) {
        if (person.account == payer) return

        forget()
        payer = person.account
    }

    private fun show() {
        val answered = heard ?: return
        val held = answered.plan
        val at = now()

        plan = when {
            held != null -> KnownPlan.Read(
                held.seen(at.toEpochMilli(), left),
                held.charge(),
                left,
                at.atZone(ZoneId.systemDefault()).toLocalDate(),
            )
            answered.needsNewerApp -> KnownPlan.NewerAppAlone
            else -> KnownPlan.Unread
        }
    }

    private companion object {
        // Without a session there is nobody to ask.
        val NOBODY_ASKED = HeardSubscription(plan = null, needsNewerApp = false, failure = null)
    }
}
