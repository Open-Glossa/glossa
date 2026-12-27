package io.github.perlsowisdom.glossa

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import io.github.perlsowisdom.glossa.core.mobile.Keys
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val STORE = "AndroidKeyStore"
private const val ALIAS = "glossa.keys"
private const val CIPHER = "AES/GCM/NoPadding"
private const val IV = 12

/**
 * Keys and sign-ins of online services, encrypted with a key that never leaves the Android keystore.
 * The app is not backed up (AndroidManifest.xml), so they stay on this phone.
 */
class KeystoreKeys(context: Context) : Keys {
    private val prefs = context.getSharedPreferences("keys", Context.MODE_PRIVATE)

    @Synchronized
    private fun key(): SecretKey {
        val store = KeyStore.getInstance(STORE).apply { load(null) }
        (store.getKey(ALIAS, null) as SecretKey?)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).apply { init(spec) }.generateKey()
    }

    /** "" when nothing is stored, or when what is stored can no longer be read, so the person signs in again. */
    override fun get(name: String): String {
        val stored = prefs.getString(name, null) ?: return ""
        return try {
            val bytes = Base64.decode(stored, Base64.NO_WRAP)
            val cipher = Cipher.getInstance(CIPHER)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes, 0, IV))
            // The name is checked with the value, so one entry cannot stand in for another.
            cipher.updateAAD(name.toByteArray())
            String(cipher.doFinal(bytes, IV, bytes.size - IV))
        } catch (e: GeneralSecurityException) {
            Log.w("Glossa", "a stored key can no longer be read", e)
            ""
        }
    }

    override fun set(name: String, value: String) {
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        cipher.updateAAD(name.toByteArray())
        val bytes = cipher.iv + cipher.doFinal(value.toByteArray())
        check(prefs.edit().putString(name, Base64.encodeToString(bytes, Base64.NO_WRAP)).commit()) { "could not save the key" }
    }

    override fun delete(name: String) {
        check(prefs.edit().remove(name).commit()) { "could not remove the key" }
    }
}
