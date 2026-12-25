package com.kodosi.mobile.chat.steps

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChangeLine
import com.kodosi.mobile.chat.ChangeSign
import com.kodosi.mobile.chat.ChatBody
import com.kodosi.mobile.chat.ChatItem
import com.kodosi.mobile.chat.ChatToolDetail
import com.kodosi.mobile.chat.ChatToolState
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.CodeWell
import com.kodosi.mobile.sessions.lastName
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.raised

/** A file keeps one line more, so that [ChangeLines] knows when there are more. */
private const val SHOWN_CHANGE_LINES = 40

internal data class ChangedFileEntry(
    val id: String,
    val path: String,
    val displayPath: String,
    val added: Int,
    val removed: Int,
    val lines: List<ChangeLine>
) {
    val topDir: String
        get() {
            val trimmed = displayPath.removePrefix("/")
            val slash = trimmed.indexOf('/')
            return if (slash >= 0) trimmed.substring(0, slash + 1) else ""
        }

    val fileName: String get() = lastName(displayPath)
}

internal fun changedFilesIn(items: List<ChatItem>): List<ChangedFileEntry> {
    val byPath = LinkedHashMap<String, ChangedFileEntry>()
    for (item in items) {
        val tool = (item.body as? ChatBody.Tool)?.tool ?: continue
        if (tool.state != ChatToolState.DONE) continue
        val files = (tool.detail as? ChatToolDetail.Change)?.files ?: continue
        for ((offset, file) in files.withIndex()) {
            val previous = byPath[file.path]
            val lines = previous?.lines.orEmpty()
            byPath[file.path] = ChangedFileEntry(
                id = previous?.id ?: if (files.size == 1) item.id else "${item.id}.$offset",
                path = file.path,
                displayPath = file.display ?: file.path,
                added = (previous?.added ?: 0) + file.added,
                removed = (previous?.removed ?: 0) + file.removed,
                lines = lines + file.lines.take(SHOWN_CHANGE_LINES + 1 - lines.size)
            )
        }
    }
    return byPath.values.toList()
}

@Composable
private fun ScopeTab(label: String, active: Boolean, onClick: () -> Unit) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(50)
    Box(
        Modifier.heightIn(min = 32.dp)
            .then(if (active) Modifier.raised(colors, shape, fill = colors.raised) else Modifier)
            .clip(shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 10.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            label,
            style = KodosiType.caption,
            color = if (active) colors.ink else colors.inkFaint,
            maxLines = 1
        )
    }
}

@Composable
internal fun ChangedFilesExplorer(files: List<ChangedFileEntry>, findPath: String?, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    if (files.size == 1) {
        val only = files.first()
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                OneLine(
                    only.displayPath,
                    ChatType.monoCaption,
                    colors.inkMuted,
                    Modifier.weight(1f, fill = false),
                    cut = TextOverflow.MiddleEllipsis
                )
                LineCounts(only.added, only.removed)
            }
            ChangeLines(only.lines)
        }
        return
    }
    val filterState = rememberTextFieldState()
    var scope by remember { mutableStateOf("") }
    var openId by remember { mutableStateOf<String?>(null) }
    val dirs = remember(files) {
        val counts = LinkedHashMap<String, Int>()
        files.forEach { f -> if (f.topDir.isNotEmpty()) counts[f.topDir] = (counts[f.topDir] ?: 0) + 1 }
        counts.entries.take(6).map { it.key to it.value }
    }
    val query = filterState.text.trim().toString()
    val filtered = remember(files, scope, query) {
        files.filter { f ->
            (scope.isEmpty() || f.topDir == scope) &&
                (query.isEmpty() || f.displayPath.contains(query, ignoreCase = true))
        }
    }
    val list = rememberLazyListState()
    LaunchedEffect(findPath) {
        val hit = files.firstOrNull { it.path == findPath } ?: return@LaunchedEffect
        val at = filtered.indexOf(hit)
        if (at < 0) {
            scope = ""
            filterState.clearText()
            withFrameNanos {}
        }
        openId = hit.id
        list.scrollToItem(if (at < 0) files.indexOf(hit) else at)
    }
    val hairline = colors.hairline
    Column(
        Modifier.fillMaxWidth()
            .drawBehind {
                drawLine(hairline, Offset(2.dp.toPx(), 0f), Offset(2.dp.toPx(), size.height), 1.dp.toPx())
            }
            .padding(start = 12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        if (files.size > 8) {
            KodosiField(
                filterState,
                Modifier.fillMaxWidth(),
                placeholder = pluralStringResource(R.plurals.chat_filter_files, files.size, files.size),
                lineLimits = TextFieldLineLimits.SingleLine,
                compact = true
            )
        }
        if (dirs.size > 1) {
            val trackShape = RoundedCornerShape(50)
            SpacedRow(
                2.dp,
                Modifier.horizontalScroll(rememberScrollState())
                    .clip(trackShape)
                    .background(colors.well, trackShape)
                    .padding(3.dp)
            ) {
                ScopeTab(stringResource(R.string.chat_all_files, files.size), active = scope.isEmpty()) { scope = "" }
                dirs.forEach { (dir, count) ->
                    ScopeTab("$dir ($count)", active = scope == dir) { scope = dir }
                }
            }
        }
        LazyColumn(Modifier.fillMaxWidth().heightIn(max = 220.dp), state = list) {
            items(filtered, key = { it.id }) { file ->
                val expanded = openId == file.id
                val rowShape = RoundedCornerShape(6.dp)
                Column {
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 44.dp)
                            .then(if (expanded) Modifier.raised(colors, rowShape, fill = colors.lifted) else Modifier)
                            .clip(rowShape)
                            .clickable(role = Role.Button) {
                                hold()
                                openId = if (expanded) null else file.id
                            }
                            .padding(horizontal = 8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        OneLine(
                            file.displayPath,
                            ChatType.monoCaption,
                            colors.ink,
                            Modifier.weight(1f),
                            cut = TextOverflow.StartEllipsis
                        )
                        Spacer(Modifier.width(6.dp))
                        LineCounts(file.added, file.removed)
                    }
                    if (expanded && file.lines.isNotEmpty()) {
                        ChangeLines(file.lines)
                        Spacer(Modifier.height(4.dp))
                    }
                }
            }
        }
    }
}

/** How many lines a change added and took away. */
@Composable
internal fun LineCounts(added: Int, removed: Int) {
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("+$added", style = ChatType.monoCaption, color = KodosiTheme.colors.ready)
        Text("−$removed", style = ChatType.monoCaption, color = KodosiTheme.colors.danger)
    }
}

@Composable
internal fun ChangeLines(lines: List<ChangeLine>) {
    val colors = KodosiTheme.colors
    CodeWell(Modifier.fillMaxWidth()) {
        SelectionContainer {
            Column {
                lines.take(SHOWN_CHANGE_LINES).forEach { line ->
                    val color = when (line.sign) {
                        ChangeSign.ADDED -> colors.ready
                        ChangeSign.REMOVED -> colors.danger
                        ChangeSign.SAME -> colors.inkFaint
                    }
                    val fill = when (line.sign) {
                        ChangeSign.ADDED -> colors.readySoft
                        ChangeSign.REMOVED -> colors.dangerSoft
                        ChangeSign.SAME -> colors.well
                    }
                    Row(Modifier.fillMaxWidth().background(fill).padding(horizontal = 4.dp)) {
                        Text(
                            when (line.sign) {
                                ChangeSign.ADDED -> "+"
                                ChangeSign.REMOVED -> "−"
                                ChangeSign.SAME -> " "
                            },
                            style = ChatType.mono,
                            color = color
                        )
                        Spacer(Modifier.width(6.dp))
                        Text(
                            line.text,
                            style = ChatType.mono,
                            color = colors.ink,
                            maxLines = 4,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
                if (lines.size > SHOWN_CHANGE_LINES) Text("…", style = ChatType.mono, color = colors.inkFaint)
            }
        }
    }
}
