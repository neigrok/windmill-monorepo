package works.windmill.app

import android.content.Context
import android.os.Bundle
import android.os.CancellationSignal
import androidx.activity.ComponentActivity
import androidx.credentials.ClearCredentialStateRequest
import androidx.credentials.CredentialManager
import androidx.credentials.CredentialManagerCallback
import androidx.credentials.CustomCredential
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.ClearCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.GetCredentialInterruptedException
import androidx.credentials.exceptions.GetCredentialProviderConfigurationException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialUnsupportedException
import androidx.credentials.exceptions.NoCredentialException
import com.google.android.libraries.identity.googleid.GetSignInWithGoogleOption
import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential
import java.util.Base64
import java.util.concurrent.Executor
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import works.windmill.system.CredentialManagerSheet
import works.windmill.system.GoogleAnswer
import works.windmill.system.SheetFault

// What Android is asked for and what the app makes of its answer. Google itself is no part of it.
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class CredentialManagerSheetTest {
    private val faults = mutableListOf<SheetFault>()
    private val manager = AnsweredManager()
    private val sheet = CredentialManagerSheet("our-service", manager, faults::add)

    // Android's own, with a test in the place of its sheet.
    private class AnsweredManager : CredentialManager by CredentialManager.create(RuntimeEnvironment.getApplication()) {
        val asked = mutableListOf<Pair<Context, GetCredentialRequest>>()
        var answer: Any = GetCredentialCancellationException()
        var timesCleared = 0
        var clearing: ClearCredentialException? = null

        override fun getCredentialAsync(
            context: Context,
            request: GetCredentialRequest,
            cancellationSignal: CancellationSignal?,
            executor: Executor,
            callback: CredentialManagerCallback<GetCredentialResponse, GetCredentialException>,
        ) {
            asked += context to request
            when (val said = answer) {
                is GetCredentialException -> callback.onError(said)
                is CustomCredential -> callback.onResult(GetCredentialResponse(said))
                else -> error("a test answers with a credential or an exception")
            }
        }

        override suspend fun getCredential(context: Context, request: GetCredentialRequest) = super<CredentialManager>.getCredential(context, request)

        override fun clearCredentialStateAsync(
            request: ClearCredentialStateRequest,
            cancellationSignal: CancellationSignal?,
            executor: Executor,
            callback: CredentialManagerCallback<Void?, ClearCredentialException>,
        ) {
            timesCleared += 1
            clearing?.let(callback::onError) ?: callback.onResult(null)
        }

        override suspend fun clearCredentialState(request: ClearCredentialStateRequest) = super<CredentialManager>.clearCredentialState(request)
    }

    // Whatever waits for what never comes ends here.
    private fun played(test: suspend CoroutineScope.() -> Unit) = runBlocking { withTimeout(30.seconds) { test() } }

    private fun phone() = Robolectric.buildActivity(ComponentActivity::class.java).create().also { sheet.standOver(it.get()) }

    @Test
    fun `Google is asked over the activity that stands, with our service's name and the nonce as it is`() = played {
        // The library takes nothing that is not in the form of a signed statement.
        val statement = listOf("{}", """{"sub":"John Doe"}""", "signature").joinToString(".") { Base64.getUrlEncoder().withoutPadding().encodeToString(it.toByteArray()) }
        manager.answer = GoogleIdTokenCredential.Builder().setId("john@example.com").setIdToken(statement).build()
        val asking = async { sheet.ask("a nonce/+=") }
        yield()
        assertEquals(0, manager.asked.size)

        val activity = phone().get()
        assertEquals(statement, (asking.await() as GoogleAnswer.Statement).token)

        val (over, request) = manager.asked.single()
        val option = request.credentialOptions.single() as GetSignInWithGoogleOption
        assertEquals(activity, over)
        assertEquals(listOf("our-service", "a nonce/+="), listOf(option.serverClientId, option.nonce))
    }

    @Test
    fun `an activity that is gone is waited for no more, and the next one is asked over`() = played {
        phone().destroy()
        val asking = async { sheet.ask("first-nonce") }
        yield()
        assertEquals(0, manager.asked.size)

        val next = phone().get()
        assertEquals(GoogleAnswer.Closed, asking.await())
        assertEquals(next, manager.asked.single().first)
    }

    @Test
    fun `each way the sheet can end is told as what it is, and only what nobody can help is reported`() = played {
        phone()
        suspend fun answered(said: Any): GoogleAnswer {
            manager.answer = said
            return sheet.ask("first-nonce")
        }

        assertEquals(GoogleAnswer.Closed, answered(GetCredentialCancellationException("activity is cancelled by the user.")))
        assertEquals(GoogleAnswer.Closed, answered(GetCredentialCancellationException("[16] Cancelled by user.")))
        assertEquals(GoogleAnswer.Closed, answered(GetCredentialCancellationException()))
        assertEquals(GoogleAnswer.NotOnPhone, answered(NoCredentialException("John Doe")))
        assertEquals(GoogleAnswer.NotOnPhone, answered(GetCredentialProviderConfigurationException("John Doe")))
        assertEquals(GoogleAnswer.NotOnPhone, answered(GetCredentialUnsupportedException("John Doe")))
        assertEquals(GoogleAnswer.Failed, answered(GetCredentialInterruptedException("John Doe")))
        assertEquals(emptyList<SheetFault>(), faults)

        assertEquals(GoogleAnswer.Failed, answered(GetCredentialCancellationException("[16] Account reauth failed.")))
        assertEquals(GoogleAnswer.Failed, answered(GetCredentialUnknownException("John Doe")))
        assertEquals(GoogleAnswer.Failed, answered(CustomCredential("another", Bundle())))
        assertEquals(listOf(SheetFault.Refused, SheetFault.Broken, SheetFault.Unreadable), faults)
    }

    @Test
    fun `what the sheet remembers is cleared without an activity, and a phone that remembers nobody is no fault`() = played {
        suspend fun forgets() =
            assertNotNull("what the sheet remembers waits for a page that is not there", withTimeoutOrNull(5.seconds) { sheet.forget() })

        forgets()
        manager.clearing = ClearCredentialUnknownException("John Doe")
        forgets()

        assertEquals(2, manager.timesCleared)
        assertEquals(emptyList<SheetFault>(), faults)
    }
}
