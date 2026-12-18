package com.toolin.app.security.keystore

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

internal class ApiKeyStore(context: Context, bridge: Boolean = false) {
    private val prefs = context.getSharedPreferences("toolin_credentials", Context.MODE_PRIVATE)
    private val slot = if (bridge) "bridge_v1" else "api_key_v1"
    private val alias = "toolin_$slot"

    fun hasKey(): Boolean = prefs.contains(slot)

    fun observePresence(onChanged: (Boolean) -> Unit): AutoCloseable {
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, changed ->
            if (changed == slot || changed == null) onChanged(hasKey())
        }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        return AutoCloseable { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }

    @Synchronized
    fun save(value: String): Boolean {
        val key = keyStore().getKey(alias, null) as? SecretKey ?: KeyGenerator.getInstance(
            KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore",
        ).apply {
            init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build())
        }.generateKey()
        val cipher = Cipher.getInstance(TRANSFORM)
        cipher.init(Cipher.ENCRYPT_MODE, key)
        check(cipher.iv.size == IV_SIZE)
        val bytes = value.toByteArray(Charsets.UTF_8)
        val text = try {
            Base64.encodeToString(cipher.iv + cipher.doFinal(bytes), Base64.NO_WRAP)
        } finally {
            bytes.fill(0)
        }
        return prefs.edit().putString(slot, text).commit()
    }

    @Synchronized
    fun read(): String? {
        val saved = prefs.getString(slot, null) ?: return null
        val raw = Base64.decode(saved, Base64.NO_WRAP)
        check(raw.size > IV_SIZE + TAG_BITS / 8)
        val key = keyStore().getKey(alias, null) as? SecretKey ?: return null
        val cipher = Cipher.getInstance(TRANSFORM)
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, raw, 0, IV_SIZE))
        val bytes = cipher.doFinal(raw, IV_SIZE, raw.size - IV_SIZE)
        return try { bytes.toString(Charsets.UTF_8) } finally { bytes.fill(0) }
    }

    @Synchronized
    fun clear(): Boolean {
        if (!prefs.edit().remove(slot).commit()) return false
        keyStore().deleteEntry(alias)
        return true
    }

    private fun keyStore(): KeyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    private companion object {
        const val TRANSFORM = "AES/GCM/NoPadding"
        const val IV_SIZE = 12
        const val TAG_BITS = 128
    }
}
