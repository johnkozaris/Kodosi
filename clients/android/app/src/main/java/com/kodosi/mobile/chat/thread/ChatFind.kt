package com.kodosi.mobile.chat.thread

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatBody
import com.kodosi.mobile.chat.ChatItem
import com.kodosi.mobile.chat.ChatNote
import com.kodosi.mobile.chat.ChatTool
import com.kodosi.mobile.chat.ChatToolDetail
import com.kodosi.mobile.chat.ChatWriting
import com.kodosi.mobile.chat.liveText
import com.kodosi.mobile.chat.steps.Reasoning
import com.kodosi.mobile.chat.steps.Sources
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.EndFollowing
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType

internal class FindPassage(val needle: String) {
    var revealed = false
}

internal val LocalFindPassage = compositionLocalOf<FindPassage?> { null }

@Composable
internal fun PassageText(
    text: AnnotatedString,
    modifier: Modifier,
    style: TextStyle,
    color: Color,
    inlineContent: Map<String, InlineTextContent> = emptyMap(),
    softWrap: Boolean = true,
    textAlign: TextAlign? = null,
    onTextLayout: (TextLayoutResult) -> Unit = {}
) {
    val passage = LocalFindPassage.current
    val start = passage?.let { text.text.indexOf(it.needle, ignoreCase = true) } ?: -1
    var shown = text
    var area = modifier
    var measured = onTextLayout
    if (passage != null && start >= 0) {
        val end = start + passage.needle.length
        val tint = KodosiTheme.colors.accentSoft
        shown = remember(text, start, end, tint) {
            AnnotatedString.Builder(text).apply { addStyle(SpanStyle(background = tint), start, end) }
                .toAnnotatedString()
        }
        val request = remember { BringIntoViewRequester() }
        val margin = with(LocalDensity.current) { 8.dp.toPx() }
        var bounds by remember(passage, text) { mutableStateOf<Rect?>(null) }
        area = area.bringIntoViewRequester(request)
        measured = { layout ->
            onTextLayout(layout)
            bounds = layout.getPathForRange(start, end).getBounds()
        }
        bounds?.let { match ->
            LaunchedEffect(passage, match) {
                if (!passage.revealed) {
                    passage.revealed = true
                    request.bringIntoView(match.inflate(margin))
                }
            }
        }
    }
    Text(
        shown,
        area,
        color = color,
        style = style,
        inlineContent = inlineContent,
        softWrap = softWrap,
        textAlign = textAlign,
        onTextLayout = measured
    )
}

@Composable
internal fun Modifier.matchMark(selected: Boolean): Modifier {
    if (!selected) return this
    val ink = KodosiTheme.colors.accentStrong
    return drawBehind {
        val x = -4.dp.toPx()
        drawLine(ink, Offset(x, 0f), Offset(x, size.height), 2.dp.toPx())
    }
}

// An expanded group can be many screens tall. Reveal the matching step after it is placed.
@Composable
internal fun Modifier.stepMatch(target: String?): Modifier {
    if (target == null) return this
    val request = remember(target) { BringIntoViewRequester() }
    var placed by remember(target) { mutableStateOf(false) }
    if (placed) LaunchedEffect(request) { request.bringIntoView() }
    val ink = KodosiTheme.colors.accentStrong
    return bringIntoViewRequester(request).onGloballyPositioned { placed = true }.drawBehind {
        drawRoundRect(ink, cornerRadius = CornerRadius(8.dp.toPx()), style = Stroke(1.dp.toPx()))
    }
}

/** The words of the note under a message have a place of their own, because they are folded away. */
internal fun noteOf(message: String) = "$message.note"

internal data class ChatFindHit(
    val entryIndex: Int,
    val targetId: String,
    val matchesLabel: Boolean = false,
    val filePath: String? = null
) {
    fun matches(query: String, writings: (String) -> ChatWriting?): Boolean =
        matchesLabel || writings(targetId)?.text?.contains(query, ignoreCase = true) != false
}

/** The search in a thread: what was typed, the hits, and the passage of the one in view. */
@Stable
internal class ThreadFind(
    val query: TextFieldState,
    val selection: ChatFindSelection?,
    private val passage: FindPassage?
) {
    val hit: ChatFindHit? get() = selection?.hit

    /** The hit when it is in this row. */
    fun hit(row: Int): ChatFindHit? = hit?.takeIf { it.entryIndex == row }

    fun passage(shown: Boolean): FindPassage? = passage.takeIf { shown }
}

/** [before] is how many entries of the list stand before the rows. */
@Composable
internal fun <T> rememberThreadFind(
    rows: List<T>,
    finding: Boolean,
    list: LazyListState,
    following: EndFollowing,
    writings: (String) -> ChatWriting?,
    before: Int = 0,
    candidates: (index: Int, row: T, needle: String) -> List<ChatFindHit>
): ThreadFind {
    val query = rememberTextFieldState()
    val needle = if (finding) query.text.trim().toString() else ""
    val hits = rememberFindHits(rows, needle, writings) { index, row -> candidates(index, row, needle) }
    val selection = if (finding) rememberChatFind(needle, hits) else null
    val hit = selection?.hit
    val passage = remember(hit, needle) { hit?.let { FindPassage(needle) } }
    // The step or passage inside the row handles changes within that row.
    LaunchedEffect(hit?.entryIndex) {
        if (hit == null) return@LaunchedEffect
        following.on = false
        list.scrollToItem(hit.entryIndex + before)
    }
    return ThreadFind(query, selection, passage)
}

// Rebuild the candidates only when the query or the rows change. Streaming
// text can then enter or leave the result without rescanning old messages.
@Composable
private fun <T> rememberFindHits(
    rows: List<T>,
    needle: String,
    writings: (String) -> ChatWriting?,
    candidates: (Int, T) -> List<ChatFindHit>
): List<ChatFindHit> {
    val hits by remember(rows, needle, writings) {
        val possible = if (needle.isEmpty()) emptyList() else rows.flatMapIndexed(candidates)
        derivedStateOf(structuralEqualityPolicy()) { possible.filter { it.matches(needle, writings) } }
    }
    return hits
}

internal fun ChatRow.findCandidates(index: Int, query: String): List<ChatFindHit> {
    fun one() = listOf(ChatFindHit(index, id))
    fun String.has(live: Boolean = false) = live || contains(query, ignoreCase = true)
    fun ChatTool.matchingFile(): String? = (detail as? ChatToolDetail.Change)?.files?.firstOrNull { file ->
        file.path.has() || file.display?.has() == true || file.lines.any { it.text.has() }
    }?.path
    fun ChatTool.matches(): Boolean = name.has() || target.has() || when (val d = detail) {
        is ChatToolDetail.Command -> d.command.has() || d.output.has()

        is ChatToolDetail.Change -> matchingFile() != null

        is ChatToolDetail.Mcp -> listOf(d.server, d.tool, d.input, d.output, d.error).any { it.has() }

        is ChatToolDetail.Agent -> d.name.has() || d.said.has() || d.doing?.target?.has() == true ||
            d.children.any { it.name.has() || it.model.has() || it.text.has() }

        is ChatToolDetail.Output -> d.text.has()

        is ChatToolDetail.Plan -> d.text.has()

        is ChatToolDetail.Question -> d.questions.any { it.question.has() } || d.answers.any { it.has() }

        null -> false
    }
    fun ChatBody.matches(live: Boolean): Boolean = when (this) {
        is ChatBody.Person -> text.has() || by?.name?.has() == true || files.any { it.name.has() } ||
            fromNote?.name?.has() == true ||
            relay?.let { listOf(it.person, it.agentLabel, it.session, it.project).any { name -> name.has() } } == true

        is ChatBody.Text -> text.has(live)

        is ChatBody.Tool -> (tool.detail as? ChatToolDetail.Plan)?.text?.has(live) == true

        is ChatBody.Pictures -> text.has()

        is ChatBody.Reasoning -> true

        is ChatBody.CanvasFile -> name.has()

        is ChatBody.Sources -> sources.any { it.label.has() || it.url.has() }

        is ChatBody.Note -> when (note) {
            is ChatNote.Recap -> note.text.has()
            is ChatNote.Failed -> note.text.has() || note.error.has()
            else -> false
        }

        is ChatBody.Turn -> false
    }
    fun ChatItem.hit(): ChatFindHit? = when (body) {
        is ChatBody.Tool -> {
            val tool = body.tool
            if (tool.liveText != null) {
                val command = (tool.detail as? ChatToolDetail.Command)?.command
                ChatFindHit(index, id, tool.name.has() || tool.target.has() || command?.has() == true)
            } else {
                ChatFindHit(index, id, filePath = tool.matchingFile()).takeIf { tool.matches() }
            }
        }

        is ChatBody.Reasoning -> ChatFindHit(index, id).takeIf { body.text.has(body.live) }

        else -> null
    }
    return when (this) {
        is ChatRow.Person -> when {
            said.matches(false) -> one()
            said.fromNote?.text?.has() == true -> listOf(ChatFindHit(index, noteOf(id)))
            else -> emptyList()
        }

        is ChatRow.Item -> if (body.matches(live)) one() else emptyList()

        is ChatRow.Work -> items.mapNotNull { it.hit() }

        is ChatRow.Day, is ChatRow.Head, is ChatRow.Foot, ChatRow.Now -> emptyList()
    }
}

private fun List<ChatFindHit>.matchIndex(target: String?, previous: Int): Int {
    if (isEmpty()) return -1
    val index = previous.coerceIn(indices)
    if (target == null || this[index].targetId == target) return index
    return indexOfFirst { it.targetId == target }.takeIf { it >= 0 } ?: index
}

internal class ChatFindSelection(val hits: List<ChatFindHit>, val index: Int, val move: (Int) -> Unit) {
    val hit get() = hits.getOrNull(index)
}

@Composable
private fun rememberChatFind(needle: String, hits: List<ChatFindHit>): ChatFindSelection {
    var target by rememberSaveable(needle) { mutableStateOf(hits.firstOrNull()?.targetId) }
    var position by rememberSaveable(needle) { mutableIntStateOf(if (hits.isEmpty()) -1 else 0) }
    val index = hits.matchIndex(target, position)
    fun select(index: Int) {
        position = index
        target = hits.getOrNull(index)?.targetId
    }
    if (position != index || target != hits.getOrNull(index)?.targetId) {
        SideEffect { select(index) }
    }
    return ChatFindSelection(hits, index) { step ->
        if (hits.isNotEmpty()) select((index + step).mod(hits.size))
    }
}

@Composable
internal fun ChatFind(find: ThreadFind, close: () -> Unit) {
    val selection = find.selection ?: return
    val query = find.query
    val count = selection.hits.size
    val match = selection.index + 1
    val move = selection.move
    val focus = remember { FocusRequester() }
    BackHandler(onBack = close)
    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        KodosiField(
            query,
            Modifier.weight(1f).focusRequester(focus),
            placeholder = stringResource(R.string.chat_find),
            lineLimits = TextFieldLineLimits.SingleLine,
            compact = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            onKeyboardAction = { move(1) }
        )
        if (query.text.isNotBlank()) {
            Text(
                "$match/$count",
                Modifier.padding(start = 4.dp),
                style = KodosiType.caption,
                color = KodosiTheme.colors.inkMuted
            )
        }
        ActionIcon(AppSymbol.ARROW_UP, R.string.chat_previous_match, { move(-1) }, enabled = count > 1)
        ActionIcon(AppSymbol.ARROW_DOWN, R.string.chat_next_match, { move(1) }, enabled = count > 1)
        ActionIcon(AppSymbol.CLOSE, R.string.close, close)
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
}
