package dev.swarm.platform

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Failure of a native secret operation with a stable code the Rust shell maps
 * to `SecretError`. The exception message and logs never contain key material.
 */
internal class SecretException(val code: String) : Exception(code)

/**
 * Android Keystore-backed secret storage.
 *
 * Values are encrypted with AES-256-GCM using a non-exportable key in the
 * Android KeyStore and stored as Base64(iv || ciphertext) in a private
 * SharedPreferences file. The secret key is bound as additional authenticated
 * data so a stored entry cannot be moved to another key. There is deliberately
 * no plaintext fallback: any Keystore or storage failure rejects the call.
 */
internal object SwarmSecrets {
  private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
  private const val KEY_ALIAS = "dev.swarm.secrets.v1"
  private const val PREFS_NAME = "swarm_secrets"
  private const val TRANSFORMATION = "AES/GCM/NoPadding"
  private const val IV_BYTES = 12
  private const val TAG_BITS = 128
  private const val MAX_KEY_CHARS = 128
  private const val MAX_VALUE_BYTES = 2048

  fun get(context: Context, key: String): String? {
    validateKey(key)
    val prefs = prefs(context)
    val encoded = try {
      prefs.getString(key, null)
    } catch (e: RuntimeException) {
      throw SecretException("SECRET_CORRUPT")
    } ?: return null
    return decrypt(key, encoded)
  }

  fun set(context: Context, key: String, value: String) {
    validateKey(key)
    validateValue(value)
    val encoded = encrypt(key, value)
    val committed = try {
      prefs(context).edit().putString(key, encoded).commit()
    } catch (e: RuntimeException) {
      false
    }
    if (!committed) {
      throw SecretException("SECRET_IO")
    }
  }

  fun delete(context: Context, key: String) {
    validateKey(key)
    val prefs = prefs(context)
    val exists = try {
      prefs.contains(key)
    } catch (e: RuntimeException) {
      throw SecretException("SECRET_CORRUPT")
    }
    if (!exists) return
    val committed = try {
      prefs.edit().remove(key).commit()
    } catch (e: RuntimeException) {
      false
    }
    if (!committed) {
      throw SecretException("SECRET_IO")
    }
  }

  private fun prefs(context: Context) =
    context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

  private fun validateKey(key: String) {
    if (key.isEmpty() || key.length > MAX_KEY_CHARS) {
      throw SecretException("INVALID_KEY")
    }
    for (index in key.indices) {
      val code = key[index]
      val alphanumeric = code in 'a'..'z' || code in '0'..'9'
      val separator = code == '.' || code == '_' || code == '-'
      if (!alphanumeric && !separator) {
        throw SecretException("INVALID_KEY")
      }
      if ((index == 0 || index == key.lastIndex) && !alphanumeric) {
        throw SecretException("INVALID_KEY")
      }
    }
  }

  private fun validateValue(value: String) {
    if (value.isEmpty()) {
      throw SecretException("INVALID_VALUE")
    }
    if (value.indexOf('\u0000') >= 0) {
      throw SecretException("INVALID_VALUE")
    }
    val bytes = value.toByteArray(Charsets.UTF_8)
    if (bytes.size > MAX_VALUE_BYTES) {
      throw SecretException("INVALID_VALUE")
    }
  }

  private fun loadKeyStore(): KeyStore {
    try {
      return KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
    } catch (e: GeneralSecurityException) {
      throw SecretException("SECRET_UNAVAILABLE")
    } catch (e: IOException) {
      throw SecretException("SECRET_UNAVAILABLE")
    } catch (e: RuntimeException) {
      throw SecretException("SECRET_UNAVAILABLE")
    }
  }

  private fun encryptingKey(): SecretKey {
    val keyStore = loadKeyStore()
    val existing = try {
      keyStore.getKey(KEY_ALIAS, null)
    } catch (e: GeneralSecurityException) {
      throw SecretException("SECRET_UNAVAILABLE")
    } catch (e: RuntimeException) {
      throw SecretException("SECRET_UNAVAILABLE")
    }
    if (existing is SecretKey) {
      return existing
    }
    return try {
      val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
      generator.init(
        KeyGenParameterSpec.Builder(
          KEY_ALIAS,
          KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
          .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
          .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
          .setKeySize(256)
          .setRandomizedEncryptionRequired(true)
          .build(),
      )
      generator.generateKey()
    } catch (e: GeneralSecurityException) {
      throw SecretException("SECRET_UNAVAILABLE")
    } catch (e: RuntimeException) {
      throw SecretException("SECRET_UNAVAILABLE")
    }
  }

  private fun decryptingKey(): SecretKey {
    val keyStore = loadKeyStore()
    val existing = try {
      keyStore.getKey(KEY_ALIAS, null)
    } catch (e: java.security.UnrecoverableKeyException) {
      throw SecretException("SECRET_CORRUPT")
    } catch (e: GeneralSecurityException) {
      throw SecretException("SECRET_UNAVAILABLE")
    } catch (e: RuntimeException) {
      throw SecretException("SECRET_UNAVAILABLE")
    }
    if (existing !is SecretKey) {
      throw SecretException("SECRET_CORRUPT")
    }
    return existing
  }

  private fun encrypt(key: String, value: String): String {
    val secretKey = encryptingKey()
    try {
      val cipher = Cipher.getInstance(TRANSFORMATION)
      cipher.init(Cipher.ENCRYPT_MODE, secretKey)
      cipher.updateAAD(key.toByteArray(Charsets.UTF_8))
      val ciphertext = cipher.doFinal(value.toByteArray(Charsets.UTF_8))
      val iv = cipher.iv
      if (iv == null || iv.size != IV_BYTES) {
        throw SecretException("SECRET_UNAVAILABLE")
      }
      val combined = ByteArray(iv.size + ciphertext.size)
      System.arraycopy(iv, 0, combined, 0, iv.size)
      System.arraycopy(ciphertext, 0, combined, iv.size, ciphertext.size)
      return Base64.encodeToString(combined, Base64.NO_WRAP)
    } catch (e: SecretException) {
      throw e
    } catch (e: GeneralSecurityException) {
      throw SecretException("SECRET_UNAVAILABLE")
    } catch (e: RuntimeException) {
      throw SecretException("SECRET_UNAVAILABLE")
    }
  }

  private fun decrypt(key: String, encoded: String): String {
    val combined = try {
      Base64.decode(encoded, Base64.NO_WRAP)
    } catch (e: IllegalArgumentException) {
      throw SecretException("SECRET_CORRUPT")
    }
    if (combined.size <= IV_BYTES) {
      throw SecretException("SECRET_CORRUPT")
    }
    val iv = combined.copyOfRange(0, IV_BYTES)
    val ciphertext = combined.copyOfRange(IV_BYTES, combined.size)
    val secretKey = decryptingKey()
    val plaintext = try {
      val cipher = Cipher.getInstance(TRANSFORMATION)
      cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(TAG_BITS, iv))
      cipher.updateAAD(key.toByteArray(Charsets.UTF_8))
      cipher.doFinal(ciphertext)
    } catch (e: AEADBadTagException) {
      throw SecretException("SECRET_CORRUPT")
    } catch (e: GeneralSecurityException) {
      throw SecretException("SECRET_CORRUPT")
    } catch (e: IllegalArgumentException) {
      throw SecretException("SECRET_CORRUPT")
    }
    return String(plaintext, Charsets.UTF_8)
  }
}
