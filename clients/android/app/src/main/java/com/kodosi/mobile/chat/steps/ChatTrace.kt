package com.kodosi.mobile.chat.steps

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatSource
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.ChatWriting
import com.kodosi.mobile.chat.WorkingLabel
import com.kodosi.mobile.chat.prose.LocalChatProse
import com.kodosi.mobile.chat.prose.appendRun
import com.kodosi.mobile.chat.prose.stepped
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.SpacedRow
import java.net.URI

@Composable
internal fun Reasoning(
    id: String,
    text: String,
    live: Boolean,
    hold: () -> Unit,
    seconds: Long? = null,
    reveal: Boolean,
    writing: ChatWriting?
) {
    val colors = KodosiTheme.colors
    var userOpen by rememberSaveable(id) { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(reveal) { if (reveal) userOpen = true }
    val open = userOpen ?: live
    Column {
        SpacedRow(
            7.dp,
            Modifier.toggleable(value = open, role = Role.Button) {
                hold()
                userOpen = !open
            }.heightIn(min = 48.dp)
        ) {
            WorkChevron(open, 10.dp)
            if (live) {
                WorkingLabel(stringResource(R.string.thinking))
            } else {
                val label = stringResource(R.string.chat_thought)
                Text(
                    if (seconds == null) label else "$label ${ChatWords.duration(seconds * 1000)}",
                    style = KodosiType.footnote,
                    color = colors.inkFaint
                )
            }
        }
        if (open && text.isNotEmpty()) Thought(text, live = live, writing = writing)
    }
}

@Composable
internal fun Thought(text: String, modifier: Modifier = Modifier, live: Boolean = false, writing: ChatWriting? = null) {
    val colors = KodosiTheme.colors
    val words = when {
        writing == null -> text
        colors.paper -> stepped(writing).text
        else -> writing.text
    }
    val paragraphs = remember(words) { words.split(PARAGRAPH_START) }
    val type = KodosiType.footnote
    val first = remember(type) { type.trimming(LineHeightStyle.Trim.FirstLineTop) }
    val inner = remember(type) { type.trimming(LineHeightStyle.Trim.None) }
    val last = remember(type) { type.trimming(LineHeightStyle.Trim.LastLineBottom) }
    val scroll = rememberScrollState()
    LaunchedEffect(scroll, live) {
        if (!live) return@LaunchedEffect
        var end = scroll.maxValue
        snapshotFlow { scroll.maxValue }.collect { grown ->
            if (end - scroll.value <= 48) scroll.scrollTo(grown)
            end = grown
        }
    }
    Box(
        modifier.fillMaxWidth()
            .heightIn(max = 160.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(colors.well)
            .verticalScroll(scroll)
            .padding(10.dp)
    ) {
        SelectionContainer {
            Column {
                paragraphs.forEachIndexed { index, paragraph ->
                    ThoughtWords(
                        paragraph,
                        when {
                            paragraphs.size == 1 -> type
                            index == 0 -> first
                            index == paragraphs.lastIndex -> last
                            else -> inner
                        }
                    )
                }
            }
        }
    }
}

@Composable
private fun ThoughtWords(words: String, style: TextStyle) {
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    val cache = LocalChatProse.current
    val shown = remember(cache, words, colors, links) {
        buildAnnotatedString { cache.runs(words).forEach { appendRun(it, colors, links) } }
    }
    Text(shown, Modifier.graphicsLayer(), style = style, color = colors.inkMuted)
}

private val PARAGRAPH_START = Regex("\n(?=[^\n])")

private fun TextStyle.trimming(trim: LineHeightStyle.Trim) =
    copy(lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Proportional, trim))

@Composable
internal fun CanvasResult(
    name: String,
    available: Boolean,
    outputs: List<String> = emptyList(),
    hold: () -> Unit = {},
    reveal: Boolean = false,
    open: () -> Unit
) {
    val colors = KodosiTheme.colors
    var expanded by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(reveal) { if (reveal && outputs.isNotEmpty()) expanded = true }
    Column {
        SpacedRow(12.dp) {
            SpacedRow(
                7.dp,
                Modifier.weight(1f, fill = false).heightIn(min = 48.dp)
                    .then(if (available) Modifier.clickable(role = Role.Button, onClick = open) else Modifier)
            ) {
                Image(
                    painterResource(R.drawable.kodosi_mark),
                    contentDescription = null,
                    modifier = Modifier.size(16.dp)
                )
                OneLine(
                    name,
                    KodosiType.footnote,
                    if (available) colors.ink else colors.inkMuted,
                    Modifier.weight(1f, fill = false),
                    cut = TextOverflow.MiddleEllipsis
                )
                if (available) AppIcon(AppSymbol.OPEN, Modifier.size(11.dp), tint = colors.inkMuted)
            }
            if (outputs.isNotEmpty()) {
                val action = stringResource(if (expanded) R.string.chat_hide_output else R.string.chat_show_output)
                Box(
                    Modifier.heightIn(min = 48.dp).toggleable(value = expanded, role = Role.Button) {
                        hold()
                        expanded = it
                    }.padding(horizontal = 8.dp).semantics { contentDescription = action },
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        stringResource(if (expanded) R.string.chat_hide else R.string.chat_details),
                        style = KodosiType.caption,
                        color = colors.inkFaint
                    )
                }
            }
        }
        if (expanded) outputs.forEach { SelectableWords(it) }
    }
}

@Composable
internal fun Sources(id: String, sources: List<ChatSource>, hold: () -> Unit = {}, reveal: Boolean = false) {
    if (sources.isEmpty()) return
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    var open by rememberSaveable(id) { mutableStateOf(false) }
    LaunchedEffect(reveal) { if (reveal) open = true }
    Column {
        SpacedRow(
            6.dp,
            Modifier.toggleable(value = open, role = Role.Button) {
                hold()
                open = !open
            }.heightIn(min = 48.dp)
        ) {
            AppIcon(AppSymbol.WEB, Modifier.size(12.dp), tint = colors.inkFaint)
            Text(
                pluralStringResource(R.plurals.chat_references, sources.size, sources.size),
                style = KodosiType.footnote,
                color = colors.inkFaint
            )
            WorkChevron(open, 9.dp)
        }
        if (open) {
            val hairline = colors.hairline
            Column(
                Modifier.fillMaxWidth()
                    .drawBehind {
                        drawLine(hairline, Offset(4.dp.toPx(), 0f), Offset(4.dp.toPx(), size.height), 1.dp.toPx())
                    }
                    .padding(start = 14.dp)
            ) {
                for (source in sources) {
                    val web = source.url.startsWith("https://", true) || source.url.startsWith("http://", true)
                    val host = runCatching { URI(source.url).host?.removePrefix("www.").orEmpty() }.getOrDefault("")
                    Row(
                        Modifier.fillMaxWidth().clickable(enabled = web, role = Role.Button) { links.open(source.url) }
                            .heightIn(min = 44.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        OneLine(
                            source.label.ifBlank { source.url },
                            KodosiType.footnote,
                            if (web) colors.ink else colors.inkMuted,
                            Modifier.weight(1f)
                        )
                        if (host.isNotEmpty()) {
                            Spacer(Modifier.width(8.dp))
                            Text(host, style = ChatType.monoCaption, color = colors.inkFaint, maxLines = 1)
                        }
                    }
                }
            }
        }
    }
}
