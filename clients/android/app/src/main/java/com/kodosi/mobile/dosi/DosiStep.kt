package com.kodosi.mobile.dosi

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.steps.RailBadge
import com.kodosi.mobile.chat.steps.TrailStep
import com.kodosi.mobile.chat.thread.stepMatch
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.SelectableWords

internal val DosiBody.Tool.step: String get() = words?.step.orEmpty()

@Composable
internal fun DosiStepLine(
    item: DosiItem,
    sessions: List<RuntimeSession>,
    projects: List<Project>,
    showAttention: Boolean,
    found: Boolean,
    hold: () -> Unit,
    open: (DosiItem) -> Unit,
    onCanvas: (DosiItem) -> Boolean
) {
    val colors = KodosiTheme.colors
    val match = item.id.takeIf { found }
    when (val body = item.body) {
        is DosiBody.Tool -> TrailStep(
            item.id,
            body.step,
            ChatType.monoCaption,
            lit = body.live,
            hold = hold,
            badge = { DosiRailBadge(body, body.target?.named(sessions, projects)) },
            failed = item.failed,
            match = match,
            reveal = item.id.takeIf { showAttention || found },
            state = { if (body.live) KodosiSpinner(Modifier.size(12.dp)) },
            place = body.target?.value.orEmpty().ifBlank { body.step },
            open = { open(item) }.takeIf { onCanvas(item) || body.target?.kind in Openable },
            details = body.output?.takeIf(String::isNotBlank)?.let { words ->
                { TrailWell(Modifier.padding(start = 32.dp, bottom = 6.dp)) { SelectableWords(words) } }
            }
        )

        is DosiBody.Text -> if (body.text.isNotBlank()) {
            SelectionContainer {
                Text(
                    body.text,
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    modifier = Modifier.padding(start = 32.dp, top = 4.dp, bottom = 4.dp).stepMatch(match)
                )
            }
        }

        is DosiBody.Question ->
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                RailBadge(if (body.answer.isNullOrEmpty()) AppSymbol.EMPTY else AppSymbol.CHECK)
                Spacer(Modifier.width(8.dp))
                Text(
                    "${body.question} → ${body.answered()}",
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }

        is DosiBody.Person, is DosiBody.Reasoning, is DosiBody.Notice -> Unit
    }
}
