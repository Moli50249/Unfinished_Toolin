package com.toolin.app.data.api

import com.toolin.app.data.repo.allVisibleAscii
import com.toolin.app.data.ws.BridgeCredential
import com.toolin.app.data.ws.queryBridge
import org.json.JSONObject

internal enum class KeyCheck { Valid, Invalid, AccessLimited, NotConnected, NetworkUnavailable, RateLimited }

internal object ApiKeyValidation {
    suspend fun checkViaBridge(credential: BridgeCredential, workspace: String, key: String): KeyCheck {
        if (!key.allVisibleAscii(1024)) return KeyCheck.Invalid
        val response = queryBridge(credential, "auth.verify", JSONObject().put("purpose", "api_key_check")
            .put("workspace_id", workspace).put("api_key", key), "auth.verify")
        return classify(response?.optString("status"))
    }

    internal fun classify(status: String?): KeyCheck = when (status) {
            "valid" -> KeyCheck.Valid
            "invalid" -> KeyCheck.Invalid
            "access_limited" -> KeyCheck.AccessLimited
            "rate_limited" -> KeyCheck.RateLimited
            else -> KeyCheck.NetworkUnavailable
    }
}
