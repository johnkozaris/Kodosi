package com.kodosi.mobile.chat.prose

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatWriting
import com.kodosi.mobile.chat.TypingCursor
import com.kodosi.mobile.chat.thread.PassageText
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.withContext

internal val LocalProseFolder = staticCompositionLocalOf<String?> { null }

internal val LocalProseShown = staticCompositionLocalOf<List<String>> { emptyList() }

@Composable
internal fun ChatProse(text: String, live: Boolean, writing: ChatWriting? = null) {
    val folder = LocalProseFolder.current
    val shown = LocalProseShown.current
    val paper = KodosiTheme.colors.paper
    val blocks = if (writing != null) {
        val growing = remember(writing, folder, shown) { GrowingProse(folder, shown) }
        val version = if (paper && live) stepped(writing) else writing.version
        val current = growing.read(version)
        if (!live) {
            val cache = LocalChatProse.current
            LaunchedEffect(cache, version, folder, shown) {
                cache.keep(Triple(version.text, folder, shown), current)
            }
        }
        current
    } else {
        rememberBlocks(if (live && paper) stepped(text) else text, folder, shown)
    }
    Column {
        blocks.forEachIndexed { index, block ->
            ProseRow(block, blocks.getOrNull(index - 1), live && index == blocks.lastIndex)
        }
        if (live && blocks.lastOrNull()?.kind != ProseBlock.Kind.TEXT) {
            TypingCursor(Modifier.padding(top = if (blocks.isEmpty()) 0.dp else BlockSpace).size(6.dp, 14.dp))
        }
    }
}

@Composable
private fun stepped(text: String): String {
    val latest = rememberUpdatedState(text)
    return stepped(latest) { latest.value }
}

@Composable
internal fun stepped(writing: ChatWriting): ChatWriting.Version = stepped(writing) { writing.version }

@Composable
private fun <T> stepped(source: Any, read: () -> T): T {
    var shown by remember(source) { mutableStateOf(Snapshot.withoutReadObservation(read)) }
    LaunchedEffect(source) {
        snapshotFlow(read).conflate().collect {
            shown = it
            delay(STREAM_STEP_MILLIS)
        }
    }
    return shown
}

private const val STREAM_STEP_MILLIS = 1000L

private const val SYNC_PROSE_LIMIT = 2048

@Composable
internal fun rememberBlocks(text: String, folder: String?, shown: List<String>): List<ProseBlock> {
    val words = Triple(text, folder, shown)
    val cache = LocalChatProse.current
    var read by remember(cache) {
        val initial = if (text.length <= SYNC_PROSE_LIMIT) cache.of(words) else cache.cached(words)
        mutableStateOf(
            initial?.let { words to it }
                ?: (null to listOf(ProseBlock(ProseBlock.Kind.TEXT, runs = listOf(ProseRun(text)))))
        )
    }
    LaunchedEffect(cache, words) {
        if (read.first != words) {
            read = words to (cache.cached(words) ?: withContext(Dispatchers.Default) { cache.of(words) })
        }
    }
    return read.second
}

private fun above(block: ProseBlock, before: ProseBlock?): Dp = when {
    before == null -> 0.dp
    block.kind == ProseBlock.Kind.HEADING -> if (block.level < 3) MajorHeadingSpace else MinorHeadingSpace
    before.kind == ProseBlock.Kind.HEADING -> AfterHeadingSpace
    block.continues(before) -> ListItemSpace
    else -> BlockSpace
}

@Composable
private fun ProseRow(block: ProseBlock, before: ProseBlock?, live: Boolean) {
    val colors = KodosiTheme.colors
    val above = above(block, before)
    val words = block.kind == ProseBlock.Kind.TEXT || block.kind == ProseBlock.Kind.HEADING
    Row(
        Modifier.graphicsLayer()
            .quoteBars(block.quote, before?.quote ?: 0, above, colors.hairline)
            .padding(start = QuoteIndent * block.quote, top = above)
    ) {
        val lined = if (words) Modifier.alignByBaseline() else Modifier
        block.lists.forEachIndexed { level, digits ->
            ProseMark(if (level == block.lists.lastIndex) block.mark else null, block.number, digits, level, lined)
        }
        val content = Modifier.weight(1f, fill = false).then(lined)
        when (block.kind) {
            ProseBlock.Kind.TEXT -> ProseText(block.runs, block.quote > 0, live, content)

            ProseBlock.Kind.HEADING -> PassageText(
                rememberRuns(block.runs),
                content.semantics { heading() },
                style = headingType(block.level),
                color = colors.ink
            )

            ProseBlock.Kind.CODE -> ProseCode(block.language, block.text, content)

            ProseBlock.Kind.TABLE -> ProseTableView(block, content)

            ProseBlock.Kind.RULE -> Box(
                content.fillMaxWidth().padding(vertical = RuleSpace).height(1.dp).background(colors.hairline)
            )
        }
    }
}

private fun Modifier.quoteBars(quote: Int, quoteBefore: Int, above: Dp, color: Color): Modifier = if (quote == 0) {
    this
} else {
    drawBehind {
        val bar = QuoteBar.toPx()
        repeat(quote) { level ->
            val start = (QuoteIndent * level).toPx()
            val top = if (quoteBefore > level) 0f else above.toPx()
            drawRoundRect(
                color,
                Offset(if (layoutDirection == LayoutDirection.Rtl) size.width - start - bar else start, top),
                Size(bar, size.height - top),
                CornerRadius(bar / 2)
            )
        }
    }
}

private fun headingType(level: Int): TextStyle = when (level) {
    1 -> KodosiType.title
    2 -> KodosiType.title.copy(fontSize = 20.sp, lineHeight = 25.sp, letterSpacing = (-0.3).sp)
    else -> KodosiType.headline
}

@Composable
private fun ProseMark(mark: ProseBlock.Mark?, number: Long, digits: Int, level: Int, modifier: Modifier) {
    val colors = KodosiTheme.colors
    DisableSelection {
        Box(modifier.padding(end = MarkSpace)) {
            Text(
                "0".repeat(digits.coerceAtLeast(1)) + ".",
                Modifier.alpha(0f).clearAndSetSemantics {},
                style = MarkType
            )
            val sign = Modifier.matchParentSize().wrapContentSize(Alignment.CenterEnd, unbounded = true)
            when (mark) {
                ProseBlock.Mark.BULLET -> Text(
                    if (level % 2 == 0) "•" else "◦",
                    sign.clearAndSetSemantics {},
                    style = MarkType,
                    color = colors.inkFaint
                )

                ProseBlock.Mark.NUMBER -> Text("$number.", sign, style = MarkType, color = colors.inkMuted)

                ProseBlock.Mark.DONE -> AppIcon(
                    AppSymbol.CHECKED_BOX,
                    sign,
                    description = stringResource(R.string.completed),
                    tint = colors.inkMuted,
                    solid = true
                )

                ProseBlock.Mark.TODO -> AppIcon(
                    AppSymbol.BOX,
                    sign,
                    description = stringResource(R.string.not_completed),
                    tint = colors.inkFaint
                )

                null -> Unit
            }
        }
    }
}

@Composable
private fun ProseText(runs: List<ProseRun>, quoted: Boolean, live: Boolean, modifier: Modifier) {
    val colors = KodosiTheme.colors
    val words = rememberRuns(runs)
    val shown = remember(words, live) {
        if (live) {
            buildAnnotatedString {
                append(words)
                append(' ')
                appendInlineContent(CURSOR, "▍")
            }
        } else {
            words
        }
    }
    PassageText(
        shown,
        modifier,
        style = KodosiType.body,
        color = if (quoted) colors.inkMuted else colors.ink,
        inlineContent = if (live) cursor else emptyMap()
    )
}

private const val CURSOR = "cursor"

private val cursor = mapOf(
    CURSOR to InlineTextContent(Placeholder(6.sp, 14.sp, PlaceholderVerticalAlign.TextCenter)) {
        TypingCursor(Modifier.fillMaxSize())
    }
)

private val MarkType get() = KodosiType.body.copy(fontFeatureSettings = "tnum")

private val MajorHeadingSpace = 18.dp

private val MinorHeadingSpace = 14.dp

private val AfterHeadingSpace = 6.dp

private val ListItemSpace = 5.dp

private val BlockSpace = 10.dp

private val MarkSpace = 6.dp

private val QuoteIndent = 14.dp

private val QuoteBar = 2.dp

private val RuleSpace = 4.dp
