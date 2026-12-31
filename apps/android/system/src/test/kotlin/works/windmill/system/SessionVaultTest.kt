package works.windmill.system

import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import java.io.File
import java.security.GeneralSecurityException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class SessionVaultTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val faults = mutableListOf<VaultFault>()

    // Turns each byte over. The key may be gone, or out of reach.
    private class TurnedOver(var isThere: Boolean = true, var isInReach: Boolean = true) : Seal {
        override fun close(bytes: ByteArray): ByteArray = turned(bytes)

        override fun open(closed: ByteArray): ByteArray? = if (isInReach && !isThere) null else turned(closed)

        private fun turned(bytes: ByteArray): ByteArray {
            if (!isInReach) throw GeneralSecurityException("out of reach")

            return ByteArray(bytes.size) { (bytes[it].toInt() xor 0x5A).toByte() }
        }
    }

    private val file get() = File(folder.root, "sessions")

    private fun vault(seal: Seal) = SessionVault({ file }, seal, faults::add)

    private fun session(account: String, token: String) = Session(account, Credential(token))

    private suspend fun SessionVault.held() = sessions()?.map { "${it.account} ${it.credential.token}" }

    @Test
    fun `the next process finds what was kept, and the file says none of it`() = runBlocking {
        val seal = TurnedOver()
        assertTrue(vault(seal).keep(session("John Doe", "first-token")))

        val vault = vault(seal)
        assertEquals(listOf("John Doe first-token"), vault.held())
        assertEquals("first-token", (vault.holding("John Doe") as Holding.Kept).credential.token)
        assertEquals(Holding.Nothing, vault.holding("Jane Doe"))
        val text = file.readBytes().toString(Charsets.ISO_8859_1)
        assertFalse("first-token" in text || "John" in text)
        assertEquals(emptyList<VaultFault>(), faults)
    }

    @Test
    fun `a session that was left or replaced stays owed until the server ended it`() = runBlocking {
        val seal = TurnedOver()
        val vault = vault(seal)
        vault.keep(session("John Doe", "first-token"))
        vault.keep(session("John Doe", "second-token"))
        vault.keep(session("John Doe", "second-token"))
        assertEquals(listOf("first-token"), vault.ended().map(Credential::token))

        vault.end("John Doe")
        assertEquals(emptyList<String>(), vault.held())
        assertEquals(listOf("first-token", "second-token"), vault(seal).ended().map(Credential::token))

        vault.strikeOff(Credential("first-token"))
        assertEquals(listOf("second-token"), vault(seal).ended().map(Credential::token))
    }

    @Test
    fun `the installation is kept through every sign-in and sign-out, and none takes its place`() = runBlocking {
        val seal = TurnedOver()
        val vault = vault(seal)
        assertNull(checkNotNull(vault.credentials(account = null)).installation)
        assertTrue(vault.install(Credential("the-phone")))
        assertTrue(vault.install(Credential("another")))

        vault.keep(session("John Doe", "first-token"))
        assertTrue(vault.settleInstallation())
        vault.end("John Doe")
        vault.strikeOff(Credential("first-token"))

        val kept = checkNotNull(vault(seal).credentials(account = null))
        assertEquals("the-phone" to true, checkNotNull(kept.installation).let { it.credential.token to it.isSettled })
        assertNull(kept.session)
    }

    @Test
    fun `an attempt is there for the next process, and goes with any change of who is signed in`() = runBlocking {
        val seal = TurnedOver()
        val vault = vault(seal)
        vault.keep(session("John Doe", "first-token"))
        assertNull(vault.attempt())

        assertTrue(vault.keep(Attempt("the first attempt")))
        assertTrue(vault.keep(Attempt("the second attempt")))
        vault.install(Credential("the-phone"))
        vault.settleInstallation()
        assertEquals("the second attempt", vault(seal).attempt()?.text)
        assertFalse("attempt" in file.readBytes().toString(Charsets.ISO_8859_1))

        // The write that keeps a credential is the one that forgets the attempt, so no process finds both.
        vault.keep(session("Jane Doe", "other-token"))
        assertNull(vault(seal).attempt())
        assertEquals(listOf("John Doe", "Jane Doe"), vault(seal).sessions()?.map(Session::account))

        vault.keep(Attempt("the third attempt"))
        vault.end("Jane Doe")
        assertNull(vault(seal).attempt())

        vault.keep(Attempt("the fourth attempt"))
        vault.forgetAttempt()
        assertNull(vault(seal).attempt())
        assertEquals(listOf("John Doe first-token"), vault(seal).held())
    }

    @Test
    fun `without its key everybody signs in again, and it is told once`() = runBlocking {
        vault(TurnedOver()).keep(session("John Doe", "first-token"))

        val vault = vault(TurnedOver(isThere = false))
        assertEquals(emptyList<String>(), vault.held())
        assertEquals(emptyList<String>(), vault.held())
        assertEquals(listOf(VaultFault.Lost), faults)
    }

    @Test
    fun `a file of another build is a lost one, and the next sign-in is kept`() = runBlocking {
        val seal = TurnedOver()
        val written = ByteArrayOutputStream()
        DataOutputStream(written).use { out ->
            out.writeByte(2)
            out.writeInt(1)
            for (text in listOf("John Doe", "first-token", "John", "john@example.com")) out.writeUTF(text)
            out.writeInt(0)
            out.writeBoolean(false)
        }
        file.writeBytes(seal.close(written.toByteArray()))

        val vault = vault(seal)
        assertEquals(Holding.Nothing, vault.holding("John Doe"))
        assertEquals(listOf(VaultFault.Lost), faults)

        assertTrue(vault.keep(session("John Doe", "second-token")))
        assertEquals(listOf("John Doe second-token"), vault(seal).held())

        // Nor is one of a later build read, though it begins as ours does.
        val later = checkNotNull(seal.open(file.readBytes())).also { it[0] = 100 }
        file.writeBytes(seal.close(later))
        assertEquals(emptyList<String>(), vault(seal).held())
    }

    // These bytes lie on phones from the first upload on. A form after this one reads them too, or everybody signs in again.
    @Test
    fun `a file of the first version in a shop is read whole`() = runBlocking {
        val written = listOf(
            "\u0004",
            "\u0000\u0000\u0000\u0002",
            "\u0000\u0008John Doe\u0000\u000Bfirst-token",
            "\u0000\u0008Jane Doe\u0000\u000Csecond-token",
            "\u0000\u0000\u0000\u0001",
            "\u0000\u000Bended-token",
            "\u0001\u0000\u0009the-phone\u0001",
            "\u0001\u0000\u000Bthe attempt",
        )
        val seal = TurnedOver()
        file.writeBytes(seal.close(written.joinToString("").toByteArray(Charsets.ISO_8859_1)))

        val vault = vault(seal)
        val installation = checkNotNull(vault.credentials(account = null)?.installation)
        assertEquals(listOf("John Doe first-token", "Jane Doe second-token"), vault.held())
        assertEquals(listOf("ended-token"), vault.ended().map(Credential::token))
        assertEquals("the-phone" to true, installation.credential.token to installation.isSettled)
        assertEquals("the attempt", vault.attempt()?.text)
        assertEquals(emptyList<VaultFault>(), faults)
    }

    @Test
    fun `a key that is out of reach for now takes nothing away`() = runBlocking {
        val seal = TurnedOver()
        vault(seal).keep(session("John Doe", "first-token"))

        seal.isInReach = false
        val vault = vault(seal)
        assertNull(vault.held())
        assertEquals(Holding.Unknown, vault.holding("John Doe"))
        assertFalse(vault.keep(session("Jane Doe", "other-token")))

        seal.isInReach = true
        assertEquals(listOf("John Doe first-token"), vault.held())
        assertEquals(setOf(VaultFault.Shut), faults.toSet())
    }

    @Test
    fun `what could not be written is not kept`() = runBlocking {
        val seal = TurnedOver()
        val vault = vault(seal)
        vault.keep(session("John Doe", "first-token"))

        File(file.path + ".next").mkdir()
        assertFalse(vault.end("John Doe"))
        assertEquals(listOf("John Doe first-token"), vault.held())
        assertEquals(listOf(VaultFault.NotWritten), faults)
    }
}
