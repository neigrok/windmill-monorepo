package works.windmill.system

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

// Closes bytes so that this phone alone opens them again. Both throw a GeneralSecurityException where the phone cannot do it now.
interface Seal {
    fun close(bytes: ByteArray): ByteArray

    // None where the key that closed them is gone for good, or something else closed them.
    fun open(closed: ByteArray): ByteArray?
}

// By a key of the Android Keystore, which never leaves it.
class KeystoreSeal(private val name: String) : Seal {
    override fun close(bytes: ByteArray): ByteArray = kept {
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.ENCRYPT_MODE, key() ?: made())

        cipher.iv + cipher.doFinal(bytes)
    }

    override fun open(closed: ByteArray): ByteArray? = kept {
        if (closed.size <= NONCE_BYTES) return@kept null

        try {
            val key = key() ?: return@kept null
            val cipher = Cipher.getInstance(CIPHER)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, closed, 0, NONCE_BYTES))
            cipher.doFinal(closed, NONCE_BYTES, closed.size - NONCE_BYTES)
        } catch (_: AEADBadTagException) {
            null
        } catch (_: KeyPermanentlyInvalidatedException) {
            null
        } catch (_: UnrecoverableKeyException) {
            null
        }
    }

    // The keystore's process may be gone for a moment, which Android says by an exception of no kind of its own.
    private fun <Answer> kept(use: () -> Answer): Answer = try {
        use()
    } catch (error: RuntimeException) {
        throw GeneralSecurityException(error)
    }

    private fun key(): SecretKey? {
        val keys = KeyStore.getInstance(KEYSTORE).apply { load(null) }

        return keys.getKey(name, null) as SecretKey?
    }

    private fun made(): SecretKey {
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        val form = KeyGenParameterSpec.Builder(name, purposes)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        val maker = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        maker.init(form)

        return maker.generateKey()
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val CIPHER = "AES/GCM/NoPadding"
        const val NONCE_BYTES = 12
        const val TAG_BITS = 128
    }
}
