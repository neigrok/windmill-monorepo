package works.windmill.app.probe

import android.content.Context
import java.io.File
import java.security.KeyStore
import works.windmill.system.Credential
import works.windmill.system.KeystoreSeal
import works.windmill.system.Session
import works.windmill.system.SessionVault

// Whether this phone's own keystore closes a file of sessions and opens it again, which no other machine can say.
object SealTrial {
    private const val KEY = "trial"

    // What a second vault finds of the first one's session, and what a third finds once the key is gone.
    suspend fun run(context: Context): String {
        val file = File(context.noBackupFilesDir, KEY)
        val faults = mutableListOf<String>()
        fun vault() = SessionVault({ file }, KeystoreSeal(KEY)) { faults += it.word }

        file.delete()
        vault().keep(Session("John Doe", Credential("trial token"), name = "John", email = "john@example.com"))
        val isPlain = "trial token" in file.readBytes().toString(Charsets.ISO_8859_1)
        val kept = vault().sessions()?.map { "${it.account} by ${it.credential.token}" }

        KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.deleteEntry(KEY)
        val left = vault().sessions()?.size
        file.delete()

        return "$kept, readable $isPlain, then $left, $faults"
    }
}
