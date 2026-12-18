package com.toolin.app.data.repo

import android.content.Context

internal enum class Channel(val label: String) {
    Lan("局域网"), Tailscale("Tailscale");

    fun endpoint(value: String): String? {
        val parts = value.trim().split(':', limit = 3)
        if (parts.size != 2) return null
        val octets = parts[0].split('.').map { it.asDecimal(255) ?: return null }
        if (octets.size != 4) return null
        val (a, b) = octets
        val allowed = when (this) {
            Lan -> a == 10 || (a == 172 && b in 16..31) || (a == 192 && b == 168) || (a == 169 && b == 254)
            Tailscale -> a == 100 && b in 64..127
        }
        if (!allowed) return null
        val port = parts[1].asDecimal(65535)?.takeIf { it > 0 } ?: return null
        return octets.joinToString(".") + ":$port"
    }
}

internal data class DeviceDraft(val name: String, val lan: String?, val tailscale: String?) {
    fun address(channel: Channel): String? = if (channel == Channel.Lan) lan else tailscale
}

internal class ConnectionSettings(context: Context) {
    private val prefs = context.getSharedPreferences("toolin_connection_draft", Context.MODE_PRIVATE)

    fun readDraft(): DeviceDraft? {
        val name = prefs.getString("name", null) ?: return null
        return DeviceDraft(name, prefs.getString("lan", null), prefs.getString("tailscale", null))
    }

    fun save(draft: DeviceDraft): Boolean = prefs.edit()
        .putString("name", draft.name)
        .putString("lan", draft.lan)
        .putString("tailscale", draft.tailscale)
        .commit()

    fun clear(): Boolean = prefs.edit().remove("name").remove("lan").remove("tailscale").commit()

    fun channel(): Channel = Channel.entries.firstOrNull { it.name == prefs.getString("channel", null) } ?: Channel.Lan

    fun setChannel(channel: Channel): Boolean = prefs.edit().putString("channel", channel.name).commit()
}

private fun String.asDecimal(max: Int): Int? = takeIf {
    length in 1..5 && all { it in '0'..'9' } && (length == 1 || this[0] != '0')
}?.toIntOrNull()?.takeIf { it <= max }
