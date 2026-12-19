package com.toolin.app.data.ws

import android.util.Base64
import com.toolin.app.data.repo.Channel
import com.toolin.app.data.repo.PairingCode
import com.toolin.app.ffi.currentTotp
import com.toolin.app.ffi.protocolVersion
import com.toolin.app.ffi.signClientFrame
import com.toolin.app.ffi.verifyServerFrame
import java.net.Proxy
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.UUID
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLException
import javax.net.ssl.X509TrustManager
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel as FlowChannel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONObject

internal class BridgeCredential(val device: String, val endpoint: String, val pin: String, val token: String, val secret: String) {
    fun encode(): String = JSONObject().put("device", device).put("endpoint", endpoint)
        .put("pin", pin).put("token", token).put("secret", secret).toString()

    companion object {
        fun decode(text: String): BridgeCredential? = try {
            val json = JSONObject(text)
            val endpoint = json.getString("endpoint")
            val pin = json.getString("pin")
            if (Channel.entries.none { it.endpoint(endpoint) == endpoint } || !PIN.matches(pin)) null
            else BridgeCredential(json.getString("device"), endpoint, pin, json.getString("token"), json.getString("secret"))
        } catch (_: Exception) { null }
    }
}

private val PIN = Regex("[a-f0-9]{64}")

internal sealed interface PairResult {
    data class Success(val credential: BridgeCredential) : PairResult
    data class Failed(val reason: String) : PairResult
}

private data class WireResult(val reply: JSONObject? = null, val error: String = "电脑端未返回有效响应。")

internal object BridgeClient {
    private val random = SecureRandom()
    val nativeAvailable: Boolean by lazy {
        try { protocolVersion().toInt() == 1 } catch (_: LinkageError) { false }
    }

    suspend fun pair(code: PairingCode.Available, preferred: Channel): PairResult {
        if (!nativeAvailable) return PairResult.Failed("手机协议组件加载失败，请更新应用。")
        val offer = code.offer ?: return PairResult.Failed("配对码缺少证书指纹，请使用新版电脑端配对码。")
        val endpoint = code.draft.address(preferred) ?: code.draft.address(if (preferred == Channel.Lan) Channel.Tailscale else Channel.Lan) ?: return PairResult.Failed("配对码没有可用网络地址。")
        val now = System.currentTimeMillis()
        if (now >= code.expiresAt) return PairResult.Failed("配对码已过期，请重新生成。")
        val totp = currentTotp(offer.secret, now.toULong()) ?: return PairResult.Failed("配对码校验字段有误。")
        val frame = envelope(offer.device, "pair.request", JSONObject().put("pairing_token", offer.token)
            .put("totp_code", totp).put("client_pub_info", JSONObject().put("platform", "android"))
            .put("protocol_version", 1).put("min_supported", 1), now)
        val result = call(endpoint, offer.pin, frame.toString(), frame.getString("id"), offer.device)
        val reply = result.reply ?: return PairResult.Failed(result.error)
        val content = reply.optJSONObject("payload") ?: return PairResult.Failed("电脑端返回的数据格式有误。")
        if (reply.optString("type") != "pair.accept") return PairResult.Failed(when (content.optString("code")) {
            "PAIR_TOKEN_EXPIRED" -> "配对码已过期或已使用，请重新生成。"
            "AUTH_TOTP_FAILED" -> "配对验证失败，请确认手机与电脑开启自动校时。"
            "AUTH_INVALID_TOKEN" -> "配对码已失效或设备时间差过大，请重新生成。"
            "RATE_LIMITED" -> "配对尝试次数过多，请重新生成。"
            "VERSION_UNSUPPORTED" -> "手机与电脑协议版本不同，请更新。"
            else -> "电脑端返回配对失败，请重新生成配对码。"
        })
        val token = content.optString("session_token").takeIf { it.length == 43 } ?: return PairResult.Failed("设备会话格式有误。")
        if (content.optInt("protocol_version") != 1 || content.optString("device_id") != offer.device
            || !verifyServerFrame(reply.toString(), offer.secret, token)) return PairResult.Failed("电脑端响应签名验证失败，请重新生成配对码。")
        return PairResult.Success(BridgeCredential(offer.device, endpoint, offer.pin, token, offer.secret))
    }

    suspend fun request(credential: BridgeCredential, type: String, payload: JSONObject, expected: String): JSONObject? {
        if (!nativeAvailable) return null
        val frame = envelope(credential.device, type, payload, System.currentTimeMillis())
        val wire = signClientFrame(frame.toString(), credential.secret, credential.token) ?: return null
        val response = call(credential.endpoint, credential.pin, wire, frame.getString("id"), credential.device).reply ?: return null
        if (response.optString("type") != expected || !verifyServerFrame(response.toString(), credential.secret, credential.token)) return null
        return response.optJSONObject("payload")
    }

    fun historyStream(credential: BridgeCredential, payload: JSONObject) = callbackFlow {
        if (!nativeAvailable) { close(); return@callbackFlow }
        val frame = envelope(credential.device, "session.subscribe", payload, System.currentTimeMillis())
        val wire = signClientFrame(frame.toString(), credential.secret, credential.token)
        if (wire == null) { close(); return@callbackFlow }
        val id = frame.getString("id")
        val client = client(credential.pin).newBuilder().pingInterval(10, TimeUnit.SECONDS).build()
        val socket = client.newWebSocket(Request.Builder().url("wss://${credential.endpoint}/v1/control").build(), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                if (!webSocket.send(wire)) close()
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                val response = if (text.length <= 262_144) runCatching { JSONObject(text) }.getOrNull() else null
                if (response == null || response.optInt("v") != 1 || response.optString("id") != id ||
                    response.optString("device_id") != credential.device ||
                    !verifyServerFrame(text, credential.secret, credential.token)) { close(); return }
                when (response.optString("type")) {
                    "session.history.res" -> response.optJSONObject("payload")?.let { trySend(it) } ?: close()
                    "heartbeat" -> Unit
                    else -> close()
                }
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { close() }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) { close() }
        })
        awaitClose {
            socket.cancel()
            client.connectionPool.evictAll()
            client.dispatcher.executorService.shutdown()
        }
    }.buffer(FlowChannel.CONFLATED)

    suspend fun preview(credential: BridgeCredential, workspace: String, path: String): String? {
        val body = JSONObject().put("workspace_id", workspace).put("path", path)
        val ticket = request(credential, "file.download.init", body, "file.download.init") ?: return null
        val size = ticket.optInt("size", -1)
        val hash = ticket.optString("sha256")
        val token = ticket.optString("download_token")
        if (size !in 0..65_536 || ticket.optString("url") != "/v1/file" || !PIN.matches(hash)
            || !Regex("[A-Za-z0-9_-]{43}").matches(token)) return null
        return withContext(Dispatchers.IO) {
            val client = client(credential.pin)
            try {
                val req = Request.Builder().url("https://${credential.endpoint}/v1/file")
                    .header("Authorization", "Bearer $token").build()
                client.newCall(req).execute().use { response ->
                    val source = response.body?.source() ?: return@use null
                    if (!response.isSuccessful || source.request(size.toLong() + 1)) return@use null
                    val bytes = source.readByteArray()
                    val expected = hash.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
                    if (bytes.size != size || !MessageDigest.isEqual(expected, MessageDigest.getInstance("SHA-256").digest(bytes))) null
                    else Charsets.UTF_8.newDecoder().decode(java.nio.ByteBuffer.wrap(bytes)).toString()
                }
            } finally {
                client.connectionPool.evictAll()
                client.dispatcher.executorService.shutdown()
            }
        }
    }

    private fun envelope(device: String, type: String, payload: JSONObject, now: Long): JSONObject = JSONObject()
        .put("v", 1).put("type", type).put("id", UUID.randomUUID().toString()).put("ts", now)
        .put("device_id", device).put("nonce", Base64.encodeToString(ByteArray(16).apply(random::nextBytes), Base64.NO_WRAP or Base64.NO_PADDING))
        .put("payload", payload)

    private suspend fun call(endpoint: String, pin: String, text: String, id: String, device: String): WireResult {
        val client = client(pin)
        val result = CompletableDeferred<WireResult>()
        val socket = client.newWebSocket(Request.Builder().url("wss://$endpoint/v1/control").build(), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                if (!webSocket.send(text)) result.complete(WireResult(error = "电脑连接已断开，请重试。"))
            }
            override fun onMessage(webSocket: WebSocket, text: String) {
                if (text.length > 262_144) { result.complete(WireResult(error = "电脑端响应超出限制。")); return }
                val message = try { JSONObject(text) } catch (_: Exception) { null }
                result.complete(WireResult(reply = message?.takeIf { it.optInt("v") == 1 && it.optString("id") == id && it.optString("device_id") == device }))
            }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                result.complete(WireResult(error = when {
                    t is SSLException || t is CertificateException -> "电脑证书验证失败，请使用刚生成的配对码。"
                    t is SocketTimeoutException || t is NoRouteToHostException -> "连接 $endpoint 超时或路由不可达；请确认同一 Wi-Fi、局域网互通及 VPN 局域网设置。"
                    t is ConnectException -> "连接 $endpoint 失败；请确认电脑 Bridge 正在监听且防火墙允许连接。"
                    response != null -> "电脑 WebSocket 握手失败（HTTP ${response.code}）。"
                    else -> "连接 $endpoint 中断，请检查局域网。"
                }))
            }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) { result.complete(WireResult(error = "电脑已关闭配对连接。")) }
        })
        return try { withTimeoutOrNull(12_000) { result.await() } ?: WireResult(error = "等待 $endpoint 响应超时，请检查局域网连接。") } finally {
            socket.cancel()
            client.connectionPool.evictAll()
            client.dispatcher.executorService.shutdown()
        }
    }

    private fun client(pin: String): OkHttpClient {
        require(PIN.matches(pin))
        val expected = pin.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
        val trust = object : X509TrustManager {
            override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
            override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) { throw CertificateException("No client certificates") }
            override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
                val leaf = chain.firstOrNull() ?: throw CertificateException("Empty certificate chain")
                leaf.checkValidity()
                if (!MessageDigest.isEqual(expected, MessageDigest.getInstance("SHA-256").digest(leaf.encoded))) {
                    throw CertificateException("Toolin certificate fingerprint mismatch")
                }
            }
        }
        val context = SSLContext.getInstance("TLS").apply { init(null, arrayOf(trust), random) }
        return OkHttpClient.Builder().sslSocketFactory(context.socketFactory, trust).proxy(Proxy.NO_PROXY)
            .followRedirects(false).followSslRedirects(false).retryOnConnectionFailure(false)
            .connectTimeout(6, TimeUnit.SECONDS).build()
    }
}
