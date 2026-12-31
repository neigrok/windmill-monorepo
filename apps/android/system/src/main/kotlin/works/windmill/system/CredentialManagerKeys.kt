package works.windmill.system

import android.content.Context
import androidx.credentials.ClearCredentialStateRequest
import androidx.credentials.CreateRestoreCredentialRequest
import androidx.credentials.CreateRestoreCredentialResponse
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetRestoreCredentialOption
import androidx.credentials.RestoreCredential
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.ClearCredentialProviderConfigurationException
import androidx.credentials.exceptions.ClearCredentialUnsupportedException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.CreateCredentialProviderConfigurationException
import androidx.credentials.exceptions.CreateCredentialUnsupportedException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.GetCredentialProviderConfigurationException
import androidx.credentials.exceptions.GetCredentialUnsupportedException
import androidx.credentials.exceptions.NoCredentialException
import androidx.credentials.exceptions.restorecredential.E2eeUnavailableException

// What went wrong with the key at Google's services. The report's type is its word.
enum class KeyFault(val word: String) {
    NotMade("google.key_not_made"),
    NotSigned("google.key_not_signed"),
    NotForgotten("google.key_not_forgotten"),
}

// The key as Android's Credential Manager reaches it. A phone without Google's services, or with old ones, has none, and nothing went wrong there.
class CredentialManagerKeys(
    private val context: Context,
    private val tell: (KeyFault) -> Unit,
    manager: () -> CredentialManager = { CredentialManager.create(context) },
) : PhoneKeys {
    // Made as the first key is asked for, so the app does not wait for it as it starts.
    private val credentials by lazy(manager)

    // In the cloud Google keeps only what the phone's lock closes. Where there is no backup or no lock, the key still goes from phone to phone.
    override suspend fun make(request: String): MadeKey? = try {
        try {
            made(request, isInCloud = true)
        } catch (_: E2eeUnavailableException) {
            made(request, isInCloud = false)
        }
    } catch (_: CreateCredentialProviderConfigurationException) {
        null
    } catch (_: CreateCredentialUnsupportedException) {
        null
    } catch (failure: CreateCredentialException) {
        if (!isUnready(failure.errorMessage)) tell(KeyFault.NotMade)
        null
    }

    private suspend fun made(request: String, isInCloud: Boolean): MadeKey? {
        val made = credentials.createCredential(context, CreateRestoreCredentialRequest(request, isInCloud))

        return (made as? CreateRestoreCredentialResponse)?.let { MadeKey(it.responseJson, isInCloud) }
    }

    override suspend fun sign(request: String): KeySigning = try {
        val found = credentials.getCredential(context, GetCredentialRequest(listOf(GetRestoreCredentialOption(request))))

        (found.credential as? RestoreCredential)?.let { KeySigning.Signed(it.authenticationResponseJson) } ?: KeySigning.Nothing
    } catch (_: NoCredentialException) {
        KeySigning.Nothing
    } catch (_: GetCredentialProviderConfigurationException) {
        KeySigning.Nothing
    } catch (_: GetCredentialUnsupportedException) {
        KeySigning.Nothing
    } catch (failure: GetCredentialException) {
        if (isUnready(failure.errorMessage)) {
            KeySigning.NotYet
        } else {
            tell(KeyFault.NotSigned)
            KeySigning.Nothing
        }
    }

    override suspend fun forget(): Boolean = try {
        credentials.clearCredentialState(ClearCredentialStateRequest(ClearCredentialStateRequest.TYPE_CLEAR_RESTORE_CREDENTIAL))
        true
    } catch (_: ClearCredentialProviderConfigurationException) {
        true
    } catch (_: ClearCredentialUnsupportedException) {
        true
    } catch (failure: ClearCredentialException) {
        if (!isUnready(failure.errorMessage)) tell(KeyFault.NotForgotten)
        false
    }

    // So say Google's services that have yet to fetch the part that holds keys, and nothing went wrong then.
    private fun isUnready(words: CharSequence?): Boolean = words?.contains("API_UNAVAILABLE") == true
}
