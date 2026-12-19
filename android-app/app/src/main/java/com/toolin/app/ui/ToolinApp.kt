package com.toolin.app.ui

import android.view.Window
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.toolin.app.data.repo.Channel
import com.toolin.app.data.repo.ConnectionSettings
import com.toolin.app.data.repo.DeviceDraft
import com.toolin.app.data.ws.BridgeClient
import com.toolin.app.data.ws.BridgeCredential
import com.toolin.app.data.ws.PairResult
import com.toolin.app.data.ws.CodexHistory
import com.toolin.app.data.ws.CodexMessage
import com.toolin.app.data.ws.ConversationHistory
import com.toolin.app.data.ws.CodexSession
import com.toolin.app.data.ws.PhoneRun
import com.toolin.app.data.ws.WorkspaceLink
import com.toolin.app.data.ws.queryBridge
import com.toolin.app.security.keystore.ApiKeyStore
import com.toolin.app.ui.auth.ApiKeyScreen
import com.toolin.app.ui.pairing.PairingScreen
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.util.UUID

internal enum class ToolinTab(val title: String, val glyph: String) {
    Tasks("任务", "▤"), Scheduled("定时任务", "◷"), Discover("发现", "◇"), Profile("我的", "◉"),
}

private enum class Screen(val title: String) {
    Welcome("登录 Toolin"), Main("Toolin"), Key("API Key 管理"), Pair("电脑设备"), Files("资料库 · 只读"),
}

private data class DraftSend(val id: String, val key: String, val text: String, val session: String?)

@Composable
internal fun ToolinApp(window: Window) {
    val context = LocalContext.current.applicationContext
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val store = remember(context) { ApiKeyStore(context) }
    val bridgeStore = remember(context) { ApiKeyStore(context, bridge = true) }
    val settings = remember(context) { ConnectionSettings(context) }
    val imeVisible = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    var hasKey by remember { mutableStateOf(store.hasKey()) }
    var draft by remember { mutableStateOf(settings.readDraft()) }
    var channel by remember { mutableStateOf(settings.channel()) }
    var tab by rememberSaveable { mutableStateOf(ToolinTab.Tasks) }
    var screen by rememberSaveable { mutableStateOf(if (hasKey || draft != null) Screen.Main else Screen.Welcome) }
    var previous by rememberSaveable { mutableStateOf(Screen.Welcome) }
    var channels by remember { mutableStateOf(false) }
    var channelSaving by remember { mutableStateOf(false) }
    var draftSaving by remember { mutableStateOf(false) }
    var credential by remember { mutableStateOf<BridgeCredential?>(null) }
    var retryCount by remember { mutableStateOf(0) }
    val scope = rememberCoroutineScope()
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val messages = remember { SnackbarHostState() }
    fun open(next: Screen) { previous = screen; screen = next }
    fun goBack() {
        hasKey = store.hasKey()
        screen = if (previous == Screen.Welcome && (hasKey || draft != null)) Screen.Main else previous
    }
    fun message(value: String) { scope.launch { messages.showSnackbar(value) } }
    val onRetry: () -> Unit = { if (credential != null) retryCount++ else message("请先导入配对码并绑定电脑。") }

    LaunchedEffect(bridgeStore) {
        credential = withContext(Dispatchers.IO) { runCatching { bridgeStore.read()?.let { BridgeCredential.decode(it) } }.getOrNull() }
    }
    val active = credential?.takeIf { it.endpoint == draft?.address(channel) }
    var link by remember(active) { mutableStateOf<WorkspaceLink?>(null) }
    var reachable by remember(active) { mutableStateOf(false) }
    val workspace = link?.id
    val connected = reachable && link != null
    val canReadCodex = link?.codexHistory == true
    val canComposeCodex = link?.let { it.codexCompose && it.apiProvider != null } == true
    var sessions by remember(active, workspace) { mutableStateOf<List<CodexSession>?>(null) }
    var sessionError by remember(active, workspace) { mutableStateOf(false) }
    var selectedId by remember(active, workspace) { mutableStateOf<String?>(null) }
    var newChat by remember(active, workspace) { mutableStateOf(false) }
    var run by remember(active) { mutableStateOf<PhoneRun?>(null) }
    var runPrompt by remember(active) { mutableStateOf("") }
    var followRun by remember(active) { mutableStateOf(false) }
    var sending by remember(active) { mutableStateOf(false) }
    var cancelling by remember(active) { mutableStateOf(false) }
    var pending by remember(active) { mutableStateOf<DraftSend?>(null) }
    var inFlightDraft by remember(active) { mutableStateOf<DraftSend?>(null) }
    val drafts = remember(active) { mutableStateMapOf<String, String>() }
    val rows = sessions.orEmpty()
    val currentPhoneSession = run?.session
    val visibleSessions = if (currentPhoneSession != null && rows.none { it.id == currentPhoneSession }) {
        listOf(CodexSession(currentPhoneSession, "手机会话", if (run?.active == true) "running" else "idle", true)) + rows
    } else rows
    val selected = if (newChat) null else visibleSessions.firstOrNull { it.id == selectedId } ?: visibleSessions.firstOrNull()
    val draftKey = selected?.id ?: "new"
    var history by remember(active, workspace, selected?.id) { mutableStateOf(ConversationHistory()) }
    var historyError by remember(active, workspace, selected?.id) { mutableStateOf(false) }
    var loadingOlder by remember(active, workspace, selected?.id) { mutableStateOf(false) }
    val next = history.next
    val persisted = history.messages
    val displayedRun = run?.takeIf { (it.session != null && it.session == selected?.id) || (it.session == null && newChat && followRun) }
    val visible = if (displayedRun != null) {
        val latestUser = persisted.lastOrNull(CodexMessage::fromUser)?.text
        val sent = if (runPrompt.isNotBlank() && latestUser != runPrompt) listOf(CodexMessage("phone-${displayedRun.id}", true, runPrompt, false)) else emptyList()
        persisted + sent + displayedRun.replies.filter { reply -> persisted.none { !it.fromUser && it.text == reply.text } }
    } else persisted

    fun receiveRun(result: PhoneRun) {
        val previousRun = run
        run = result
        if (followRun && result.session != null) {
            newChat = false
            selectedId = result.session
        }
        if (!result.active && (previousRun?.id != result.id || previousRun.active)) {
            retryCount++
            if (result.status == "failed" || result.status == "cancelled") {
                inFlightDraft?.let { sent ->
                    val key = result.session ?: sent.key
                    if (drafts[key].isNullOrBlank()) drafts[key] = sent.text
                }
            }
            inFlightDraft = null
            if (result.status == "failed") {
                val reason = when (result.failure) {
                    "api_auth" -> "API 服务未接受手机保存的 Key，请检查服务与密钥是否匹配。"
                    "api_access" -> "API 服务拒绝了该请求，请检查项目或模型权限。"
                    "api_quota" -> "API 服务触发限流或额度限制。"
                    "api_model" -> "API 服务不支持当前配置的模型。"
                    "network" -> "电脑无法连接当前 API 服务，请检查代理或服务状态。"
                    "session_unavailable" -> "电脑端暂时无法恢复这个会话，可先用手机新会话测试。"
                    "timeout" -> "电脑端执行超时。"
                    else -> "电脑端 Codex 执行失败，请检查 Key 校验结果，或用手机新会话测试。"
                }
                message("$reason 原文已放回输入框。")
            }
        }
    }
    LaunchedEffect(active, workspace, run?.id, lifecycle) {
        val id = run?.id
        if (active != null && workspace != null && id != null) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (run?.id == id && run?.active == true) {
                val status = CodexHistory.runStatus(active, workspace, id)
                if (status != null) receiveRun(status)
                delay(1_300)
            }
        }
    }
    fun send(draft: DraftSend) {
        if (active == null || workspace == null || !connected || !canComposeCodex || sending || run?.active == true) return
        pending = draft
        sending = true
        scope.launch {
            try {
                val apiKey = withContext(Dispatchers.IO) { runCatching { store.read() }.getOrNull() }
                if (apiKey.isNullOrBlank()) {
                    message("先在“我的 → API Key 管理”保存 API Key；消息草稿已保留。")
                    return@launch
                }
                val result = CodexHistory.send(active, workspace, draft.id, draft.text, draft.session, apiKey)
                if (result == null) message("电脑端未确认接收，草稿已保留。")
                else {
                    if (drafts[draft.key]?.trim() == draft.text) drafts.remove(draft.key)
                    pending = null
                    inFlightDraft = draft
                    runPrompt = draft.text
                    followRun = true
                    receiveRun(result)
                }
            } finally { sending = false }
        }
    }
    fun prepareSend() {
        val text = drafts[draftKey].orEmpty().trim()
        if (text.isEmpty()) return
        if (!connected) { message("请先连接电脑，再发送消息。草稿已保留。"); return }
        if (!canComposeCodex) {
            message("电脑已连接，但电脑端插件尚未开放消息发送。更新 Windows 插件后重试；草稿已保留。")
            return
        }
        if (text.toByteArray().size > 8_000) { message("这条消息较长，请拆成几条发送。"); return }
        val session = selected?.id
        val previous = pending
        val draft = if (previous?.key == draftKey && previous.text == text && previous.session == session) previous
        else DraftSend(UUID.randomUUID().toString(), draftKey, text, session)
        send(draft)
    }
    LaunchedEffect(active, retryCount, lifecycle) {
        if (active != null) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                val result = queryBridge(active, "device.status", JSONObject(), "device.status")?.let { WorkspaceLink.parse(it) }
                reachable = result != null
                if (result != null) link = result
                delay(15_000)
            }
        }
    }
    LaunchedEffect(active, link, screen, retryCount, lifecycle) {
        if (canReadCodex && workspace != null && active != null && screen == Screen.Main) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                val result = CodexHistory.sessions(active, workspace)
                sessionError = result == null
                if (result != null) sessions = result
                delay(10_000)
            }
        }
    }
    val canWatchHistory = link?.historyStream == true
    LaunchedEffect(active, workspace, selected?.id, canWatchHistory, screen, tab, retryCount, lifecycle) {
        if (active != null && workspace != null && selected != null && screen == Screen.Main && tab == ToolinTab.Tasks) {
            lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                var retryDelay = 1_000L
                while (true) {
                    if (canWatchHistory) {
                        CodexHistory.watch(active, workspace, selected.id).collect { page ->
                            history = history.update(page)
                            historyError = false
                            retryDelay = 1_000L
                        }
                        historyError = true
                        delay(retryDelay)
                        retryDelay = (retryDelay * 2).coerceAtMost(10_000)
                    } else {
                        val result = CodexHistory.messages(active, workspace, selected.id)
                        historyError = result == null
                        if (result != null) history = history.update(result)
                        delay(5_000)
                    }
                }
            }
        }
    }
    fun loadOlder() {
        if (active == null || workspace == null || selected == null || next == null || loadingOlder) return
        loadingOlder = true
        scope.launch {
            try {
                val result = CodexHistory.messages(active, workspace, selected.id, next)
                if (result == null) message("暂未读到更早的消息，请重试。")
                else history = history.prepend(next, result)
            } finally { loadingOlder = false }
        }
    }

    DisposableEffect(store) {
        val subscription = store.observePresence { hasKey = it }
        onDispose { subscription.close() }
    }
    val sensitive = screen == Screen.Key || screen == Screen.Pair
    BackHandler(enabled = sensitive) { if (!draftSaving) goBack() }

    if (channels) AlertDialog(
        onDismissRequest = { if (!channelSaving) channels = false },
        title = { Text("局域网 / Tailscale 通道") },
        text = { Text("当前偏好：${channel.label}。这只会更改本机保存的连接偏好。") },
        dismissButton = { TextButton(enabled = !channelSaving, onClick = { channels = false }) { Text("取消") } },
        confirmButton = {
            TextButton(enabled = !channelSaving, onClick = {
                val selected = if (channel == Channel.Lan) Channel.Tailscale else Channel.Lan
                channelSaving = true
                scope.launch {
                    val ok = withContext(Dispatchers.IO) { settings.setChannel(selected) }
                    channelSaving = false
                    if (ok) { channel = selected; channels = false } else message("保存通道失败，请重试。")
                }
            }) { Text(if (channel == Channel.Lan) "切换到 Tailscale" else "切换到局域网") }
        },
    )

    if (screen == Screen.Files) {
        Surface(Modifier.fillMaxSize()) {
            WorkspaceFiles(active, workspace, ::goBack, Modifier.safeDrawingPadding())
        }
        return
    }

    if (screen != Screen.Main) {
        Surface(Modifier.fillMaxSize()) {
            Box(Modifier.safeDrawingPadding()) {
                Column(
                    modifier = Modifier.align(Alignment.TopCenter).widthIn(max = 560.dp).fillMaxSize()
                        .verticalScroll(rememberScrollState()).padding(24.dp),
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    if (sensitive) TextButton(onClick = ::goBack, enabled = !draftSaving) { Text("‹ 返回") }
                    Text(screen.title, style = MaterialTheme.typography.headlineLarge)
                    when (screen) {
                        Screen.Welcome -> {
                            SupportingText("用手机查看和协同电脑端 Codex。API Key 只在本机加密保存。")
                            Button(modifier = Modifier.fillMaxWidth(), onClick = { open(Screen.Key) }) { Text("使用 Codex API Key 登录") }
                            OutlinedButton(modifier = Modifier.fillMaxWidth(), onClick = { open(Screen.Pair) }) { Text("通过电脑端配对码绑定") }
                            TextButton(onClick = { screen = Screen.Main }) { Text("先离线查看") }
                        }
                        Screen.Key -> ApiKeyScreen(store, window, active, link, ::goBack)
                        Screen.Pair -> {
                            TextButton(enabled = !draftSaving, onClick = { channels = true }) { Text("当前通道：${channel.label} ›") }
                            PairingScreen(channel, draft, draftSaving, save = { profile ->
                                if (!draftSaving) {
                                    draftSaving = true
                                    scope.launch {
                                        val ok = withContext(Dispatchers.IO) { settings.save(profile) }
                                        draftSaving = false
                                        if (ok) {
                                            draft = profile
                                            screen = Screen.Main
                                            message("已保存连接信息；尚未绑定电脑。")
                                        } else message("保存连接信息失败，请重试。")
                                    }
                                }
                            }, connect = { code ->
                                if (!draftSaving) {
                                    draftSaving = true
                                    scope.launch {
                                        try {
                                            val result = withContext(Dispatchers.IO) { BridgeClient.pair(code, channel) }
                                            if (result is PairResult.Failed) {
                                                message(result.reason)
                                            } else {
                                                val paired = (result as PairResult.Success).credential
                                                val selected = Channel.entries.first { code.draft.address(it) == paired.endpoint }
                                                val ok = withContext(Dispatchers.IO) {
                                                    settings.save(code.draft) && settings.setChannel(selected) && bridgeStore.save(paired.encode())
                                                }
                                                if (ok) {
                                                    draft = code.draft
                                                    channel = selected
                                                    credential = paired
                                                    screen = Screen.Main
                                                    message("已验证并绑定电脑。")
                                                } else message("电脑已验证，但本机保存失败。请重新生成配对码。")
                                            }
                                        } catch (e: CancellationException) { throw e }
                                        catch (_: Exception) { message("配对失败，请检查电脑端 Bridge 并重试。") }
                                        finally { draftSaving = false }
                                    }
                                }
                            })
                        }
                        Screen.Files -> Unit
                        Screen.Main -> Unit
                    }
                }
                SnackbarHost(messages, Modifier.align(Alignment.BottomCenter))
            }
        }
        return
    }

    ModalNavigationDrawer(
        modifier = Modifier.imePadding(),
        drawerState = drawer,
        drawerContent = {
            ModalDrawerSheet(modifier = Modifier.fillMaxWidth(0.82f).widthIn(max = 360.dp)) {
                Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Toolin", style = MaterialTheme.typography.headlineSmall)
                    TextButton(onClick = { scope.launch { drawer.close(); open(Screen.Pair) } }) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            StatusMark(connected)
                            Text("${draft?.name ?: "电脑设备"} ›", maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                    HorizontalDivider()
                    if (!connected) Text("电脑尚未连接", color = MaterialTheme.colorScheme.tertiary)
                    if (canComposeCodex) OutlinedButton(
                        onClick = { followRun = false; newChat = true; selectedId = null; tab = ToolinTab.Tasks; scope.launch { drawer.close() } },
                        modifier = Modifier.fillMaxWidth(),
                    ) { Text("＋ 手机新会话") }
                    Text("最近会话", style = MaterialTheme.typography.titleMedium)
                    when {
                        !connected -> SupportingText("连接后显示当前工作区的会话。")
                        !canReadCodex -> SupportingText("当前电脑端还未开放会话读取。")
                        sessionError && sessions.isNullOrEmpty() -> SupportingText("暂未读取到 Codex 会话。")
                        sessions == null -> SupportingText("正在读取…")
                        sessions.isNullOrEmpty() -> SupportingText("当前工作区没有会话。")
                    }
                    LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        items(visibleSessions, key = { it.id }) { item ->
                            Surface(
                                onClick = { followRun = false; newChat = false; selectedId = item.id; tab = ToolinTab.Tasks; scope.launch { drawer.close() } },
                                modifier = Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.medium,
                                color = if (item.id == selected?.id) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainer,
                            ) {
                                Text(item.title, Modifier.padding(horizontal = 12.dp, vertical = 11.dp),
                                    maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                            }
                        }
                    }
                }
            }
        },
    ) {
        Scaffold(
            snackbarHost = { SnackbarHost(messages) },
            bottomBar = {
                if (!imeVisible) {
                NavigationBar {
                    ToolinTab.entries.forEach { item ->
                        NavigationBarItem(
                            selected = tab == item,
                            onClick = { tab = item },
                            icon = { Text(item.glyph, Modifier.clearAndSetSemantics {}, style = MaterialTheme.typography.titleLarge) },
                            label = { Text(item.title, maxLines = 1) },
                        )
                    }
                }
                }
            },
        ) { padding ->
            Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.TopCenter) {
                Column(
                    Modifier.widthIn(max = 680.dp).fillMaxSize().padding(horizontal = 16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        if (tab == ToolinTab.Tasks) {
                            IconButton(onClick = { scope.launch { drawer.open() } }, modifier = Modifier.semantics {
                                contentDescription = "打开会话侧边栏"
                            }) { MenuMark() }
                        }
                        Text(if (tab == ToolinTab.Tasks) "Toolin" else tab.title, style = MaterialTheme.typography.headlineSmall, modifier = Modifier.weight(1f))
                        if (tab == ToolinTab.Tasks || tab == ToolinTab.Scheduled) {
                            TextButton(onClick = { open(Screen.Pair) }) {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                                    StatusMark(connected)
                                    Text("${draft?.name?.take(18) ?: "电脑设备"} ›", maxLines = 1)
                                }
                            }
                        }
                    }
                    if (tab == ToolinTab.Tasks) {
                        if (!connected && workspace == null) ConnectionNotice(channel, { channels = true }, onRetry)
                        ConversationPane(selected, visible, canReadCodex, connected, sessions != null, sessionError,
                            history.newest != null, historyError, next != null, loadingOlder, onRetry, ::loadOlder,
                            newChat = newChat, phoneStatus = displayedRun?.status ?: run?.takeIf { it.active && followRun }?.status,
                            phoneProgress = displayedRun?.progress ?: run?.takeIf { it.active && followRun }?.progress,
                            openDrawer = { scope.launch { drawer.open() } }, modifier = Modifier.weight(1f))
                        CodexComposer(
                            value = drafts[draftKey].orEmpty(), change = { drafts[draftKey] = it.take(8_000) },
                            connected = connected, ready = canComposeCodex && hasKey, keyConfigured = hasKey,
                            sending = sending, busy = run?.active == true, cancelling = cancelling,
                            configureApiKey = { open(Screen.Key) },
                            send = ::prepareSend,
                            stop = {
                                val id = run?.id
                                if (active != null && workspace != null && id != null) {
                                    cancelling = true
                                    scope.launch {
                                        try {
                                            val result = CodexHistory.runStatus(active, workspace, id, cancel = true)
                                            if (result != null) receiveRun(result) else message("电脑端暂未确认停止。")
                                        } finally { cancelling = false }
                                    }
                                }
                            },
                        )
                    } else Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        when (tab) {
                        ToolinTab.Tasks -> Unit
                        ToolinTab.Scheduled -> ScheduledPane(connected, onRetry, { channels = true })
                        ToolinTab.Discover -> DiscoverPane({ open(Screen.Key) }, { open(Screen.Pair) }, { open(Screen.Files) })
                        ToolinTab.Profile -> ProfilePane(
                            hasKey = hasKey,
                            draft = draft,
                            connected = connected,
                            channel = channel,
                            openKey = { open(Screen.Key) },
                            openPair = { open(Screen.Pair) },
                            changeChannel = { channels = true },
                            clearDraft = {
                                scope.launch {
                                    if (withContext(Dispatchers.IO) { settings.clear() && bridgeStore.clear() }) {
                                        draft = null
                                        credential = null
                                    }
                                    else message("移除连接信息失败，请重试。")
                                }
                            },
                        )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun MenuMark() {
    val ink = MaterialTheme.colorScheme.onSurface
    Surface(shape = MaterialTheme.shapes.extraLarge, color = MaterialTheme.colorScheme.surfaceContainer) {
        Canvas(Modifier.size(38.dp)) {
            val stroke = 2.dp.toPx()
            drawLine(ink, Offset(size.width * .29f, size.height * .42f), Offset(size.width * .71f, size.height * .42f), stroke, StrokeCap.Round)
            drawLine(ink, Offset(size.width * .29f, size.height * .58f), Offset(size.width * .57f, size.height * .58f), stroke, StrokeCap.Round)
        }
    }
}
