package com.toolin.app.data.repo

import java.util.UUID
import org.json.JSONException
import org.json.JSONObject

internal sealed interface PairingCode {
    data class Available(val draft: DeviceDraft, val expiresAt: Long, val offer: BridgeOffer?) : PairingCode
    data object Invalid : PairingCode
    data object Expired : PairingCode

    companion object {
        fun parse(text: String, now: Long): PairingCode {
            if (text.length !in 2..8192) return Invalid
            val json = try {
                JSONObject(text)
            } catch (_: JSONException) {
                return Invalid
            }
            val id = json.string("device_id") ?: return Invalid
            val uuid = try { UUID.fromString(id) } catch (_: IllegalArgumentException) { return Invalid }
            if (!uuid.toString().equals(id, ignoreCase = true) || uuid.version() != 4 || uuid.variant() != 2) return Invalid
            val name = json.string("device_name")?.takeIf {
                it.length in 1..80 && it.isNotBlank() && it.none(Char::isISOControl)
            } ?: return Invalid
            val expiresAt = json.integer("expires_at") ?: return Invalid
            val port = json.integer("port")?.takeIf { it in 1..65535 } ?: return Invalid
            val token = json.string("pairing_token")?.takeIf { it.allVisibleAscii(1024) } ?: return Invalid
            val secret = json.string("secret_b32") ?: return Invalid
            if (!Regex("[A-Z2-7]{16,128}={0,6}", RegexOption.IGNORE_CASE).matches(secret)) return Invalid

            fun endpoint(key: String, channel: Channel): String? {
                val value = json.string(key) ?: return null
                return channel.endpoint(value)?.takeIf { it.substringAfter(':').toLong() == port }
            }

            val lan = endpoint("lan_addr", Channel.Lan)
            val tailscale = endpoint("tailscale_addr", Channel.Tailscale)
            if (lan == null && tailscale == null) return Invalid
            if (expiresAt <= now) return Expired
            val pin = json.string("tls_cert_sha256")
            if (pin != null && !Regex("[a-fA-F0-9]{64}").matches(pin)) return Invalid
            val offer = pin?.let { BridgeOffer(uuid.toString(), it.lowercase(), token, secret) }
            return Available(DeviceDraft(name, lan, tailscale), expiresAt, offer)
        }
    }
}

internal class BridgeOffer(val device: String, val pin: String, val token: String, val secret: String)

internal fun String.allVisibleAscii(max: Int): Boolean = length in 1..max && all { it in '!'..'~' }

private fun JSONObject.string(key: String): String? = opt(key) as? String

private fun JSONObject.integer(key: String): Long? = when (val value = opt(key)) {
    is Int -> value.toLong()
    is Long -> value
    else -> null
}
