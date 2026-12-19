package com.toolin.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.toolin.app.data.repo.Channel
import com.toolin.app.data.ws.CodexMessage
import com.toolin.app.data.ws.CodexSession

@Composable
internal fun StatusMark(connected: Boolean) {
    val color = if (connected) Color(0xFF79C99E) else MaterialTheme.colorScheme.outline
    Box(Modifier.size(7.dp).background(color, CircleShape))
}

@Composable
internal fun CodexComposer(
    value: String, change: (String) -> Unit, connected: Boolean, ready: Boolean, keyConfigured: Boolean,
    sending: Boolean, busy: Boolean, cancelling: Boolean, configureApiKey: () -> Unit,
    send: () -> Unit, stop: () -> Unit,
) {
    Surface(Modifier.fillMaxWidth().padding(bottom = 9.dp), shape = RoundedCornerShape(20.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.padding(horizontal = 11.dp, vertical = 8.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = value, onValueChange = change, modifier = Modifier.weight(1f),
                    minLines = 1, maxLines = 4,
                    placeholder = { Text("发消息给 Codex…") }, shape = RoundedCornerShape(13.dp),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    keyboardActions = KeyboardActions(onSend = { if (value.isNotBlank() && !busy && !sending) send() }),
                )
                if (busy) OutlinedButton(onClick = stop, enabled = !cancelling) { Text(if (cancelling) "停止中" else "停止") }
                else Button(onClick = send, enabled = !sending && value.isNotBlank()) { Text(if (sending) "发送中" else "发送") }
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(when {
                    !connected -> "电脑未连接，仍可编辑草稿。"
                    !keyConfigured -> "配置 API Key 后发送；草稿会保留。"
                    !ready -> "更新电脑端插件后发送；草稿会保留。"
                    else -> "由电脑端 Codex 处理"
                }, Modifier.weight(1f).padding(top = 5.dp, start = 3.dp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.labelSmall)
                if (!keyConfigured) TextButton(onClick = configureApiKey) { Text("设置 API Key") }
            }
        }
    }
}

@Composable
internal fun ConnectionNotice(channel: Channel, changeChannel: () -> Unit, retry: () -> Unit) {
    Surface(shape = RoundedCornerShape(16.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
            Text("电脑尚未连接", color = MaterialTheme.colorScheme.tertiary, style = MaterialTheme.typography.titleMedium)
            SupportingText("当前通道：${channel.label}。确认电脑端 Codex 正在运行。")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = retry) { Text("重试") }
                OutlinedButton(onClick = changeChannel) { Text("切换通道") }
            }
        }
    }
}

@Composable
internal fun ConversationPane(
    session: CodexSession?, rows: List<CodexMessage>, canRead: Boolean, connected: Boolean,
    listLoaded: Boolean, listFailed: Boolean, loaded: Boolean, failed: Boolean,
    hasOlder: Boolean, loadingOlder: Boolean, refresh: () -> Unit, loadOlder: () -> Unit,
    newChat: Boolean, phoneStatus: String?, phoneProgress: String?,
    openDrawer: () -> Unit, modifier: Modifier = Modifier,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (session == null && rows.isEmpty()) {
            val (title, note) = when {
                !connected -> "Codex 消息" to "连接电脑后，当前工作区的会话和消息会显示在这里。"
                phoneStatus == "queued" -> "正在建立手机会话" to "手机消息已送达 Bridge，等待电脑端 Codex 接收。"
                phoneStatus == "failed" -> "电脑端没有完成这条消息" to "检查电脑端 Codex 状态后，可再次发送。"
                newChat -> "手机新会话" to "输入一条消息，由当前工作区的 Codex 在电脑端回复。"
                !canRead -> "Codex 会话尚未开放" to "当前电脑端只提供文件访问。更新电脑端 Toolin 后再刷新。"
                listFailed -> "会话读取失败" to "电脑已连接，但暂未从 Codex 取到会话。"
                !listLoaded -> "正在读取 Codex 会话" to "读取当前工作区的最近会话…"
                else -> "当前工作区暂无会话" to "在电脑端这个工作区打开或创建会话后，这里会同步。"
            }
            EmptyConversation(title, note, if (connected && listFailed) refresh else null)
            return
        }
        if (session != null) Row(Modifier.fillMaxWidth().padding(start = 2.dp, end = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(session.title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
                SupportingText(if (session.phoneOwned) "手机会话 · 电脑端处理" else "桌面会话 · 消息同步")
            }
            TextButton(onClick = openDrawer) { Text("会话") }
            TextButton(onClick = refresh) { Text("刷新") }
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = .2f))
        if (rows.isEmpty()) {
            val (title, note) = when {
                phoneStatus in setOf("queued", "running") -> "Codex 正在处理" to "回复会显示在这条手机会话里。"
                failed -> "消息读取失败" to "会话已找到，暂时没有取到消息。"
                !loaded -> "正在同步消息" to "读取这条 Codex 会话…"
                else -> "还没有可显示的消息" to "只显示你和 Codex 的对话，不显示后台工具和推理记录。"
            }
            EmptyConversation(title, note, if (failed) refresh else null)
            if (hasOlder) TextButton(onClick = loadOlder, enabled = !loadingOlder) { Text("加载更早消息") }
            return
        }
        if (failed || !connected) SupportingText("正在尝试重新同步，以下是已读取的消息。")
        key(session?.id ?: "pending") {
            val scroll = rememberLazyListState()
            LaunchedEffect(rows.lastOrNull()?.id) {
                if (scroll.firstVisibleItemIndex <= 1) scroll.scrollToItem(0)
            }
            LazyColumn(
                Modifier.fillMaxSize(), state = scroll, reverseLayout = true,
                contentPadding = PaddingValues(top = 8.dp, bottom = 12.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                when (phoneStatus) {
                    "queued", "running" -> item { SupportingText(phoneProgressLabel(phoneProgress, phoneStatus)) }
                    "failed" -> item { SupportingText("这一轮没有完成，可以继续发送。") }
                    "cancelled" -> item { SupportingText("已停止这一轮。") }
                }
                items(rows.asReversed(), key = { it.id }) { item -> MessageBubble(item) }
                if (hasOlder) item {
                    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                        TextButton(onClick = loadOlder, enabled = !loadingOlder) { Text(if (loadingOlder) "正在读取…" else "加载更早消息") }
                    }
                }
            }
        }
    }
}

private fun phoneProgressLabel(progress: String?, status: String?): String = when (progress) {
    "starting" -> "正在连接电脑端 Codex…"
    "thinking" -> "Codex 正在思考…"
    "running_command" -> "电脑端正在执行命令…"
    "changing_files" -> "电脑端正在处理文件…"
    "running_tool" -> "电脑端正在调用工具…"
    "replying" -> "Codex 正在回复…"
    else -> if (status == "queued") "等待电脑端接收…" else "Codex 正在回复…"
}

@Composable
private fun EmptyConversation(title: String, note: String, retry: (() -> Unit)?) {
    Column(Modifier.fillMaxWidth().padding(top = 32.dp, start = 10.dp, end = 10.dp), verticalArrangement = Arrangement.spacedBy(9.dp)) {
        Text(title, style = MaterialTheme.typography.titleLarge)
        SupportingText(note)
        if (retry != null) TextButton(onClick = retry) { Text("重试读取") }
    }
}

@Composable
private fun MessageBubble(item: CodexMessage) {
    Column(Modifier.fillMaxWidth(), horizontalAlignment = if (item.fromUser) Alignment.End else Alignment.Start) {
        Text(if (item.fromUser) "你" else "Codex", Modifier.padding(horizontal = 5.dp, vertical = 4.dp),
            color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelMedium)
        Surface(
            modifier = Modifier.fillMaxWidth(if (item.fromUser) .86f else .98f).widthIn(max = 610.dp),
            shape = RoundedCornerShape(14.dp),
            color = if (item.fromUser) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainer,
        ) {
            Column(Modifier.padding(13.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
                SelectionContainer {
                    if (item.fromUser) Text(item.text, style = MaterialTheme.typography.bodyLarge)
                    else MessageMarkdown(item.text)
                }
                if (item.truncated) SupportingText("长消息仅显示开头。")
            }
        }
    }
}
