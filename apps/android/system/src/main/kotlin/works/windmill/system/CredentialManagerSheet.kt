package works.windmill.system

import android.app.Activity
import android.content.Context
import androidx.activity.ComponentActivity
import androidx.credentials.ClearCredentialStateRequest
import androidx.credentials.Credential as FoundCredential
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.GetCredentialInterruptedException
import androidx.credentials.exceptions.GetCredentialProviderConfigurationException
import androidx.credentials.exceptions.GetCredentialUnsupportedException
import androidx.credentials.exceptions.NoCredentialException
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import com.google.android.libraries.identity.googleid.GetSignInWithGoogleOption
import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential
import com.google.android.libraries.identity.googleid.GoogleIdTokenParsingException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first

// What went wrong at Google's sheet that its person cannot help. The report's type is its word.
enum class SheetFault(val word: String) {
    // Google would not name the person to this app, as where its console does not know the app's certificate.
    Refused("google.sheet_refused"),
    Broken("google.sheet_broken"),
    Unreadable("google.statement_unreadable"),
}

// Google's own sheet, as Android's Credential Manager shows it. Google knows our service by `client`, and makes its statement out to it.
class CredentialManagerSheet(
    private val client: String,
    private val credentials: CredentialManager,
    private val tell: (SheetFault) -> Unit,
) : GoogleSheet {
    constructor(context: Context, client: String, tell: (SheetFault) -> Unit) : this(client, CredentialManager.create(context), tell)

    private val standing = MutableStateFlow<Activity?>(null)

    // Said by each activity as it is made, since the sheet rises over one.
    fun standOver(activity: ComponentActivity) {
        standing.value = activity

        activity.lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onDestroy(owner: LifecycleOwner) {
                    standing.compareAndSet(activity, null)
                }
            },
        )
    }

    override suspend fun ask(nonce: String): GoogleAnswer {
        val activity = standing.filterNotNull().first()
        val wish = GetCredentialRequest(listOf(GetSignInWithGoogleOption.Builder(client).setNonce(nonce).build()))

        return try {
            read(credentials.getCredential(activity, wish).credential)
        } catch (ended: GetCredentialCancellationException) {
            if (REFUSAL !in ended.message.orEmpty()) return GoogleAnswer.Closed

            tell(SheetFault.Refused)
            GoogleAnswer.Failed
        } catch (_: NoCredentialException) {
            GoogleAnswer.NotOnPhone
        } catch (_: GetCredentialProviderConfigurationException) {
            GoogleAnswer.NotOnPhone
        } catch (_: GetCredentialUnsupportedException) {
            GoogleAnswer.NotOnPhone
        } catch (_: GetCredentialInterruptedException) {
            GoogleAnswer.Failed
        } catch (_: GetCredentialException) {
            tell(SheetFault.Broken)
            GoogleAnswer.Failed
        }
    }

    // Where nothing on the phone remembers anybody, there is nothing to forget.
    override suspend fun forget() {
        try {
            credentials.clearCredentialState(ClearCredentialStateRequest())
        } catch (_: ClearCredentialException) {
            return
        }
    }

    private fun read(found: FoundCredential): GoogleAnswer = try {
        GoogleAnswer.Statement(GoogleIdTokenCredential.createFrom(found.data).idToken)
    } catch (_: GoogleIdTokenParsingException) {
        tell(SheetFault.Unreadable)
        GoogleAnswer.Failed
    }

    private companion object {
        // Google ends its sheet as if its person had closed it, also where it refuses the app. Only these words of its own say which it was.
        const val REFUSAL = "Account reauth failed"
    }
}
