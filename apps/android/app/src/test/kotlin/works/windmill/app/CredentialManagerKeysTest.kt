package works.windmill.app

import android.content.Context
import android.os.Bundle
import android.os.CancellationSignal
import androidx.credentials.ClearCredentialStateRequest
import androidx.credentials.CreateCredentialRequest
import androidx.credentials.CreateCredentialResponse
import androidx.credentials.CreateRestoreCredentialRequest
import androidx.credentials.CreateRestoreCredentialResponse
import androidx.credentials.Credential
import androidx.credentials.CredentialManager
import androidx.credentials.CredentialManagerCallback
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.GetRestoreCredentialOption
import androidx.credentials.RestoreCredential
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.ClearCredentialProviderConfigurationException
import androidx.credentials.exceptions.ClearCredentialUnknownException
import androidx.credentials.exceptions.ClearCredentialUnsupportedException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.CreateCredentialProviderConfigurationException
import androidx.credentials.exceptions.CreateCredentialUnknownException
import androidx.credentials.exceptions.CreateCredentialUnsupportedException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.GetCredentialProviderConfigurationException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialUnsupportedException
import androidx.credentials.exceptions.NoCredentialException
import androidx.credentials.exceptions.restorecredential.E2eeUnavailableException
import java.util.concurrent.Executor
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import works.windmill.system.CredentialManagerKeys
import works.windmill.system.KeyFault
import works.windmill.system.KeySigning

// What Android is asked for about the key and what the app makes of its answer. Google itself is no part of it.
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class CredentialManagerKeysTest {
    private val faults = mutableListOf<KeyFault>()
    private val manager = AnsweredManager()
    private val keys = CredentialManagerKeys(RuntimeEnvironment.getApplication(), faults::add) { manager }

    // Android's own, with a test in the place of Google's services.
    private class AnsweredManager : CredentialManager by CredentialManager.create(RuntimeEnvironment.getApplication()) {
        val asked = mutableListOf<String>()

        // What comes of each making, in their order, and none where the key is made.
        val making = mutableListOf<CreateCredentialException?>()
        var signing: GetCredentialException? = null
        var clearing: ClearCredentialException? = null

        override fun createCredentialAsync(
            context: Context,
            request: CreateCredentialRequest,
            cancellationSignal: CancellationSignal?,
            executor: Executor,
            callback: CredentialManagerCallback<CreateCredentialResponse, CreateCredentialException>,
        ) {
            val wished = request as CreateRestoreCredentialRequest
            asked += "make ${wished.requestJson} in the cloud ${wished.isCloudBackupEnabled}"
            making.removeFirst()?.let(callback::onError) ?: callback.onResult(CreateRestoreCredentialResponse("""{"id":"first-key"}"""))
        }

        override fun getCredentialAsync(
            context: Context,
            request: GetCredentialRequest,
            cancellationSignal: CancellationSignal?,
            executor: Executor,
            callback: CredentialManagerCallback<GetCredentialResponse, GetCredentialException>,
        ) {
            val wished = request.credentialOptions.single() as GetRestoreCredentialOption
            asked += "sign ${wished.requestJson}"
            signing?.let(callback::onError) ?: callback.onResult(GetCredentialResponse(signed("""{"id":"first-key"}""")))
        }

        override fun clearCredentialStateAsync(
            request: ClearCredentialStateRequest,
            cancellationSignal: CancellationSignal?,
            executor: Executor,
            callback: CredentialManagerCallback<Void?, ClearCredentialException>,
        ) {
            asked += request.requestType.substringAfterLast(".")
            clearing?.let(callback::onError) ?: callback.onResult(null)
        }

        override suspend fun createCredential(context: Context, request: CreateCredentialRequest) = super<CredentialManager>.createCredential(context, request)

        override suspend fun getCredential(context: Context, request: GetCredentialRequest) = super<CredentialManager>.getCredential(context, request)

        override suspend fun clearCredentialState(request: ClearCredentialStateRequest) = super<CredentialManager>.clearCredentialState(request)

        // Only Google's services make one, and hand it over as a bundle.
        private fun signed(answer: String): Credential {
            val made = Bundle().apply { putString("androidx.credentials.BUNDLE_KEY_GET_RESTORE_CREDENTIAL_RESPONSE", answer) }

            return Credential.createFrom(RestoreCredential.TYPE_RESTORE_CREDENTIAL, made)
        }
    }

    // Android takes no request that does not say whose the key is to be.
    private val wished = """{"challenge":"own-words","user":{"id":"Sm9obiBEb2U"}}"""

    private fun played(test: suspend () -> Unit) = runBlocking { withTimeout(30.seconds) { test() } }

    @Test
    fun `a key is asked for as it is wished, and kept in the cloud too`() = played {
        manager.making.add(null)
        val made = keys.make(wished)
        assertEquals("""{"id":"first-key"}""" to true, made?.answer to made?.isInCloud)

        assertEquals("""{"id":"first-key"}""", (keys.sign("""{"challenge":"first-words"}""") as KeySigning.Signed).answer)
        assertEquals(true, keys.forget())
        val asked = listOf("make $wished in the cloud true", """sign {"challenge":"first-words"}""", "TYPE_CLEAR_RESTORE_CREDENTIAL")
        assertEquals(asked, manager.asked)
        assertEquals(emptyList<KeyFault>(), faults)
    }

    @Test
    fun `a key that has no backup or no lock to be kept by goes from phone to phone alone`() = played {
        manager.making += listOf(E2eeUnavailableException("no lock"), null)
        val made = keys.make(wished)

        assertEquals("""{"id":"first-key"}""" to false, made?.answer to made?.isInCloud)
        assertEquals(listOf("make $wished in the cloud true", "make $wished in the cloud false"), manager.asked)
        assertEquals(emptyList<KeyFault>(), faults)
    }

    @Test
    fun `no other failure asks for a key twice, and only what Google's services could not do is a fault`() = played {
        manager.making += listOf(CreateCredentialUnknownException(), CreateCredentialProviderConfigurationException(), CreateCredentialUnsupportedException())
        repeat(3) { assertEquals(null, keys.make(wished)) }
        assertEquals(List(3) { "make $wished in the cloud true" }, manager.asked)
        assertEquals(listOf(KeyFault.NotMade), faults)

        manager.making += listOf(E2eeUnavailableException("no lock"), CreateCredentialUnknownException())
        assertEquals(null, keys.make(wished))
        assertEquals(5, manager.asked.size)
        assertEquals(listOf(KeyFault.NotMade, KeyFault.NotMade), faults)
    }

    @Test
    fun `a phone without a key or without Google's services signs nothing and has nothing to forget`() = played {
        for (none in listOf(NoCredentialException(), GetCredentialProviderConfigurationException(), GetCredentialUnsupportedException())) {
            manager.signing = none
            assertEquals(KeySigning.Nothing, keys.sign("{}"))
        }
        for (none in listOf(ClearCredentialProviderConfigurationException(), ClearCredentialUnsupportedException())) {
            manager.clearing = none
            assertEquals(true, keys.forget())
        }
        assertEquals(emptyList<KeyFault>(), faults)

        manager.signing = GetCredentialUnknownException()
        assertEquals(KeySigning.Nothing, keys.sign("{}"))
        manager.clearing = ClearCredentialUnknownException()
        assertEquals(false, keys.forget())
        assertEquals(listOf(KeyFault.NotSigned, KeyFault.NotForgotten), faults)
    }

    // Their own words, on a phone that was minutes old.
    @Test
    fun `services that have yet to fetch what they need cannot say yet whether a key is here, which is no fault`() = played {
        val words = "The restore credential service failed with unsupported status code, failure: 17: API: RestoreCredential.API is not available on this device. " +
            "Connection failed with: ConnectionResult{statusCode=API_UNAVAILABLE, resolution=null, message=null}, status code: 17"
        manager.making += CreateCredentialUnknownException(words)
        manager.signing = GetCredentialUnknownException(words)
        manager.clearing = ClearCredentialUnknownException(words)

        assertEquals(null, keys.make(wished))
        assertEquals(KeySigning.NotYet, keys.sign("{}"))
        assertEquals(false, keys.forget())
        assertEquals(1, manager.asked.count { it.startsWith("make") })
        assertEquals(emptyList<KeyFault>(), faults)
    }
}
