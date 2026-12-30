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
import works.windmill.core.PlanCharge as ToldCharge
import works.windmill.core.Shop as ToldShop
import works.windmill.shell.DeletionRefusal
import works.windmill.shell.PlanCharge
import works.windmill.shell.Shop
import works.windmill.system.Holding
import works.windmill.system.SessionVault

// The page on which a person deletes their account: whose it is, who goes on charging them, what goes with it, the last
// question, and why it did not go. The deletion itself is the account's, and goes on though nobody looks.
@Stable
class DeletionKeeper(
    private val phone: PhoneDevice,
    private val account: AccountKeeper,
    private val doors: AccountDoors,
    private val vault: SessionVault,
    private val tell: (AppEvent) -> Unit,
) {
    private val lane = phone.Lane()
    private var isOpen = false

    // It stands though a store that is shut hides who is signed in.
    var person by mutableStateOf<Person?>(null)
        private set

    // None before the phone has counted it, and where a store does not say.
    var question by mutableStateOf<DeletionQuestion?>(null)
        private set

    // Whose plan the page shows.
    private var planAccount: String? = null

    var plan by mutableStateOf<PlanCharge>(PlanCharge.Loading)
        private set

    private var isAsked by mutableStateOf(false)

    // They have answered the last question for the address that they typed, so trying again asks nothing.
    private var isMeant by mutableStateOf(false)

    // The account is asked for, or is closed and has a page of its own.
    val isUnderWay: Boolean get() = account.isDeleting || account.closedUntil != null

    // Why the account is not deleted. It stands while the phone asks by itself again.
    val refusal: DeletionRefusal?
        get() {
            if (isUnderWay) return null

            return when (val rest = account.lastRest) {
                is AccountProgress.NotClosed -> when (rest.why) {
                    NotClosed.NO_ANSWER -> DeletionRefusal.NoAnswer.takeIf { isMeant }
                    NotClosed.NOT_NOW -> DeletionRefusal.NotNow.takeIf { isMeant }
                    NotClosed.NEWER_APP_ALONE -> DeletionRefusal.NewerAppAlone
                    NotClosed.UNCONFIRMED -> DeletionRefusal.Unconfirmed
                }
                is AccountProgress.Shut, is AccountProgress.Failed -> DeletionRefusal.NotBegun.takeIf { isMeant }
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

    // Whoever comes to the page, or back to it from where they cancelled, reads how their plan stands now. What stood there
    // before stands until the account answers.
    suspend fun readPlan(payer: Person) {
        if (isUnderWay) return

        if (payer.account != planAccount) plan = PlanCharge.Loading
        planAccount = payer.account
        val session = (vault.holding(payer.account) as? Holding.Kept)?.credential
        plan = session?.let { doors.plan(it) }?.shown ?: PlanCharge.Unknown
    }

    fun ask() {
        if (!isUnderWay) isAsked = true
    }

    fun stay() {
        isAsked = false
    }

    fun delete() {
        isAsked = false
        isMeant = true
        person?.let { account.delete(it.account) }
    }

    // Another address is typed, so its person is asked anew.
    fun typeAnew() {
        isMeant = false
    }

    private fun open() {
        person = account.person
        question = null
        isMeant = false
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

private val ToldCharge.shown: PlanCharge
    get() = when (this) {
        ToldCharge.Nothing -> PlanCharge.Nothing
        is ToldCharge.GoesOn -> PlanCharge.GoesOn(shops.map { it.shown })
        is ToldCharge.RunsOut -> PlanCharge.RunsOut(shop.shown)
    }

private val ToldShop.shown: Shop
    get() = when (this) {
        ToldShop.GOOGLE_PLAY -> Shop.GooglePlay
        ToldShop.APP_STORE -> Shop.Apple
        ToldShop.WEB -> Shop.Web
    }
