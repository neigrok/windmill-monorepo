package works.windmill.app

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.lifecycleScope
import java.time.Instant
import java.time.ZoneId
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.DeletionKeeper
import works.windmill.app.account.PlanKeeper
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.Whose
import works.windmill.core.AccountProgress
import works.windmill.core.confirmsDeletion
import works.windmill.design.state.LoadingPage
import works.windmill.shell.AccountDeletedPage
import works.windmill.shell.DeleteAccountPage
import works.windmill.shell.DeletionActs
import works.windmill.shell.DeletionQuestion
import works.windmill.shell.GoesToo
import works.windmill.shell.SignInOffer

// Whoever is on the way to deleting their account, up to the last word.
@Composable
fun KeptDeletion(signIn: SignInKeeper, deletion: DeletionKeeper, plans: PlanKeeper, pages: Pages) {
    val account = signIn.account
    val context = LocalContext.current
    // A deletion that another process began ends under a page that Android kept, and nobody's account is shown there.
    if (account.whose == Whose.Phones && !account.hasLeft) LaunchedEffect(Unit) { pages.back() }

    LifecycleStartEffect(deletion) {
        val looking = lifecycleScope.launch {
            while (true) {
                deletion.look()
                delay(1.seconds)
            }
        }
        onStopOrDispose { looking.cancel() }
    }

    // Nothing takes back what was asked of the server, so whoever asked it waits for what comes of it.
    BackHandler(enabled = deletion.isUnderWay) {}

    // Whose the phone is comes last where the phone looks into a deletion that another process asked for.
    val person = deletion.person ?: return LoadingPage()
    // They may come back from where they cancelled.
    LifecycleStartEffect(plans, person) {
        val reading = lifecycleScope.launch { if (!deletion.isUnderWay) plans.read(person) }
        onStopOrDispose { reading.cancel() }
    }

    DeleteAccountPage(
        person.email,
        plans.known(person),
        deletion.question?.let { GoesToo(it.unsent.inAll(), it.hasSetAside) },
        deletion.isUnderWay,
        deletion.refusal,
        confirms = { confirmsDeletion(it, person.email) },
        DeletionActs(
            onType = deletion::typeAnew,
            onDelete = deletion::ask,
            onTryAgain = deletion::delete,
            onGetUpdate = { signIn.update.getUpdate(context::openStore) },
            onSignInAgain = { signIn.offer(SignInOffer.Again) },
        ),
        onBack = pages::back,
    )
    if (deletion.asks) DeletionQuestion(onDelete = deletion::delete, onCancel = deletion::stay)
}

// It stands until its person has read it, though the app was ended meanwhile, and leads nowhere before the phone holds
// nothing of the account.
@Composable
fun KeptAccountDeleted(account: AccountKeeper, pages: Pages) {
    val until = account.closedUntil
    val isKnown = account.progress != null
    LaunchedEffect(isKnown) { if (isKnown && account.closedUntil == null) pages.replaceAll(Page.WhereToStart) }

    // While the next page comes in over it, it shows what it showed last.
    val last = remember { arrayOfNulls<Long>(1) }
    until?.let { last[0] = it }
    last[0]?.let {
        AccountDeletedPage(
            Instant.ofEpochMilli(it).atZone(ZoneId.systemDefault()).toLocalDate(),
            account.isStillHere,
            isUnderWay = account.progress == null,
            onTryAgain = account::tryAgain,
            onDone = {
                account.forgetClosedUntil()
                pages.replaceAll(Page.WhereToStart)
            },
        )
    }
}
