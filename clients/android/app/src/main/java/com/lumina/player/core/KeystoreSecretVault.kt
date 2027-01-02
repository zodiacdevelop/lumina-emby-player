package com.lumina.player.core

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import uniffi.lumina_ffi.FfiEventListener
import uniffi.lumina_ffi.FfiSecretVault
import java.nio.ByteBuffer
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Hardware-backed Android Keystore (TEE / StrongBox AES-256-GCM) implementation of [FfiSecretVault].
 * Seals all Emby/Jellyfin access tokens, WebDAV passwords, and E2E Cloud Sync passphrases
 * persisted by `lumina-core` on Android Phones, Tablets, and Android TV / Google TV devices.
 */
class KeystoreSecretVault : FfiSecretVault {
    private val keyStoreProvider = "AndroidKeyStore"
    private val keyAlias = "com.lumina.player.vault.aes256.v1"
    private val transformation = "AES/GCM/NoPadding"
    private val prefix = "android_ks_v1:"
    private val gcmTagBits = 128

    @Synchronized
    override fun sealSecret(plaintext: String): String {
        val cipher = Cipher.getInstance(transformation)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateSecretKey())
        val iv = cipher.iv
        val ct = cipher.doFinal(plaintext.toByteArray(Charsets.UTF_8))

        val buf = ByteBuffer.allocate(1 + iv.size + ct.size)
        buf.put(iv.size.toByte())
        buf.put(iv)
        buf.put(ct)
        return prefix + Base64.encodeToString(buf.array(), Base64.NO_WRAP)
    }

    @Synchronized
    override fun openSecret(ciphertext: String): String {
        val trimmed = ciphertext.trim()
        require(trimmed.startsWith(prefix)) { "Unsupported Android Keystore token prefix" }

        val raw = Base64.decode(trimmed.removePrefix(prefix), Base64.NO_WRAP)
        require(raw.size > 16) { "Truncated Keystore ciphertext" }

        val ivLen = raw[0].toInt() and 0xFF
        require(ivLen in 12..16 && raw.size > 1 + ivLen) { "Invalid AES-GCM IV length" }

        val iv = raw.copyOfRange(1, 1 + ivLen)
        val ct = raw.copyOfRange(1 + ivLen, raw.size)

        val cipher = Cipher.getInstance(transformation)
        cipher.init(Cipher.DECRYPT_MODE, getOrCreateSecretKey(), GCMParameterSpec(gcmTagBits, iv))
        val plain = cipher.doFinal(ct)
        return String(plain, Charsets.UTF_8)
    }

    private fun getOrCreateSecretKey(): SecretKey {
        val ks = KeyStore.getInstance(keyStoreProvider).apply { load(null) }
        val existing = ks.getEntry(keyAlias, null) as? KeyStore.SecretKeyEntry
        if (existing != null) {
            return existing.secretKey
        }

        val keyGen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, keyStoreProvider)
        val spec = KeyGenParameterSpec.Builder(
            keyAlias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setRandomizedEncryptionRequired(true)
            .build()
        keyGen.init(spec)
        return keyGen.generateKey()
    }
}

class AndroidEventBridge(
    private val onDownloadsChanged: () -> Unit
) : FfiEventListener {
    override fun onEvent(eventName: String, payloadJson: String) {
        if (eventName == "downloads-updated") {
            onDownloadsChanged()
        }
    }
}
