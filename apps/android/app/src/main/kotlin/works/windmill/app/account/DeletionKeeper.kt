package works.windmill.app.account

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import works.windmill.app.Page
import works.windmill.app.PhoneDevice
import works.windmill.app.person
import works.windmill.core.AccountProgress
import works.windmill.core.AppEvent
import works.windmill.core.DeletionQuestion
import works.windmill.core.DeletionStep
import works.windmill.core.Device
import works.windmill.core.NotClosed
import works.windmill.shell.DeletionRefusal

// The page on which a person deletes their account: whose it is, what goes with it, the last question, and why it did not
// go. The deletion itself is the account's, and goes on though nobody looks.
@Stable
class DeletionKeeper(private val phone: PhoneDevice, private val account: AccountKeeper, private val tell: (AppEvent) -> Unit) {
    private val lane = phone.Lane()
    private var isOpen = false

    // It stands though a store that is shut hides who is signed in.
    var person by mutableStateOf<Person?>(null)
        private set

    // None before the phone has counted it, and where a store does not say.
    var question by mutableStateOf<DeletionQuestion?>(null)
        private set

    private var isAsked by mutableStateOf(false)

    // The account is asked for, or has gone from its server and is leaving this phone.
    val isUnderWay: Boolean get() = account.isDeleting || account.closedUntil != null && account.progress == null

    // Why the account is not deleted, or why this phone could not follow. It stands while the phone asks by itself again.
    val refusal: DeletionRefusal?
        get() {
            if (isUnderWay) return null

            return when (val rest = account.lastRest) {
                is AccountProgress.NotClosed -> when (rest.why) {
                    NotClosed.NO_ANSWER -> DeletionRefusal.NoAnswer
                    NotClosed.NOT_NOW -> DeletionRefusal.NotNow
                    NotClosed.NEWER_APP_ALONE -> DeletionRefusal.NewerAppAlone
                    NotClosed.UNCONFIRMED -> DeletionRefusal.Unconfirmed
                }
                is AccountProgress.Shut, is AccountProgress.Failed -> when {
                    account.closedUntil != null -> DeletionRefusal.StillHere
                    account.couldNotDelete -> DeletionRefusal.NotBegun
                    else -> null
                }
                is AccountProgress.Rests,
                is AccountProgress.Asks,
                is AccountProgress.AsksToLeave,
                is AccountProgress.Waits,
                is AccountProgress.Taken,
                is AccountProgress.Greets,
                is AccountProgress.Forgets,
                is AccountProgress.Sends,
                is AccountProgress.Clears,
                is AccountProgress.Calls,
                null,
                -> DeletionRefusal.SignedOut.takeIf { person?.isPaused == true }
            }
        }

    // Whether the last question waits for its person. It goes where something comes to stand in the way.
    val asks: Boolean get() = isAsked && refusal == null

    // Whoever comes to the page finds it anew, and a phone that is turned shows the same.
    fun standOn(page: Page) {
        val isHere = page == Page.DeleteAccount
        if (isHere == isOpen) return

        isOpen = isHere
        if (isHere) open() else leave()
    }

    // The services go on taking what is sent, so whoever shows the page looks again.
    suspend fun look() {
        if (isUnderWay) return

        account.look()
        account.person?.let { person = it }
        val counted = lane.ask(Device::deletionQuestion)
        phone.tell(counted.turn)
        question = counted.question
    }

    fun ask() {
        if (!isUnderWay) isAsked = true
    }

    fun stay() {
        isAsked = false
    }

    fun delete() {
        isAsked = false
        person?.let { account.delete(it.account) }
    }

    // They have said twice that they mean it. An account that is closed has only this phone left to go from.
    fun tryAgain() = if (account.closedUntil == null) delete() else account.goOnAsBefore()

    private fun open() {
        person = account.person
        question = null
        tell(AppEvent.AccountDelete(DeletionStep.SHOWN))
    }

    // While it is not known what came of a deletion nothing is sent, so the account is looked for again.
    private fun leave() {
        isAsked = false
        if (isUnderWay || account.whose == Whose.Phones) return

        tell(AppEvent.AccountDelete(DeletionStep.CANCELLED))
        if (account.lastRest != AccountProgress.Rests) account.goOnAsBefore()
    }
}
