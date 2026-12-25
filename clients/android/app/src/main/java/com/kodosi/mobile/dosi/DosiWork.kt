package com.kodosi.mobile.dosi

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.steps.TrailChip
import com.kodosi.mobile.chat.steps.TrailChips
import com.kodosi.mobile.chat.steps.TrailHeader
import com.kodosi.mobile.chat.steps.TrailPart
import com.kodosi.mobile.chat.steps.TrailRail
import com.kodosi.mobile.chat.steps.TrailState
import com.kodosi.mobile.chat.steps.TrailSummary
import com.kodosi.mobile.chat.steps.TrailThoughts
import com.kodosi.mobile.chat.steps.rememberTrail
import com.kodosi.mobile.chat.steps.trailSummary
import com.kodosi.mobile.chat.thread.stepMatch
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.Unfolding

/** A stretch of work, sorted by what its parts show. */
private class WorkParts(private val items: List<DosiItem>, plan: DosiLine.Work) {
    private fun tool(id: String) = items.firstOrNull { it.id == id }?.body as? DosiBody.Tool
    val tools = items.filter { it.body is DosiBody.Tool }
    val reasoning = items.mapNotNull { (it.body as? DosiBody.Reasoning)?.text?.takeIf(String::isNotBlank) }
    val decisions = items.mapNotNull { it.body as? DosiBody.Question }.filter { it.answer != null }
    val edits = plan.edits.mapNotNull(::tool)
    val touched = plan.touched.mapNotNull { tool(it)?.target }
    val marks = plan.marks.mapNotNull { tool(it)?.target }
    val rail = items.filter { it.body is DosiBody.Tool || it.body is DosiBody.Text || it.body is DosiBody.Question }
    val hasChips = plan.failed > 0 || reasoning.isNotEmpty() || touched.isNotEmpty() || decisions.isNotEmpty() ||
        edits.isNotEmpty()
}

/** The sessions and projects that the work can name. */
private class WorkNames(val sessions: List<RuntimeSession>, val projects: List<Project>)

@Composable
private fun workNames(model: AppModel, needed: Boolean): WorkNames {
    if (!needed) return WorkNames(emptyList(), emptyList())
    val sessions by model.sessions.state.collectAsStateWithLifecycle()
    val projects by model.projects.state.collectAsStateWithLifecycle()
    return WorkNames(sessions.sessions, projects.projects)
}

@Composable
internal fun DosiWork(
    model: AppModel,
    row: DosiRow.Work,
    findTarget: String?,
    hold: () -> Unit,
    open: (DosiItem) -> Unit,
    onCanvas: (DosiItem) -> Boolean,
    openTarget: (DosiTarget) -> Unit
) {
    val trail = rememberTrail(row.key, hold)
    val plan = row.plan
    val parts = remember(row.items, plan) { WorkParts(row.items, plan) }
    val names = workNames(model, needed = parts.touched.isNotEmpty() || TrailPart.STEPS in trail)
    val matched = findTarget?.let { target -> row.items.firstOrNull { it.id == target } }
    LaunchedEffect(matched?.id) {
        if (matched == null) return@LaunchedEffect
        trail.find(
            when (matched.body) {
                is DosiBody.Reasoning -> TrailPart.THOUGHTS
                is DosiBody.Question -> TrailPart.DECISIONS
                else -> TrailPart.RAIL
            }
        )
    }
    Column(Modifier.fillMaxWidth()) {
        WorkHeader(trail, plan, parts, names)
        Unfolding(TrailPart.STEPS in trail, still = findTarget != null) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (parts.hasChips) WorkChips(trail, plan.failed, parts, names, openTarget)
                if (TrailPart.THOUGHTS in trail && parts.reasoning.isNotEmpty()) {
                    TrailThoughts(parts.reasoning, matched?.takeIf { it.body is DosiBody.Reasoning }?.id)
                }
                if (TrailPart.DECISIONS in trail && parts.decisions.isNotEmpty()) {
                    Decisions(parts.decisions, matched?.takeIf { it.body is DosiBody.Question }?.id)
                }
                if (TrailPart.FILES in trail && parts.edits.isNotEmpty()) ChangedFiles(parts.edits)
                if ((!parts.hasChips || TrailPart.RAIL in trail) && parts.rail.isNotEmpty()) {
                    TrailRail {
                        parts.rail.forEach { item ->
                            key(item.id) {
                                DosiStepLine(
                                    item = item,
                                    sessions = names.sessions,
                                    projects = names.projects,
                                    showAttention = item.id == trail.attention,
                                    found = item.id == findTarget,
                                    hold = hold,
                                    open = open,
                                    onCanvas = onCanvas
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun WorkHeader(trail: TrailState, plan: DosiLine.Work, parts: WorkParts, names: WorkNames) {
    val colors = KodosiTheme.colors
    TrailHeader(trail, plan.failed, if (plan.running) 0L else plan.seconds * 1000L) {
        if (parts.marks.isNotEmpty()) {
            Row(horizontalArrangement = Arrangement.spacedBy((-4).dp)) {
                parts.marks.forEach { DosiMiniMark(it, it.named(names.sessions, names.projects)) }
            }
            Spacer(Modifier.width(6.dp))
        }
        if (plan.summary != null) {
            KodosiSpinner(Modifier.size(12.dp))
            Spacer(Modifier.width(6.dp))
            TrailSummary(plan.summary, colors.ink)
        } else {
            val words = trailSummary(parts.tools.size, parts.decisions.size, parts.reasoning.isNotEmpty())
            TrailSummary(words, colors.inkMuted)
        }
    }
}

/** What the work touched, and a key for each of its other parts. */
@Composable
private fun WorkChips(
    trail: TrailState,
    failed: Int,
    parts: WorkParts,
    names: WorkNames,
    openTarget: (DosiTarget) -> Unit
) {
    TrailChips(
        trail,
        failed,
        failure = { parts.tools.firstOrNull { it.failed }?.id },
        hasThoughts = parts.reasoning.isNotEmpty(),
        steps = if (parts.tools.isEmpty()) parts.rail.size else parts.tools.size
    ) {
        parts.touched.forEach { target ->
            DosiTargetChip(target, target.named(names.sessions, names.projects)) { openTarget(target) }
        }
        if (parts.decisions.isNotEmpty()) {
            TrailChip(
                label = pluralStringResource(R.plurals.chat_decisions, parts.decisions.size, parts.decisions.size),
                active = TrailPart.DECISIONS in trail,
                lead = { AppIcon(AppSymbol.CHECK, Modifier.size(11.dp), tint = KodosiTheme.colors.ready) }
            ) { trail.toggle(TrailPart.DECISIONS) }
        }
        if (parts.edits.isNotEmpty()) {
            TrailChip(
                label = pluralStringResource(R.plurals.chat_changed_files, parts.edits.size, parts.edits.size)
                    .replaceFirstChar { it.titlecase() },
                active = TrailPart.FILES in trail
            ) { trail.toggle(TrailPart.FILES) }
        }
    }
}

@Composable
private fun Decisions(decisions: List<DosiBody.Question>, found: String?) {
    val colors = KodosiTheme.colors
    TrailWell(Modifier.stepMatch(found)) {
        decisions.forEach { asked ->
            val answered = !asked.answer.isNullOrEmpty()
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(asked.question, style = KodosiType.caption, color = colors.inkFaint)
                WellLine(
                    if (answered) AppSymbol.CHECK else AppSymbol.EMPTY,
                    if (answered) colors.ready else colors.inkFaint,
                    asked.answered(),
                    KodosiType.footnote
                )
            }
        }
    }
}

@Composable
private fun ChangedFiles(edits: List<DosiBody.Tool>) {
    TrailWell {
        edits.forEach { edit ->
            WellLine(
                if (edit.action == DosiBody.Action.WRITE) AppSymbol.COMPOSE else AppSymbol.PENCIL,
                KodosiTheme.colors.inkFaint,
                edit.target?.value ?: edit.step,
                ChatType.monoCaption,
                TextOverflow.StartEllipsis
            )
        }
    }
}

internal val DosiItem.failed: Boolean get() = (body as? DosiBody.Tool)?.status == DosiBody.Status.FAILED

@Composable
internal fun DosiBody.Question.answered(): String =
    answer?.takeIf { it.isNotEmpty() }?.joinToString(", ") ?: stringResource(R.string.dosi_not_answered)

@Composable
internal fun TrailWell(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(
    modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).background(KodosiTheme.colors.well).padding(10.dp),
    verticalArrangement = Arrangement.spacedBy(5.dp),
    content = content
)

@Composable
private fun WellLine(
    symbol: AppSymbol,
    tint: Color,
    words: String,
    style: TextStyle,
    overflow: TextOverflow = TextOverflow.Clip
) {
    SpacedRow(6.dp) {
        AppIcon(symbol, Modifier.size(11.dp), tint = tint)
        Text(
            words,
            style = style,
            color = KodosiTheme.colors.ink,
            maxLines = if (overflow == TextOverflow.Clip) Int.MAX_VALUE else 1,
            overflow = overflow
        )
    }
}
