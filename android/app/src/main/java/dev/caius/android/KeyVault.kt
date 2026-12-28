package dev.caius.android

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Secrets of this phone: its pairing identity and the user's Composio key. They are stored
 * encrypted. The key that opens them is made inside Android Keystore and cannot leave it.
 */
class KeyVault(context: Context) {
    private val stored = context.getSharedPreferences("vault", Context.MODE_PRIVATE)

    private fun master(): SecretKey {
        val keystore = KeyStore.getInstance(PROVIDER).apply { load(null) }
        (keystore.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER).run {
            init(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build(),
            )
            generateKey()
        }
    }

    fun put(name: String, value: ByteArray) {
        val cipher = Cipher.getInstance(MODE).apply { init(Cipher.ENCRYPT_MODE, master()) }
        // The name is bound to the value, so two entries cannot be swapped.
        cipher.updateAAD(name.toByteArray())
        val sealed = cipher.iv + cipher.doFinal(value)
        stored.edit().putString(name, Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
    }

    /** Null if nothing is stored, or if it can no longer be opened. */
    fun get(name: String): ByteArray? = runCatching {
        val sealed = Base64.decode(stored.getString(name, null) ?: return null, Base64.NO_WRAP)
        val cipher = Cipher.getInstance(MODE)
        cipher.init(Cipher.DECRYPT_MODE, master(), GCMParameterSpec(128, sealed, 0, IV))
        cipher.updateAAD(name.toByteArray())
        cipher.doFinal(sealed, IV, sealed.size - IV)
    }.getOrNull()

    fun remove(name: String) = stored.edit().remove(name).apply()

    /** The identity the computer recognises this phone by. */
    fun deviceKey(): ByteArray =
        get(DEVICE) ?: ByteArray(32).also { SecureRandom().nextBytes(it); put(DEVICE, it) }

    companion object {
        const val COMPOSIO = "composio"
        private const val DEVICE = "device"
        private const val PROVIDER = "AndroidKeyStore"
        private const val ALIAS = "caius-vault"
        private const val MODE = "AES/GCM/NoPadding"
        private const val IV = 12
    }
}
