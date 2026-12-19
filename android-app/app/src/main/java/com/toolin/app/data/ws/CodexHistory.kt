package com.toolin.app.data.ws

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.mapNotNull
import org.json.JSONObject

internal data class WorkspaceLink(
    val id: String, val codexHistory: Boolean, val codexCompose: Boolean,
    val apiKeyCheck: Boolean = false, val apiProvider: String? = null,
    val historyStream: Boolean = false,
) {
    companion object {
        fun parse(status: JSONObject): WorkspaceLink? {
            val id = status.optString("workspace_id").takeIf { it.isNotBlank() } ?: return null
            if (status.optString("status") != "online") return null
            val features = status.optJSONArray("features")
            val names = if (features == null) emptyList() else (0 until features.length()).map { features.optString(it) }
            val provider = status.optString("api_provider").takeIf { !status.isNull("api_provider") && it.isNotBlank() }
            return WorkspaceLink(id, "codex.history" in names, "codex.compose" in names,
                "codex.api_key_check" in names, provider, "codex.history_stream" in names)
        }
    }
}

internal data class CodexSession(val id: String, val title: String, val status: String, val phoneOwned: Boolean = false)
internal data class CodexMessage(val id: String, val fromUser: Boolean, val text: String, val truncated: Boolean)
internal data class CodexPage(val recent: List<CodexMessage>, val next: String?)
internal data class ConversationHistory(
    val newest: CodexPage? = null,
    private val earlier: List<CodexMessage> = emptyList(),
    private val before: String? = null,
) {
    val messages get() = earlier + newest?.recent.orEmpty()
    val next get() = before?.takeIf { earlier.size < 300 }

    fun update(page: CodexPage): ConversationHistory {
        if (page == newest) return this
        val first = page.recent.firstOrNull()?.id
        val current = messages
        val overlap = current.indexOfFirst { it.id == first }
        // When the latest window has moved past the cache, paginate from the new
        // cursor rather than combining two windows with an invisible gap.
        if (overlap <= 0) return ConversationHistory(page, before = page.next)
        val recentIds = page.recent.mapTo(hashSetOf(), CodexMessage::id)
        return ConversationHistory(page, current.take(overlap).filterNot { it.id in recentIds }.takeLast(300), before)
    }

    fun prepend(requested: String, page: CodexPage): ConversationHistory {
        if (requested != next) return this
        val shown = messages.mapTo(hashSetOf(), CodexMessage::id)
        return copy(earlier = (page.recent.filterNot { it.id in shown } + earlier).takeLast(300),
            before = page.next?.takeUnless { it == requested })
    }
}

internal data class PhoneRun(
    val id: String,
    val session: String?,
    val status: String,
    val progress: String,
    val replies: List<CodexMessage>,
    val failure: String? = null,
) {
    val active get() = status == "queued" || status == "running"
}

internal suspend fun queryBridge(credential: BridgeCredential, type: String, payload: JSONObject, expected: String): JSONObject? =
    try { BridgeClient.request(credential, type, payload, expected) }
    catch (e: CancellationException) { throw e }
    catch (_: Exception) { null }

internal object CodexHistory {
    suspend fun sessions(credential: BridgeCredential, workspace: String): List<CodexSession>? =
        queryBridge(credential, "session.list.req", JSONObject().put("workspace_id", workspace), "session.list.res")?.let(::parseSessions)

    suspend fun messages(credential: BridgeCredential, workspace: String, id: String, cursor: String? = null): CodexPage? {
        val body = JSONObject().put("workspace_id", workspace).put("session_id", id)
        if (cursor != null) body.put("cursor", cursor)
        return queryBridge(credential, "session.history.req", body, "session.history.res")?.let { parseMessages(it, id) }
    }

    fun watch(credential: BridgeCredential, workspace: String, id: String) =
        BridgeClient.historyStream(credential, JSONObject().put("workspace_id", workspace).put("session_id", id))
            .mapNotNull { parseMessages(it, id) }

    suspend fun send(
        credential: BridgeCredential, workspace: String, id: String, text: String,
        session: String?, apiKey: String,
    ): PhoneRun? {
        val body = JSONObject().put("workspace_id", workspace).put("request_id", id).put("prompt", text)
            .put("mode", "confirm_each").put("session_id", session.orEmpty()).put("api_key", apiKey)
        return queryBridge(credential, "exec.request", body, "exec.accepted")?.let { parseRun(it, id) }
    }

    suspend fun runStatus(credential: BridgeCredential, workspace: String, id: String, cancel: Boolean = false): PhoneRun? {
        val body = JSONObject().put("workspace_id", workspace).put("run_id", id)
        return queryBridge(credential, if (cancel) "exec.cancel" else "exec.status", body, "exec.status")?.let { parseRun(it, id) }
    }

    fun parseSessions(data: JSONObject): List<CodexSession>? {
        val rows = data.optJSONArray("sessions") ?: return null
        return (0 until rows.length()).mapNotNull { index ->
            val row = rows.optJSONObject(index) ?: return@mapNotNull null
            val id = row.optString("session_id").takeIf(String::isNotBlank) ?: return@mapNotNull null
            CodexSession(id, row.optString("title").ifBlank { "未命名会话" }, row.optString("status"), row.optBoolean("phone_owned"))
        }.distinctBy(CodexSession::id)
    }

    fun parseMessages(data: JSONObject, id: String): CodexPage? {
        if (data.optString("session_id") != id) return null
        if (data.optJSONArray("messages") == null) return null
        return CodexPage(messageRows(data), data.optString("next_cursor").takeIf { !data.isNull("next_cursor") && it.isNotBlank() })
    }

    fun parseRun(data: JSONObject, id: String): PhoneRun? {
        if (data.optString("run_id") != id) return null
        val status = data.optString("status")
        if (status !in setOf("queued", "running", "success", "failed", "cancelled")) return null
        val session = data.optString("session_id").takeIf { !data.isNull("session_id") && it.isNotBlank() }
        val failure = data.optString("failure").takeIf { it in setOf("api_auth", "api_access", "api_quota", "api_model", "network", "session_unavailable", "timeout", "cli_failed") }
        return PhoneRun(id, session, status, data.optString("progress"), messageRows(data).filterNot(CodexMessage::fromUser), failure)
    }

    private fun messageRows(data: JSONObject): List<CodexMessage> {
        val rows = data.optJSONArray("messages") ?: return emptyList()
        return (0 until rows.length()).mapNotNull { index ->
            val row = rows.optJSONObject(index) ?: return@mapNotNull null
            val messageId = row.optString("id")
            val text = row.optString("text")
            val role = row.optString("role")
            if (messageId.isBlank() || text.isBlank() || role !in setOf("user", "codex")) return@mapNotNull null
            CodexMessage(messageId, role == "user", text, row.optBoolean("truncated"))
        }.distinctBy(CodexMessage::id)
    }
}
