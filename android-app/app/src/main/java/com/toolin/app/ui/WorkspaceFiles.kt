package com.toolin.app.ui

import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.toolin.app.data.ws.BridgeClient
import com.toolin.app.data.ws.BridgeCredential
import com.toolin.app.data.ws.queryBridge
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

private data class FileEntry(val path: String, val directory: Boolean, val size: Long) {
    val name get() = path.substringAfterLast('/')
}

private data class FileDetails(val size: Long, val modified: Long, val content: String?, val note: String?)

@Composable
internal fun WorkspaceFiles(credential: BridgeCredential?, workspace: String?, onBack: () -> Unit, modifier: Modifier = Modifier) {
    var directory by remember(workspace) { mutableStateOf("") }
    var offset by remember(workspace, directory) { mutableStateOf(0) }
    var revision by remember(workspace, directory) { mutableStateOf(0) }
    var page by remember(workspace, directory, offset) { mutableStateOf<JSONObject?>(null) }
    var loading by remember(workspace, directory, offset) { mutableStateOf(false) }
    var file by remember(workspace, directory) { mutableStateOf<FileEntry?>(null) }
    fun navigateBack() {
        if (file != null) file = null
        else if (directory.isNotEmpty()) directory = directory.substringBeforeLast('/', "")
        else onBack()
    }
    BackHandler { navigateBack() }

    LaunchedEffect(credential, workspace, directory, offset, revision) {
        if (credential != null && workspace != null) {
            loading = true
            val req = JSONObject().put("workspace_id", workspace).put("path", directory).put("offset", offset).put("limit", 60)
            page = queryBridge(credential, "file.list.req", req, "file.list.res")
            loading = false
        }
    }

    Box(modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 680.dp).fillMaxSize().padding(horizontal = 16.dp)) {
            Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = ::navigateBack) { Text("‹ 返回") }
                Text(if (file == null) "资料库" else "文件预览", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                if (file == null && workspace != null) TextButton(onClick = { revision++ }) { Text("刷新") }
            }

            val currentFile = file
            if (credential == null || workspace == null) {
                SupportingText("电脑未连接，连接后显示工作区文件。")
            } else if (currentFile != null) {
                FilePreview(credential, workspace, currentFile)
            } else {
                Breadcrumb(directory) { directory = it }
                HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = .2f))
                val result = page
                if (result == null) {
                    Column(Modifier.padding(12.dp)) {
                        SupportingText(if (loading) "正在读取文件…" else "文件列表读取失败。")
                        if (!loading) TextButton(onClick = { revision++ }) { Text("重试") }
                    }
                } else {
                    val entries = remember(result) { parseEntries(result) }
                    LazyColumn(Modifier.fillMaxWidth().weight(1f), contentPadding = PaddingValues(vertical = 8.dp)) {
                        item {
                            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                                Text("名称", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                Text("只读", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        if (entries.isEmpty()) item { SupportingText("这个目录没有可查看的文件。") }
                        items(entries, key = { it.path }) { entry ->
                            FileRow(entry) { if (entry.directory) directory = entry.path else file = entry }
                        }
                        val next = result.optInt("next_offset", -1)
                        if (offset > 0 || next > offset || result.optBoolean("truncated")) item {
                            Column(Modifier.padding(6.dp)) {
                                Row {
                                    if (offset > 0) TextButton(onClick = { offset = maxOf(0, offset - 60) }) { Text("上一页") }
                                    if (next > offset) TextButton(onClick = { offset = next }) { Text("下一页") }
                                }
                                if (result.optBoolean("truncated")) SupportingText("目录条目较多，仅显示本次扫描范围内的文件。")
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun parseEntries(page: JSONObject): List<FileEntry> {
    val rows = page.optJSONArray("entries") ?: return emptyList()
    return (0 until rows.length()).mapNotNull { index ->
        val row = rows.optJSONObject(index) ?: return@mapNotNull null
        val path = row.optString("path").takeIf { it.isNotEmpty() } ?: return@mapNotNull null
        FileEntry(path, row.optBoolean("is_dir"), row.optLong("size", -1))
    }.distinctBy(FileEntry::path).sortedWith(compareBy<FileEntry> { !it.directory }.thenBy { it.name.lowercase() })
}

@Composable
private fun Breadcrumb(directory: String, navigate: (String) -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
        TextButton(onClick = { navigate("") }) { Text("工作区") }
        if (directory.isNotEmpty()) {
            val parts = directory.split('/')
            parts.forEachIndexed { index, part ->
                SupportingText("／")
                TextButton(onClick = { navigate(parts.take(index + 1).joinToString("/")) }) { Text(part) }
            }
        }
    }
}

@Composable
private fun FileRow(entry: FileEntry, onClick: () -> Unit) {
    val context = LocalContext.current
    val info = when {
        entry.directory -> "文件夹"
        entry.size >= 0 -> Formatter.formatShortFileSize(context, entry.size)
        else -> "文件"
    }
    Surface(onClick = onClick, modifier = Modifier.fillMaxWidth(), shape = RoundedCornerShape(10.dp)) {
        Row(Modifier.heightIn(min = 56.dp).padding(horizontal = 10.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(11.dp), verticalAlignment = Alignment.CenterVertically) {
            FileMark(entry.directory)
            Text(entry.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(info, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelMedium)
            Text("›", color = MaterialTheme.colorScheme.outline)
        }
    }
}

@Composable
private fun FileMark(folder: Boolean) {
    val tint = if (folder) Color(0xFFF4BE70) else Color(0xFF9EB9EB)
    Surface(color = tint.copy(alpha = .12f), shape = RoundedCornerShape(9.dp)) {
        Canvas(Modifier.size(34.dp)) {
            val w = size.width
            val h = size.height
            if (folder) {
                drawRoundRect(tint.copy(alpha = .68f), Offset(w * .20f, h * .28f), Size(w * .33f, h * .27f), CornerRadius(3.dp.toPx()))
                drawRoundRect(tint, Offset(w * .20f, h * .40f), Size(w * .60f, h * .34f), CornerRadius(3.dp.toPx()))
            } else {
                val document = Path().apply {
                    moveTo(w * .29f, h * .21f); lineTo(w * .57f, h * .21f); lineTo(w * .73f, h * .37f)
                    lineTo(w * .73f, h * .79f); lineTo(w * .29f, h * .79f); close()
                }
                drawPath(document, tint)
                for (y in listOf(.50f, .61f, .70f)) {
                    drawLine(Color(0xFF31436A), Offset(w * .39f, h * y), Offset(w * .61f, h * y), 1.dp.toPx(), StrokeCap.Round)
                }
            }
        }
    }
}

@Composable
private fun ColumnScope.FilePreview(credential: BridgeCredential, workspace: String, entry: FileEntry) {
    val context = LocalContext.current
    var details by remember(entry, workspace) { mutableStateOf<FileDetails?>(null) }
    var refresh by remember(entry, workspace) { mutableStateOf(0) }
    LaunchedEffect(entry, workspace, credential, refresh) {
        details = null
        val query = JSONObject().put("workspace_id", workspace).put("path", entry.path)
        val meta = queryBridge(credential, "file.meta.req", query, "file.meta.res")
        if (meta == null) {
            details = FileDetails(entry.size, 0, null, "文件已变化或读取失败。")
        } else {
            val size = meta.optLong("size", -1)
            val modified = meta.optLong("mtime")
            val canPreview = size in 0L..65_536L && !meta.optBoolean("is_binary", true)
            if (canPreview) {
                val body = try { BridgeClient.preview(credential, workspace, entry.path) }
                catch (e: CancellationException) { throw e } catch (_: Exception) { null }
                details = FileDetails(size, modified, body, if (body == null) "正文读取失败，请重试。" else null)
            } else {
                details = FileDetails(size, modified, null, "正文预览仅支持 64 KB 以内的文本文件。")
            }
        }
    }
    Row(Modifier.fillMaxWidth().padding(8.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        FileMark(false)
        Column(Modifier.weight(1f)) {
            Text(entry.name, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            val data = details
            val summary = listOfNotNull(data?.size?.takeIf { it >= 0 }?.let { Formatter.formatShortFileSize(context, it) },
                data?.modified?.takeIf { it > 0 }?.let { DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT).format(Date(it)) })
            if (summary.isNotEmpty()) SupportingText(summary.joinToString(" · "))
        }
        TextButton(onClick = { refresh++ }) { Text("重读") }
    }
    Surface(Modifier.fillMaxWidth().weight(1f).padding(bottom = 10.dp), shape = RoundedCornerShape(13.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(14.dp)) {
            val data = details
            if (data?.content != null) SelectionContainer {
                Text(data.content.ifEmpty { "（空文件）" }, fontFamily = FontFamily.Monospace, fontSize = 14.sp, lineHeight = 21.sp)
            } else SupportingText(data?.note ?: "正在读取正文…")
        }
    }
}
