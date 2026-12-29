package works.windmill.system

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

    private fun session(account: String, token: String) = Session(account, Credential(token), name = "John", email = "john@example.com")

    private suspend fun SessionVault.held() = sessions()?.map { "${it.account} ${it.credential.token} ${it.name} ${it.email}" }

    @Test
    fun `the next process finds what was kept, and the file says none of it`() = runBlocking {
        val seal = TurnedOver()
        assertTrue(vault(seal).keep(session("John Doe", "first-token")))

        val vault = vault(seal)
        assertEquals(listOf("John Doe first-token John john@example.com"), vault.held())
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
    fun `without its key everybody signs in again, and it is told once`() = runBlocking {
        vault(TurnedOver()).keep(session("John Doe", "first-token"))

        val vault = vault(TurnedOver(isThere = false))
        assertEquals(emptyList<String>(), vault.held())
        assertEquals(emptyList<String>(), vault.held())
        assertEquals(listOf(VaultFault.Lost), faults)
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
        assertEquals(listOf("John Doe first-token John john@example.com"), vault.held())
        assertEquals(setOf(VaultFault.Shut), faults.toSet())
    }

    @Test
    fun `what could not be written is not kept`() = runBlocking {
        val seal = TurnedOver()
        val vault = vault(seal)
        vault.keep(session("John Doe", "first-token"))

        File(file.path + ".next").mkdir()
        assertFalse(vault.end("John Doe"))
        assertEquals(listOf("John Doe first-token John john@example.com"), vault.held())
        assertEquals(listOf(VaultFault.NotWritten), faults)
    }
}
