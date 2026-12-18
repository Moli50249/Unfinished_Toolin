package com.toolin.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.toolin.app.data.repo.Channel
import com.toolin.app.data.repo.DeviceDraft

@Composable
internal fun ScheduledPane(connected: Boolean, retry: () -> Unit, changeChannel: () -> Unit) {
    var results by rememberSaveable { mutableStateOf(false) }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(selected = !results, onClick = { results = false }, label = { Text("任务") })
        FilterChip(selected = results, onClick = { results = true }, label = { Text("结果") })
    }
    Panel {
        if (connected) {
            Text(if (results) "暂无已同步的执行结果" else "定时任务尚未接入", style = MaterialTheme.typography.titleLarge)
            SupportingText("当前可在任务页查看 Codex 会话和消息。")
        } else {
            Text("电脑尚未连接", style = MaterialTheme.typography.titleLarge)
            SupportingText("请检查电脑端 Codex 或 Toolin 插件状态。")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = retry) { Text("重新连接") }
                OutlinedButton(onClick = changeChannel) { Text("切换通道") }
            }
        }
    }
}

@Composable
internal fun DiscoverPane(openKey: () -> Unit, openPair: () -> Unit, openFiles: () -> Unit) {
    var detail by remember { mutableStateOf<Pair<String, String>?>(null) }
    val groups = listOf(
        "资料库" to "连接电脑后查看当前工作区文件。默认只读。",
        "专家" to "连接电脑后使用 Codex 提示模板与角色预设。",
        "技能" to "连接电脑后查看快捷任务与脚本模板。",
        "连接器" to "管理 API Key 和电脑的局域网 / Tailscale 连接信息。",
        "项目" to "连接电脑后查看当前工作区和最近工作区。",
    )
    Panel {
        groups.forEach { item ->
            Surface(onClick = { if (item.first == "资料库") openFiles() else detail = item }, color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.fillMaxWidth()) {
                Row(Modifier.padding(horizontal = 4.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(item.first, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                    Text("›", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
    detail?.let { (title, text) ->
        AlertDialog(
            onDismissRequest = { detail = null },
            title = { Text(title) },
            text = {
                Column {
                    Text(text)
                    if (title == "连接器") {
                        TextButton(onClick = { detail = null; openKey() }) { Text("API Key 管理") }
                        TextButton(onClick = { detail = null; openPair() }) { Text("添加电脑地址") }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { detail = null }) { Text("关闭") } },
        )
    }
}

@Composable
internal fun ProfilePane(
    hasKey: Boolean,
    draft: DeviceDraft?,
    connected: Boolean,
    channel: Channel,
    openKey: () -> Unit,
    openPair: () -> Unit,
    changeChannel: () -> Unit,
    clearDraft: () -> Unit,
) {
    var confirm by remember { mutableStateOf(false) }
    Panel {
        Text(if (hasKey) "API Key 已配置" else "API Key 未配置", style = MaterialTheme.typography.titleMedium)
        TextButton(onClick = openKey) { Text("API Key 管理 ›") }
    }
    Panel {
        Text("电脑设备", style = MaterialTheme.typography.titleMedium)
        SupportingText(draft?.let { "${it.name} · ${if (connected) "已连接" else "当前未连接"}" } ?: "尚未保存电脑连接信息")
        draft?.address(channel)?.let { SupportingText(it) }
        TextButton(onClick = openPair) { Text("编辑电脑连接信息 ›") }
        TextButton(onClick = changeChannel) { Text("通道偏好：${channel.label} ›") }
        if (draft != null) TextButton(onClick = { confirm = true }) { Text("移除连接信息") }
    }
    Panel {
        Text("关于 Toolin", style = MaterialTheme.typography.titleMedium)
        SupportingText("Android 调试版。电脑端未连接时只使用本机功能。")
    }
    if (confirm) AlertDialog(
        onDismissRequest = { confirm = false },
        title = { Text("移除电脑连接信息？") },
        text = { Text("仅移除本机保存的名称和地址。") },
        confirmButton = { TextButton(onClick = { confirm = false; clearDraft() }) { Text("移除") } },
        dismissButton = { TextButton(onClick = { confirm = false }) { Text("取消") } },
    )
}

@Composable
internal fun SupportingText(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun Panel(content: @Composable () -> Unit) {
    Surface(Modifier.fillMaxWidth(), RoundedCornerShape(24.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { content() }
    }
}
