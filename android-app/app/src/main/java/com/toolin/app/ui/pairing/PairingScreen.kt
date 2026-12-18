package com.toolin.app.ui.pairing

import android.content.Context
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.google.zxing.BinaryBitmap
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import com.toolin.app.data.repo.Channel
import com.toolin.app.data.repo.DeviceDraft
import com.toolin.app.data.repo.PairingCode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun PairingScreen(
    channel: Channel, existing: DeviceDraft?, busy: Boolean,
    save: (DeviceDraft) -> Unit, connect: (PairingCode.Available) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var input by remember { mutableStateOf("") }
    var address by remember(channel, existing) { mutableStateOf(existing?.address(channel).orEmpty()) }
    var manual by remember { mutableStateOf(false) }
    var scanning by remember { mutableStateOf(false) }
    var parsed by remember { mutableStateOf<PairingCode.Available?>(null) }
    var status by remember { mutableStateOf("") }

    fun inspect(text: String) {
        parsed = null
        when (val code = PairingCode.parse(text, System.currentTimeMillis())) {
            PairingCode.Invalid -> status = "配对码格式有误，请使用电脑端生成的完整配对码。"
            PairingCode.Expired -> status = "配对码已过期，请在电脑端重新生成。"
            is PairingCode.Available -> {
                parsed = code
                input = ""
                status = if (code.offer != null) "已读取带证书指纹的配对码。" else "此配对码只可导入地址，尚未验证电脑。"
            }
        }
    }

    val pickQr = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri != null) {
            scanning = true
            scope.launch {
                try {
                    val code = withContext(Dispatchers.IO) { readQr(context, uri) }
                    if (code == null) {
                        parsed = null
                        status = "这张图片未识别到配对二维码。"
                    } else inspect(code)
                } finally {
                    scanning = false
                }
            }
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("用电脑端生成的完整配对码验证并绑定设备。手动填写地址只会保存连接信息。")
        FilterChip(selected = manual, onClick = { manual = !manual; status = "" }, label = { Text("手动填写地址") })
        if (manual) {
            OutlinedTextField(
                value = address, onValueChange = { address = it.take(64) }, singleLine = true,
                modifier = Modifier.fillMaxWidth(), label = { Text("${channel.label} IP:端口") },
            )
            Button(enabled = !busy, modifier = Modifier.fillMaxWidth(), onClick = {
                val endpoint = channel.endpoint(address)
                if (endpoint == null) status = "请填写有效的${channel.label}地址和端口。" else {
                    val draft = existing ?: DeviceDraft("电脑", null, null)
                    save(if (channel == Channel.Lan) draft.copy(lan = endpoint) else draft.copy(tailscale = endpoint))
                }
            }) { Text("保存连接信息") }
        } else {
            OutlinedButton(onClick = { pickQr.launch("image/*") }, enabled = !scanning, modifier = Modifier.fillMaxWidth()) {
                Text(if (scanning) "正在识别…" else "从图片读取二维码")
            }
            OutlinedTextField(
                value = input, onValueChange = { input = it.take(8192); parsed = null },
                modifier = Modifier.fillMaxWidth(), label = { Text("粘贴完整配对码") },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                visualTransformation = PasswordVisualTransformation(),
            )
            OutlinedButton(onClick = { inspect(input) }, enabled = input.isNotBlank() && !scanning) { Text("读取配对码") }
            parsed?.let { code ->
                Text(code.draft.name)
                code.draft.lan?.let { Text("局域网：$it") }
                code.draft.tailscale?.let { Text("Tailscale：$it") }
                Button(enabled = !busy, modifier = Modifier.fillMaxWidth(), onClick = {
                    if (code.expiresAt <= System.currentTimeMillis()) {
                        parsed = null
                        status = "配对码已过期，请重新生成。"
                    } else if (code.offer != null) connect(code) else save(code.draft)
                }) { Text(if (busy) "正在连接…" else if (code.offer != null) "验证并绑定电脑" else "保存连接信息") }
            }
        }
        if (status.isNotBlank()) Text(status)
    }
}

private fun readQr(context: Context, uri: Uri): String? = try {
    val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri)) { decoder, info, _ ->
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        val scale = minOf(1.0, 1600.0 / maxOf(info.size.width, info.size.height))
        decoder.setTargetSize(maxOf(1, (info.size.width * scale).toInt()), maxOf(1, (info.size.height * scale).toInt()))
    }
    try {
        val pixels = IntArray(bitmap.width * bitmap.height)
        bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        QRCodeReader().decode(BinaryBitmap(HybridBinarizer(RGBLuminanceSource(bitmap.width, bitmap.height, pixels)))).text
    } finally {
        bitmap.recycle()
    }
} catch (_: Exception) {
    null
}
