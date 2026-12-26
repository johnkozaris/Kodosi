package com.kodosi.mobile.chat.dock

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatFile
import com.kodosi.mobile.chat.ChatGiven
import com.kodosi.mobile.chat.ChatQueued
import com.kodosi.mobile.chat.SessionChat
import com.kodosi.mobile.chat.pictures.QueuedPictures
import com.kodosi.mobile.chat.thread.FileTiles
import com.kodosi.mobile.chat.thread.MessageActions
import com.kodosi.mobile.chat.thread.MineShape
import com.kodosi.mobile.chat.thread.handOffWords
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.SessionSign
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.agentLabel
import com.kodosi.mobile.ui.raised

/** A message that waits for the agent, with a key to take it back while it still can go. */
@Composable
internal fun Queued(chat: SessionChat, queued: ChatQueued, agent: AgentKind, showTerminal: () -> Unit) {
    val colors = KodosiTheme.colors
    val files = listOfNotNull(queued.fromNote?.let { ChatFile(it.name) }) + queued.files
    Column(
        Modifier.fillMaxWidth().padding(start = 48.dp, end = 14.dp),
        horizontalAlignment = Alignment.End
    ) {
        Row(Modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            if (queued.given == null) {
                ActionIcon(AppSymbol.CLOSE, R.string.remove, { chat.unqueue(queued) }, face = 24.dp)
            }
            MessageActions(
                queued.text,
                hold = {},
                Modifier.weight(1f, fill = false).widthIn(max = 640.dp).raised(colors, MineShape, fill = colors.lifted)
            ) {
                Box(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        SpacedRow(6.dp) {
                            QueuedSign(queued, agent)
                            val handoff = queued.handoff
                            if (handoff != null || queued.text.isNotEmpty()) {
                                Text(
                                    handoff?.let { handOffWords(it.name) } ?: AnnotatedString(queued.text),
                                    style = KodosiType.footnote,
                                    color = colors.ink,
                                    maxLines = 3,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f, fill = false)
                                )
                            }
                            if (queued.pictures.isNotEmpty()) QueuedPictures(queued.pictures, colors.lifted)
                        }
                        if (files.isNotEmpty()) FileTiles(files, colors.lifted)
                    }
                }
            }
        }
        if (!queued.terminal && queued.refused != null) {
            Text(
                queued.refused,
                style = KodosiType.caption,
                color = colors.caution,
                textAlign = TextAlign.End,
                modifier = Modifier.widthIn(max = 640.dp).padding(bottom = 4.dp).clearAndSetSemantics {}
            )
        }
        if (queued.terminal) {
            NeedsTerminalView(
                Modifier.heightIn(min = 32.dp).clickable(role = Role.Button, onClick = showTerminal).wrapContentHeight()
            )
        }
    }
}

@Composable
private fun QueuedSign(queued: ChatQueued, agent: AgentKind) {
    val colors = KodosiTheme.colors
    val refusal = queued.refused
    when {
        queued.terminal -> AppIcon(
            AppSymbol.TERMINAL,
            Modifier.size(12.dp),
            description = stringResource(R.string.chat_needs_terminal_view),
            tint = colors.inkFaint
        )

        refusal != null -> StatusSign(
            SessionSign.FAILED,
            9.dp,
            Modifier.clearAndSetSemantics { contentDescription = refusal }
        )

        else -> AppIcon(
            AppSymbol.CLOCK,
            Modifier.size(12.dp),
            description = when (queued.given) {
                ChatGiven.STEP -> stringResource(R.string.chat_reads_before_next_step, agentLabel(agent))
                ChatGiven.TURN -> stringResource(R.string.chat_reads_after_turn, agentLabel(agent))
                null -> stringResource(R.string.chat_waiting_for, agentLabel(agent))
            },
            tint = colors.inkFaint
        )
    }
}
