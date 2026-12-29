package works.windmill.app.account

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.core.AppEvent
import works.windmill.core.GoogleEnd
import works.windmill.core.Provider
import works.windmill.core.ProviderRefusal
import works.windmill.core.SignInDoor
import works.windmill.core.SignInMethods
import works.windmill.core.SignInOutcome
import works.windmill.shell.MethodRefusal
import works.windmill.system.Credential
import works.windmill.system.GoogleSheet
import works.windmill.system.Holding
import works.windmill.system.SessionVault

// How the account that is signed in is opened, and the providers a person adds to it and takes away. What it holds is of one account, and goes as another is asked about.
@Stable
class SignInMethodsKeeper(
    private val doors: AccountDoors,
    private val vault: SessionVault,
    // None where the phone has no way to show it. Then nobody is offered to add Google.
    val google: GoogleSheet?,
    private val onNewerAppAlone: () -> Unit,
    private val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
) {
    private var account: String? = null
    private var isOpen = false
    private var readings = 0

    // None until the account has said so.
    var methods by mutableStateOf<SignInMethods?>(null)
        private set

    var isUnderWay by mutableStateOf(false)
        private set

    var refusal by mutableStateOf<MethodRefusal?>(null)
        private set

    // The provider that is asked about before it goes.
    var removing by mutableStateOf<Provider?>(null)
        private set

    // The Google account that was chosen opens another account of Windmill's.
    var isGoogleInUse by mutableStateOf(false)
        private set

    // Whether a question of the page waits for its person.
    val asks get() = removing != null || isGoogleInUse

    // Somebody opened the page of the account. What stood there the last time stands until the account answers.
    fun open(opened: String) {
        if (opened != account) {
            account = opened
            methods = null
        }
        isOpen = true
        refusal = null
        removing = null
        isGoogleInUse = false

        scope.launch { read(opened) }
    }

    // Its questions go with the page, and none comes after it.
    fun leave() {
        isOpen = false
        removing = null
        isGoogleInUse = false
    }

    fun askToRemove(provider: Provider) {
        if (!isUnderWay) removing = provider
    }

    fun keep() {
        removing = null
    }

    fun remove() {
        val provider = removing ?: return
        removing = null

        change { doors.remove(provider, it)?.told(whenSignedOut = MethodRefusal.SignInToRemove) }
    }

    fun addGoogle() {
        val sheet = google ?: return

        change { session ->
            tell(AppEvent.AuthSignInStarted(SignInDoor.GOOGLE))
            val end = doors.google(sheet, session)
            tell(AppEvent.AuthSignedIn(SignInDoor.GOOGLE, end.outcome))

            when (end) {
                is GoogleEnd.Refused -> end.why.told(whenSignedOut = MethodRefusal.SignInToAdd)
                // The library opens no session for whoever adds a door.
                is GoogleEnd.SignedIn, GoogleEnd.Added, GoogleEnd.Closed -> null
            }
        }
    }

    fun leaveGoogleInUse() {
        isGoogleInUse = false
    }

    // One change at a time. Whatever came of it, the account says how it stands now, since an answer may be lost after the change was made.
    private fun change(step: suspend (Credential) -> MethodRefusal?) {
        val changed = account ?: return
        if (isUnderWay) return

        isUnderWay = true
        refusal = null
        scope.launch {
            try {
                val credential = (vault.holding(changed) as? Holding.Kept)?.credential
                val refused = if (credential == null) MethodRefusal.NotNow else step(credential)
                if (!isOpen || account != changed) isGoogleInUse = false
                read(changed)
                if (account == changed) refusal = refused
            } finally {
                isUnderWay = false
            }
        }
    }

    // Where the account does not answer, what it said before stands. An answer that comes after a later question is of how
    // the account stood before.
    private suspend fun read(asked: String) {
        readings += 1
        val reading = readings
        val credential = (vault.holding(asked) as? Holding.Kept)?.credential ?: return
        val found = doors.methods(credential) ?: return

        if (account == asked && reading == readings) methods = found
    }

    // A Google account that opens another account is told in a dialog, and nothing else of it on the page.
    private fun ProviderRefusal.told(whenSignedOut: MethodRefusal): MethodRefusal? = when (this) {
        ProviderRefusal.OPENS_ANOTHER -> null.also { isGoogleInUse = true }
        ProviderRefusal.PROVIDER_FAILED -> MethodRefusal.GoogleFailed
        ProviderRefusal.SIGNED_OUT -> whenSignedOut
        ProviderRefusal.NEWER_APP_ALONE -> MethodRefusal.NewerAppAlone.also { onNewerAppAlone() }
        ProviderRefusal.NOT_NOW -> MethodRefusal.NotNow
        ProviderRefusal.NO_ANSWER -> MethodRefusal.NoConnection
    }
}

private val GoogleEnd.outcome: SignInOutcome
    get() = when (this) {
        is GoogleEnd.SignedIn -> SignInOutcome.OK
        GoogleEnd.Added -> SignInOutcome.LINKED
        GoogleEnd.Closed -> SignInOutcome.CANCELLED
        is GoogleEnd.Refused -> SignInOutcome.FAILED
    }
