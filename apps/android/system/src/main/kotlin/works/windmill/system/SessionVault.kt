package works.windmill.system

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.GeneralSecurityException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

// An account whose credential this phone keeps, with the name and the address it is shown by.
class Session(val account: String, val credential: Credential, val name: String, val email: String)

// Whether the phone keeps the credential of an account.
sealed interface Holding {
    class Kept(val credential: Credential) : Holding

    data object Nothing : Holding

    // The phone cannot open what it keeps just now, so nobody can say.
    data object Unknown : Holding
}

// What stands for this phone at the AI service where nobody is signed in. Once it is settled whose it is, there is nothing more to tell the server.
class Installation(val credential: Credential, val isSettled: Boolean)

// What a request to the doors of the AI service goes with.
class Credentials(val session: Credential?, val installation: Installation?)

// A way to Apple's page and back that is under way, as the library writes it. Whoever holds it ends the walk, so it is as secret as a credential.
class Attempt(val text: String)

// What went wrong with the file, by our own word for it.
enum class VaultFault(val word: String) {
    // Its key is gone, or it is no such file: everybody signs in again.
    Lost("vault.lost"),
    Shut("vault.shut"),
    NotWritten("vault.not_written"),
}

// The credentials of this phone, in one file that no backup holds, closed by a key of its own. A credential whose account has left stays in it until the server ended its session, and the installation stays for good. An attempt at Apple's page goes with any change of who is signed in.
class SessionVault(whereItLies: () -> File, private val seal: Seal, private val tell: (VaultFault) -> Unit) {
    // Asked for at the first use: an app has no folders before Android has started it.
    private val file by lazy(whereItLies)
    private class Contents(val sessions: List<Session>, val ended: List<Credential>, val installation: Installation?, val attempt: Attempt?) {
        fun with(ended: List<Credential> = this.ended, installation: Installation? = this.installation, attempt: Attempt? = this.attempt) =
            Contents(sessions, ended, installation, attempt)
    }

    private val using = Mutex()
    private var contents: Contents? = null

    // None where the phone cannot open the file just now.
    suspend fun sessions(): List<Session>? = use { read()?.sessions }

    suspend fun holding(account: String): Holding {
        val sessions = sessions() ?: return Holding.Unknown
        val session = sessions.find { it.account == account } ?: return Holding.Nothing

        return Holding.Kept(session.credential)
    }

    // Those of an account, or of nobody. None where the phone cannot open the file just now.
    suspend fun credentials(account: String?): Credentials? = use {
        read()?.let { held -> Credentials(held.sessions.find { it.account == account }?.credential, held.installation) }
    }

    // The sessions that the server is still to end.
    suspend fun ended(): List<Credential> = use { read()?.ended.orEmpty() }

    // Whether it is on the disk now. One that the account had before is over.
    suspend fun keep(session: Session): Boolean = change { held ->
        val (before, others) = held.sessions.partition { it.account == session.account }
        val replaced = before.map(Session::credential).filter { it.token != session.credential.token }
        Contents(others + session, held.ended + replaced, held.installation, attempt = null)
    }

    // The account has left this phone.
    suspend fun end(account: String): Boolean = change { held ->
        val (left, others) = held.sessions.partition { it.account == account }
        Contents(others, held.ended + left.map(Session::credential), held.installation, attempt = null)
    }

    // The server has ended it.
    suspend fun strikeOff(ended: Credential): Boolean = change { held ->
        held.with(ended = held.ended.filter { it.token != ended.token })
    }

    // Whether an installation is on the disk now. One that is there already is never replaced.
    suspend fun install(credential: Credential): Boolean = change { held ->
        held.with(installation = held.installation ?: Installation(credential, isSettled = false))
    }

    // The server knows whose the installation is, or will never know.
    suspend fun settleInstallation(): Boolean = change { held ->
        held.with(installation = held.installation?.let { Installation(it.credential, isSettled = true) })
    }

    // None where nobody is on the way, or the phone cannot open the file just now.
    suspend fun attempt(): Attempt? = use { read()?.attempt }

    // Whether it is on the disk now, over the one before.
    suspend fun keep(attempt: Attempt): Boolean = change { held -> held.with(attempt = attempt) }

    suspend fun forgetAttempt(): Boolean = change { held -> held.with(attempt = null) }

    private suspend fun <Answer> use(call: () -> Answer): Answer = using.withLock { withContext(Dispatchers.IO) { call() } }

    private suspend fun change(changed: (Contents) -> Contents): Boolean = use {
        val held = read() ?: return@use false
        val next = changed(held)

        try {
            write(seal.close(encoded(next)))
            contents = next
            true
        } catch (_: IOException) {
            failed(VaultFault.NotWritten)
        } catch (_: GeneralSecurityException) {
            failed(VaultFault.NotWritten)
        }
    }

    private fun failed(fault: VaultFault): Boolean {
        tell(fault)
        return false
    }

    private fun read(): Contents? {
        contents?.let { return it }

        try {
            val opened = if (file.exists()) seal.open(file.readBytes())?.let(::decoded) ?: lost() else NOTHING
            contents = opened
        } catch (_: IOException) {
            tell(VaultFault.Shut)
        } catch (_: GeneralSecurityException) {
            tell(VaultFault.Shut)
        }
        return contents
    }

    private fun lost(): Contents {
        tell(VaultFault.Lost)
        return NOTHING
    }

    // Whoever dies on the way leaves the old file whole.
    private fun write(closed: ByteArray) {
        val next = File(file.path + ".next")
        FileOutputStream(next).use {
            it.write(closed)
            it.fd.sync()
        }

        Files.move(next.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
    }

    private fun encoded(held: Contents): ByteArray {
        val bytes = ByteArrayOutputStream()
        DataOutputStream(bytes).use { out ->
            out.writeByte(FORM)
            out.writeInt(held.sessions.size)
            for (session in held.sessions) {
                for (text in listOf(session.account, session.credential.token, session.name, session.email)) out.writeUTF(text)
            }
            out.writeInt(held.ended.size)
            for (credential in held.ended) out.writeUTF(credential.token)
            out.writeBoolean(held.installation != null)
            held.installation?.let {
                out.writeUTF(it.credential.token)
                out.writeBoolean(it.isSettled)
            }
            out.writeBoolean(held.attempt != null)
            held.attempt?.let { out.writeUTF(it.text) }
        }
        return bytes.toByteArray()
    }

    // None where another build wrote it in a form of its own.
    private fun decoded(bytes: ByteArray): Contents? = try {
        DataInputStream(ByteArrayInputStream(bytes)).use { from ->
            if (from.readByte().toInt() != FORM) return null

            val sessions = List(from.readInt()) {
                Session(from.readUTF(), Credential(from.readUTF()), name = from.readUTF(), email = from.readUTF())
            }
            val ended = List(from.readInt()) { Credential(from.readUTF()) }
            val installation = if (from.readBoolean()) Installation(Credential(from.readUTF()), isSettled = from.readBoolean()) else null
            val attempt = if (from.readBoolean()) Attempt(from.readUTF()) else null
            Contents(sessions, ended, installation, attempt)
        }
    } catch (_: IOException) {
        null
    }

    private companion object {
        const val FORM = 3
        val NOTHING = Contents(emptyList(), emptyList(), installation = null, attempt = null)
    }
}
