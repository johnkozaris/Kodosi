package com.kodosi.mobile.chat.dock

import androidx.annotation.StringRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatHelper
import com.kodosi.mobile.chat.ChatStep
import com.kodosi.mobile.chat.ChatTask
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.RollingText
import com.kodosi.mobile.chat.TaskState
import com.kodosi.mobile.chat.prose.rememberLines
import com.kodosi.mobile.chat.steps.WorkChevron
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.SessionSign
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.raised

/** A card in the dock that a tap opens. */
@Composable
private fun FoldingCard(
    symbol: AppSymbol,
    @StringRes show: Int,
    @StringRes hide: Int,
    modifier: Modifier,
    spoken: String? = null,
    title: @Composable RowScope.(open: Boolean) -> Unit,
    content: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    var open by rememberSaveable { mutableStateOf(false) }
    val action = stringResource(if (open) hide else show)
    Column(modifier.fillMaxWidth().raised(colors, RoundedCornerShape(Radius.control)).padding(horizontal = 12.dp)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 44.dp)
                .clickable(null, null, role = Role.Button, onClickLabel = action) { open = !open }
                .semantics(mergeDescendants = true) { if (spoken != null) contentDescription = spoken },
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(symbol, Modifier.size(12.dp), tint = colors.inkMuted)
            Spacer(Modifier.width(7.dp))
            title(open)
            Spacer(Modifier.width(6.dp))
            WorkChevron(open)
        }
        Unfolding(open) { Box(Modifier.padding(bottom = 10.dp)) { content() } }
    }
}

@Composable
internal fun ChatTasks(tasks: List<ChatTask>, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val done = tasks.count { it.state == TaskState.DONE }
    val current = tasks.firstOrNull { it.state == TaskState.WORKING }
        ?: tasks.firstOrNull { it.state == TaskState.PENDING }
    FoldingCard(
        AppSymbol.TASKS,
        R.string.chat_show_tasks,
        R.string.chat_hide_tasks,
        modifier,
        pluralStringResource(R.plurals.chat_tasks_done, done, done, tasks.size),
        title = { open ->
            RollingText("$done/${tasks.size}", ChatType.monoCaption, colors.inkMuted)
            Spacer(Modifier.width(8.dp))
            Box(Modifier.weight(1f)) {
                if (!open && current != null) RollingText(current.text, KodosiType.footnote, colors.ink)
            }
        }
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(5.dp)) { tasks.forEach { TaskLine(it) } }
    }
}

@Composable
private fun TaskLine(task: ChatTask) {
    val colors = KodosiTheme.colors
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(14.dp), contentAlignment = Alignment.Center) {
            when (task.state) {
                TaskState.DONE -> StatusSign(SessionSign.DONE, 10.dp)

                TaskState.WORKING -> Canvas(Modifier.size(7.dp)) { drawCircle(colors.ink) }

                TaskState.PENDING -> Canvas(Modifier.size(8.dp)) {
                    drawCircle(colors.inkFaint, style = Stroke(1.2.dp.toPx()))
                }
            }
        }
        Spacer(Modifier.width(8.dp))
        Text(
            task.text,
            style = KodosiType.footnote,
            color = if (task.state == TaskState.WORKING) colors.ink else colors.inkMuted
        )
    }
}

@Composable
internal fun ChatHelpers(helpers: List<ChatHelper>, agent: AgentKind, modifier: Modifier = Modifier) {
    var saying by rememberSaveable { mutableStateOf(emptySet<String>()) }
    FoldingCard(
        AppSymbol.AGENTS,
        R.string.chat_show_helpers,
        R.string.chat_hide_helpers,
        modifier,
        title = {
            OneLine(
                pluralStringResource(R.plurals.chat_helpers, helpers.size, helpers.size),
                KodosiType.footnote,
                KodosiTheme.colors.inkMuted,
                Modifier.weight(1f)
            )
        }
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            helpers.forEach { helper ->
                key(helper.id) {
                    HelperLine(helper, agent, helper.id in saying) {
                        saying = if (helper.id in saying) saying - helper.id else saying + helper.id
                    }
                }
            }
        }
    }
}

private val HelperSteps get() = KodosiType.caption.copy(fontWeight = FontWeight.Normal, fontFeatureSettings = "tnum")

@Composable
private fun HelperLine(helper: ChatHelper, agent: AgentKind, says: Boolean, press: () -> Unit) {
    val colors = KodosiTheme.colors
    val action = stringResource(if (says) R.string.chat_hide_helper_said else R.string.chat_show_helper_said)
    val title = buildAnnotatedString {
        if (helper.name.isNotEmpty()) withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(helper.name) }
        when {
            helper.task.isEmpty() -> Unit
            helper.name.isEmpty() -> append(helper.task)
            else -> withStyle(SpanStyle(color = colors.inkMuted)) { append(" ${helper.task}") }
        }
    }
    val row = Modifier.fillMaxWidth()
    Row(
        if (helper.said.isEmpty()) {
            row
        } else {
            row.clickable(null, null, role = Role.Button, onClickLabel = action, onClick = press)
        }
    ) {
        AgentMark(agent, 18.dp, activity = MarkActivity.WORKING)
        Spacer(Modifier.width(8.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                title,
                style = KodosiType.footnote,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (helper.doing != null || helper.steps > 0) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    helper.doing?.let { step ->
                        HelperStep(step, Modifier.weight(1f, fill = false))
                        Spacer(Modifier.width(6.dp))
                    }
                    if (helper.steps > 0) {
                        Text(
                            pluralStringResource(R.plurals.chat_steps, helper.steps, helper.steps),
                            style = HelperSteps,
                            color = colors.inkFaint,
                            maxLines = 1,
                            softWrap = false
                        )
                    }
                }
            }
            Unfolding(says && helper.said.isNotEmpty()) { HelperWords(helper.said, Modifier.padding(top = 2.dp)) }
        }
    }
}

/** What a helper is doing. */
@Composable
internal fun HelperStep(step: ChatStep, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        AppIcon(ChatWords.symbol(step.kind), Modifier.size(11.dp), tint = colors.inkFaint)
        Spacer(Modifier.width(6.dp))
        OneLine(step.target, ChatType.monoCaption, colors.inkMuted, cut = TextOverflow.MiddleEllipsis)
    }
}

/** The last words of a helper. */
@Composable
internal fun HelperWords(said: String, modifier: Modifier = Modifier) {
    Text(
        rememberLines(said),
        modifier,
        style = KodosiType.footnote,
        color = KodosiTheme.colors.inkMuted,
        maxLines = 6,
        overflow = TextOverflow.Ellipsis
    )
}
