package com.kodosi.mobile.chat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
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
import androidx.compose.runtime.remember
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
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.raised

@Composable
internal fun ChatTasks(tasks: List<ChatTask>, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    var open by rememberSaveable { mutableStateOf(false) }
    val done = tasks.count { it.state == TaskState.DONE }
    val current = tasks.firstOrNull { it.state == TaskState.WORKING }
        ?: tasks.firstOrNull { it.state == TaskState.PENDING }
    val spoken = pluralStringResource(R.plurals.chat_tasks_done, done, done, tasks.size)
    val action = stringResource(if (open) R.string.chat_hide_tasks else R.string.chat_show_tasks)
    Column(
        modifier.fillMaxWidth().raised(colors, RoundedCornerShape(Radius.control)).padding(horizontal = 12.dp)
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 44.dp).clickable(
                remember { MutableInteractionSource() },
                indication = null,
                role = Role.Button,
                onClickLabel = action
            ) { open = !open }.semantics(mergeDescendants = true) { contentDescription = spoken },
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(AppSymbol.TASKS, Modifier.size(12.dp), tint = colors.inkMuted)
            Spacer(Modifier.width(7.dp))
            RollingText("$done/${tasks.size}", ChatType.monoCaption, colors.inkMuted)
            Spacer(Modifier.width(8.dp))
            Box(Modifier.weight(1f)) {
                if (!open && current != null) RollingText(current.text, KodosiType.footnote, colors.ink)
            }
            Spacer(Modifier.width(6.dp))
            WorkChevron(open)
        }
        Unfolding(open) {
            Column(Modifier.padding(bottom = 10.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                tasks.forEach { task -> TaskLine(task) }
            }
        }
    }
}

@Composable
private fun TaskLine(task: ChatTask) {
    val colors = KodosiTheme.colors
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(14.dp), contentAlignment = Alignment.Center) {
            when (task.state) {
                TaskState.DONE -> StatusSign(StatusForm.DONE, 10.dp)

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
    val colors = KodosiTheme.colors
    var open by rememberSaveable { mutableStateOf(false) }
    var saying by rememberSaveable { mutableStateOf(emptySet<String>()) }
    val action = stringResource(if (open) R.string.chat_hide_helpers else R.string.chat_show_helpers)
    Column(
        modifier.fillMaxWidth().raised(colors, RoundedCornerShape(Radius.control)).padding(horizontal = 12.dp)
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 44.dp).clickable(
                remember { MutableInteractionSource() },
                indication = null,
                role = Role.Button,
                onClickLabel = action
            ) { open = !open },
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(AppSymbol.AGENTS, Modifier.size(12.dp), tint = colors.inkMuted)
            Spacer(Modifier.width(7.dp))
            Text(
                pluralStringResource(R.plurals.chat_helpers, helpers.size, helpers.size),
                style = KodosiType.footnote,
                color = colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(6.dp))
            WorkChevron(open)
        }
        Unfolding(open) {
            Column(Modifier.padding(bottom = 10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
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
            row.clickable(
                remember { MutableInteractionSource() },
                indication = null,
                role = Role.Button,
                onClickLabel = action,
                onClick = press
            )
        }
    ) {
        AgentMark(agent, 18.dp, activity = MarkActivity.WORKING)
        Spacer(Modifier.width(8.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = KodosiType.footnote, color = colors.ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (helper.doing != null || helper.steps > 0) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    helper.doing?.let { step ->
                        AppIcon(ChatWords.symbol(step.kind), Modifier.size(11.dp), tint = colors.inkFaint)
                        Spacer(Modifier.width(6.dp))
                        Text(
                            step.target,
                            style = ChatType.monoCaption,
                            color = colors.inkMuted,
                            maxLines = 1,
                            overflow = TextOverflow.MiddleEllipsis,
                            modifier = Modifier.weight(1f, fill = false)
                        )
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
            Unfolding(says && helper.said.isNotEmpty()) {
                Text(
                    rememberLines(helper.said),
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    maxLines = 6,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 2.dp)
                )
            }
        }
    }
}
