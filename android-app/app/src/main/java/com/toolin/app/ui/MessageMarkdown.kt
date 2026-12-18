package com.toolin.app.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp

internal sealed interface MessageBlock {
    data class Paragraph(val text: String) : MessageBlock
    data class Heading(val text: String) : MessageBlock
    data class Code(val language: String, val text: String) : MessageBlock
    data class Table(val rows: List<List<String>>) : MessageBlock
}

private val heading = Regex("^#{1,6}\\s+(.+)$")
private val separatorCell = Regex("^:?-{3,}:?$")
private val inlineMarkdown = Regex("`([^`\\n]+)`|\\*\\*([^*\\n]+)\\*\\*")

internal fun messageBlocks(source: String): List<MessageBlock> {
    val lines = source.lines()
    val result = mutableListOf<MessageBlock>()
    val paragraph = mutableListOf<String>()
    fun flush() {
        if (paragraph.isNotEmpty()) result += MessageBlock.Paragraph(paragraph.joinToString("\n"))
        paragraph.clear()
    }
    fun cells(line: String) = line.trim().trim('|').split('|').map(String::trim).take(12)
    var index = 0
    while (index < lines.size) {
        val line = lines[index]
        val head = heading.matchEntire(line)
        val tableHeader = if ('|' in line) cells(line) else emptyList()
        val divider = lines.getOrNull(index + 1)?.takeIf { '|' in it }?.let(::cells)
        when {
            line.startsWith("```") -> {
                flush()
                val language = line.removePrefix("```").trim().take(32)
                val code = mutableListOf<String>()
                index++
                while (index < lines.size && !lines[index].startsWith("```")) code += lines[index++]
                result += MessageBlock.Code(language, code.joinToString("\n"))
            }
            head != null -> { flush(); result += MessageBlock.Heading(head.groupValues[1]) }
            tableHeader.size > 1 && divider != null && divider.size == tableHeader.size && divider.all { separatorCell.matches(it) } -> {
                flush()
                val rows = mutableListOf(tableHeader)
                index += 2
                while (index < lines.size && '|' in lines[index]) {
                    val row = cells(lines[index])
                    if (row.size != tableHeader.size) break
                    rows += row
                    index++
                }
                index--
                result += MessageBlock.Table(rows)
            }
            line.isBlank() -> flush()
            else -> paragraph += if (line.startsWith("- ")) "• " + line.drop(2) else line
        }
        index++
    }
    flush()
    return result
}

@Composable
internal fun MessageMarkdown(text: String) {
    val blocks = remember(text) { messageBlocks(text) }
    Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
        blocks.forEach { block ->
            when (block) {
                is MessageBlock.Paragraph -> InlineText(block.text, MaterialTheme.typography.bodyLarge)
                is MessageBlock.Heading -> InlineText(block.text, MaterialTheme.typography.titleMedium)
                is MessageBlock.Code -> Surface(shape = RoundedCornerShape(10.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh) {
                    Column(Modifier.fillMaxWidth()) {
                        Text(block.language.ifBlank { "代码" }, Modifier.padding(horizontal = 10.dp, vertical = 7.dp),
                            style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = .25f))
                        Text(block.text, Modifier.horizontalScroll(rememberScrollState()).padding(10.dp),
                            style = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace))
                    }
                }
                is MessageBlock.Table -> Surface(shape = RoundedCornerShape(10.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh) {
                    Column(Modifier.horizontalScroll(rememberScrollState()).padding(8.dp)) {
                        block.rows.forEachIndexed { i, row ->
                            if (i != 0) HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = .2f))
                            Row {
                                row.forEach { cell ->
                                    Column(Modifier.widthIn(min = 108.dp, max = 190.dp).padding(8.dp)) {
                                        InlineText(cell, if (i == 0) MaterialTheme.typography.labelLarge else MaterialTheme.typography.bodyMedium)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun InlineText(text: String, style: TextStyle) {
    val codeBackground = MaterialTheme.colorScheme.surfaceContainerHigh
    val format = remember(text, codeBackground) {
        buildAnnotatedString {
            var offset = 0
            inlineMarkdown.findAll(text).forEach { match ->
                append(text.substring(offset, match.range.first))
                if (match.groups[1] != null) withStyle(SpanStyle(fontFamily = FontFamily.Monospace, background = codeBackground)) {
                    append(match.groupValues[1])
                } else withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(match.groupValues[2]) }
                offset = match.range.last + 1
            }
            append(text.substring(offset))
        }
    }
    Text(format, style = style)
}
