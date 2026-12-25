package com.kodosi.mobile.chat.steps

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatChild
import com.kodosi.mobile.chat.ChatTool
import com.kodosi.mobile.chat.ChatToolDetail
import com.kodosi.mobile.chat.ChatToolState
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.ChatWriting
import com.kodosi.mobile.chat.CodeWell
import com.kodosi.mobile.chat.LocalChatWritings
import com.kodosi.mobile.chat.dock.HelperStep
import com.kodosi.mobile.chat.dock.HelperWords
import com.kodosi.mobile.chat.liveText
import com.kodosi.mobile.chat.pictures.StepPictures
import com.kodosi.mobile.chat.pictures.detailPictures
import com.kodosi.mobile.chat.prose.ChatProse
import com.kodosi.mobile.chat.prose.stepped
import com.kodosi.mobile.sessions.lastName
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine

internal fun shows(tool: ChatTool): Boolean = tool.detailPictures.isNotEmpty() || when (val detail = tool.detail) {
    is ChatToolDetail.Command -> detail.output.isNotEmpty() || detail.background || detail.command != tool.target
    is ChatToolDetail.Change, is ChatToolDetail.Plan, is ChatToolDetail.Agent, is ChatToolDetail.Mcp -> true
    is ChatToolDetail.Output -> detail.text.isNotEmpty()
    is ChatToolDetail.Question -> detail.questions.isNotEmpty()
    null -> false
}

@Composable
internal fun StepDetail(id: String, tool: ChatTool, modifier: Modifier = Modifier) {
    val writing = if (tool.liveText != null) LocalChatWritings.current(id) else null
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        when (val detail = tool.detail) {
            is ChatToolDetail.Command -> CommandDetail(detail, tool.target, writing)

            is ChatToolDetail.Change -> ChangeDetail(detail)

            is ChatToolDetail.Output -> Printed("", detail.text)

            is ChatToolDetail.Mcp -> McpDetail(detail)

            is ChatToolDetail.Question -> QuestionDetail(detail)

            is ChatToolDetail.Plan -> SelectionContainer {
                ChatProse(detail.text, live = writing != null, writing = writing)
            }

            is ChatToolDetail.Agent -> AgentDetail(detail)

            null -> Unit
        }
        if (tool.detailPictures.isNotEmpty()) StepPictures(tool.detailPictures)
    }
}

@Composable
private fun CommandDetail(detail: ChatToolDetail.Command, target: String, writing: ChatWriting?) {
    val colors = KodosiTheme.colors
    val output = when {
        writing == null -> detail.output
        colors.paper -> stepped(writing).text
        else -> writing.text
    }
    if (detail.command != target || output.isNotEmpty()) Printed(detail.command, output)
    if (detail.background) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            AppIcon(AppSymbol.SYNC, Modifier.size(10.dp), tint = colors.inkFaint)
            Spacer(Modifier.width(5.dp))
            Text(
                stringResource(R.string.chat_in_background),
                style = KodosiType.caption,
                color = colors.inkFaint
            )
        }
    }
}

@Composable
private fun ChangeDetail(detail: ChatToolDetail.Change) {
    val colors = KodosiTheme.colors
    detail.files.forEach { file ->
        Row(
            Modifier.semantics(mergeDescendants = true) { contentDescription = file.path },
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            OneLine(
                lastName(file.path),
                ChatType.monoCaption,
                colors.inkMuted,
                Modifier.weight(1f, fill = false),
                cut = TextOverflow.MiddleEllipsis
            )
            LineCounts(file.added, file.removed)
        }
        ChangeLines(file.lines)
    }
}

@Composable
private fun McpDetail(detail: ChatToolDetail.Mcp) {
    val colors = KodosiTheme.colors
    val name = listOf(detail.server, detail.tool).filter(String::isNotBlank).joinToString(" / ")
    val ms = detail.ms?.let {
        if (it < 1_000L) stringResource(R.string.chat_milliseconds, it) else ChatWords.duration(it)
    }
    Text(listOfNotNull(name, ms).joinToString("  "), style = ChatType.monoCaption, color = colors.ink)
    for ((label, value, danger) in listOf(
        Triple(R.string.chat_input, detail.input, false),
        Triple(R.string.chat_output, detail.output, false),
        Triple(R.string.chat_error, detail.error, true)
    )) {
        if (value.isNotEmpty()) {
            Text(
                stringResource(label),
                style = KodosiType.caption,
                color = if (danger) colors.danger else colors.inkMuted
            )
            if (danger) {
                SelectionContainer {
                    Text(value, style = KodosiType.footnote, color = colors.danger)
                }
            } else {
                Printed(value, "")
            }
        }
    }
}

@Composable
private fun QuestionDetail(detail: ChatToolDetail.Question) {
    val colors = KodosiTheme.colors
    SelectionContainer {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            detail.questions.forEachIndexed { index, question ->
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(question.question, style = KodosiType.footnote, color = colors.inkMuted)
                    detail.answers.getOrNull(index)?.let {
                        Text(
                            it,
                            style = KodosiType.footnote.copy(fontWeight = FontWeight.SemiBold),
                            color = colors.ink
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun AgentDetail(detail: ChatToolDetail.Agent) {
    val colors = KodosiTheme.colors
    if (detail.steps > 0 || detail.children.isEmpty()) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            if (detail.name.isNotEmpty()) {
                Text(detail.name, style = ChatType.monoCaption, color = colors.ink)
            }
            Text(
                pluralStringResource(R.plurals.chat_steps, detail.steps, detail.steps),
                style = ChatType.monoCaption,
                color = colors.inkFaint
            )
        }
    }
    detail.doing?.let { HelperStep(it) }
    if (detail.said.isNotEmpty()) HelperWords(detail.said)
    detail.children.forEach { HelperDetail(it) }
}

@Composable
private fun HelperDetail(child: ChatChild) {
    val colors = KodosiTheme.colors
    val state = when (child.state) {
        ChatToolState.PREPARING -> R.string.chat_preparing
        ChatToolState.ASKING -> R.string.sign_question
        ChatToolState.RUNNING -> R.string.running
        ChatToolState.DONE -> R.string.sign_done
        ChatToolState.FAILED -> R.string.sign_failed
        ChatToolState.DENIED -> R.string.chat_denied
        ChatToolState.STOPPED -> R.string.chat_stopped_step
    }
    Column {
        Text(
            listOf(child.name.ifBlank { child.id }, child.model, stringResource(state))
                .filter(String::isNotBlank).joinToString("  "),
            style = KodosiType.footnote,
            color = colors.ink
        )
        if (child.text.isNotBlank()) {
            SelectionContainer {
                Text(child.text, style = KodosiType.caption, color = colors.inkMuted)
            }
        }
    }
}

@Composable
private fun Printed(text: String, output: String) {
    val colors = KodosiTheme.colors
    val scroll = rememberScrollState()
    CodeWell(Modifier.fillMaxWidth()) {
        Box(Modifier.heightIn(max = 180.dp).verticalScroll(scroll, reverseScrolling = output.isNotEmpty())) {
            SelectionContainer {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (text.isNotEmpty()) Text(text, style = ChatType.mono, color = colors.ink)
                    if (output.isNotEmpty()) Text(output, style = ChatType.mono, color = colors.inkMuted)
                }
            }
        }
    }
}
