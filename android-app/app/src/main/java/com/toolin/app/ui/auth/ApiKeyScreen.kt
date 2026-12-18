package com.toolin.app.ui.auth

import android.view.Window
import android.view.WindowManager
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.toolin.app.data.api.ApiKeyValidation
import com.toolin.app.data.api.KeyCheck
import com.toolin.app.data.repo.allVisibleAscii
import com.toolin.app.data.ws.BridgeCredential
import com.toolin.app.data.ws.WorkspaceLink
import com.toolin.app.security.keystore.ApiKeyStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun ApiKeyScreen(store: ApiKeyStore, window: Window, credential: BridgeCredential?, link: WorkspaceLink?, onBack: () -> Unit) {
    var key by remember { mutableStateOf("") }
    var show by remember { mutableStateOf(false) }
    var saved by remember { mutableStateOf(store.hasKey()) }
    var status by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var confirmClear by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val revealingKey = show && key.isNotEmpty()
    DisposableEffect(window, revealingKey) {
        if (revealingKey) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        onDispose { if (revealingKey) window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
    }

    suspend fun checkKey(value: String): KeyCheck = if (credential != null && link?.apiKeyCheck == true && link.apiProvider != null) {
        ApiKeyValidation.checkViaBridge(credential, link.id, value)
    } else KeyCheck.NotConnected

    fun update(action: suspend () -> String) {
        busy = true
        status = "正在处理…"
        scope.launch {
            try {
                status = withContext(Dispatchers.IO) {
                    try { action() } catch (_: Exception) { "读取或写入设备密钥库失败，请重试。" }
                }
                saved = store.hasKey()
            } finally {
                busy = false
            }
        }
    }

    fun submit(validate: Boolean) {
        val value = key.trim()
        if (!value.allVisibleAscii(1024)) {
            status = "请输入有效格式的 API Key。"
            return
        }
        key = ""
        show = false
        update {
            val check = if (validate) checkKey(value) else null
            if (check == KeyCheck.Invalid) {
                "验证未通过，未替换已保存的密钥。"
            } else if (!store.save(value)) {
                "保存失败，请重试。"
            } else {
                when (check) {
                    KeyCheck.Valid -> "校验有效，已加密保存。"
                    KeyCheck.AccessLimited -> "已加密保存；此密钥没有模型列表读取权限。"
                    KeyCheck.NotConnected -> "已加密保存；连接新版电脑端后再校验。"
                    KeyCheck.NetworkUnavailable -> "已加密保存；网络校验未完成。请连接电脑后重新校验，使用电脑网络。"
                    KeyCheck.RateLimited -> "已加密保存；API 请求频率受限，请稍后校验。"
                    else -> "已加密保存，尚未校验。"
                }
            }
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("Codex API Key", style = MaterialTheme.typography.headlineSmall)
        Text("密钥以 Android Keystore 加密保存在本机。配对后使用电脑当前配置的 API 服务校验和发送消息。")
        link?.apiProvider?.let { Text("当前 API 服务：$it") }
        OutlinedTextField(
            value = key,
            onValueChange = { key = it.take(1100) },
            enabled = !busy,
            modifier = Modifier.fillMaxWidth(),
            label = { Text("API Key") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
            visualTransformation = if (show) VisualTransformation.None else PasswordVisualTransformation(),
            trailingIcon = { TextButton(onClick = { show = !show }, enabled = !busy) { Text(if (show) "隐藏" else "显示") } },
        )
        if (key.isNotEmpty()) TextButton(onClick = { key = "" }, enabled = !busy) { Text("清空输入") }
        Button(onClick = { submit(true) }, enabled = !busy && key.isNotBlank(), modifier = Modifier.fillMaxWidth()) {
            Text("校验并保存")
        }
        OutlinedButton(onClick = { submit(false) }, enabled = !busy && key.isNotBlank(), modifier = Modifier.fillMaxWidth()) {
            Text("仅保存，稍后校验")
        }
        if (saved) {
            TextButton(enabled = !busy, onClick = {
                update {
                    val value = store.read()
                    if (value == null) "密钥已不可读，请重新录入。" else when (checkKey(value)) {
                        KeyCheck.Valid -> "已保存密钥校验有效。"
                        KeyCheck.Invalid -> "已保存密钥校验未通过。"
                        KeyCheck.AccessLimited -> "此密钥没有模型列表读取权限。"
                        KeyCheck.NotConnected -> "请先连接新版电脑端，再校验已保存的密钥。"
                        KeyCheck.NetworkUnavailable -> "校验暂未完成；请检查电脑代理或当前 API 服务状态。"
                        KeyCheck.RateLimited -> "API 请求频率受限，请稍后重试。"
                    }
                }
            }) { Text("重新校验已保存的密钥") }
            TextButton(enabled = !busy, onClick = { confirmClear = true }) { Text("清除已保存的密钥") }
        }
        if (status.isNotEmpty()) Text(status, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (saved) OutlinedButton(onClick = onBack, enabled = !busy) { Text("返回 Toolin") }
    }

    if (confirmClear) AlertDialog(
        onDismissRequest = { confirmClear = false },
        title = { Text("清除 API Key？") },
        text = { Text("只清除本机保存的密钥，不会修改 OpenAI 账户。") },
        confirmButton = {
            TextButton(onClick = {
                confirmClear = false
                update { if (store.clear()) "已清除本机密钥。" else "清除失败，请重试。" }
            }) { Text("清除") }
        },
        dismissButton = { TextButton(onClick = { confirmClear = false }) { Text("取消") } },
    )
}
