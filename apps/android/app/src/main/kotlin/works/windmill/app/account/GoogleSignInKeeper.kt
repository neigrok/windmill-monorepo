package works.windmill.app.account

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.core.AppEvent
import works.windmill.core.GoogleEnd
import works.windmill.core.ProviderRefusal
import works.windmill.core.SignInDoor
import works.windmill.core.SignInOutcome
import works.windmill.system.Credential
import works.windmill.system.GoogleAnswer
import works.windmill.system.GoogleSheet
import works.windmill.system.Session

// Signs a person in by the account they choose on Google's sheet. It stays in the app, so a process that dies on the way leaves nothing to take up.
@Stable
class GoogleSignInKeeper(
    private val doors: AccountDoors,
    private val sheet: GoogleSheet,
    private val signIn: suspend (Session) -> Unit,
    private val onNewerAppAlone: () -> Unit,
    private val tell: (AppEvent) -> Unit,
    private val scope: CoroutineScope,
) {
    // One press of the button, for as long as its person waits.
    private class Try {
        // Google's account is open, and the phone is writing its session down.
        var isOpen = false
    }

    private var waiting by mutableStateOf<Try?>(null)

    val isUnderWay: Boolean get() = waiting != null

    // Why the last try came to nothing. Whoever closed the sheet knows it, and is told nothing.
    var refusal by mutableStateOf<ProviderRefusal?>(null)
        private set

    fun press() {
        if (isUnderWay) return

        val begun = Try()
        waiting = begun
        refusal = null
        tell(AppEvent.AuthSignInStarted(SignInDoor.GOOGLE))
        scope.launch {
            val end = doors.google(session = null) { nonce -> if (waiting === begun) sheet.ask(nonce) else GoogleAnswer.Closed }
            if (waiting === begun) hear(begun, end) else letGo(end)
            if (waiting === begun) waiting = null
        }
    }

    // The person goes without an answer. Whose account is open already is signed in, and has nothing left to leave.
    fun leave() {
        refusal = null
        val left = waiting
        if (left == null || left.isOpen) return

        waiting = null
        tell(AppEvent.AuthSignedIn(SignInDoor.GOOGLE, SignInOutcome.CANCELLED))
    }

    private suspend fun hear(begun: Try, end: GoogleEnd) = when (end) {
        is GoogleEnd.SignedIn -> {
            begun.isOpen = true
            end.session.use { signIn(Session(it.account(), Credential(it.credential()), it.name(), it.email())) }
        }
        GoogleEnd.Closed -> tell(AppEvent.AuthSignedIn(SignInDoor.GOOGLE, SignInOutcome.CANCELLED))
        is GoogleEnd.Refused -> refuse(end.why)
        // The library adds a door only for whoever is signed in.
        GoogleEnd.Added -> refuse(ProviderRefusal.PROVIDER_FAILED)
    }

    // Whoever left meanwhile signs in by nothing that came after.
    private suspend fun letGo(end: GoogleEnd) {
        if (end is GoogleEnd.SignedIn) end.session.use { doors.end(Credential(it.credential())) }
    }

    private fun refuse(why: ProviderRefusal) {
        refusal = why
        tell(AppEvent.AuthSignedIn(SignInDoor.GOOGLE, SignInOutcome.FAILED))
        if (why == ProviderRefusal.NEWER_APP_ALONE) onNewerAppAlone()
    }
}
