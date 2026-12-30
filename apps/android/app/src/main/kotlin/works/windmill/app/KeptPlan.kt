package works.windmill.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.PlanKeeper
import works.windmill.app.account.Whose
import works.windmill.shell.PlanPage

// What whoever is signed in holds of Windmill One. They may change it in a shop, so it is read as they come and as they
// come back.
@Composable
fun KeptPlan(plans: PlanKeeper, account: AccountKeeper, pages: Pages) {
    val scope = rememberCoroutineScope()
    LookAgain(account)
    // Whoever's session has ended signs in again in You, and nobody's plan is shown to a phone that nobody is signed in on.
    val hasEnded = account.whose == Whose.Phones || account.person?.isPaused == true
    if (hasEnded && !account.hasLeft) LaunchedEffect(Unit) { pages.back() }
    val person = account.person ?: return

    LifecycleStartEffect(plans, person) {
        val reading = lifecycleScope.launch { plans.readWithAllowance(person) }
        onStopOrDispose { reading.cancel() }
    }

    PlanPage(
        plans.known(person),
        onTryAgain = {
            plans.forget()
            scope.launch { plans.readWithAllowance(person) }
        },
        onBack = pages::back,
    )
}
