package com.kodosi.mobile.dosi

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.RailBadge
import com.kodosi.mobile.chat.TrailChip
import com.kodosi.mobile.chat.TrailChips
import com.kodosi.mobile.chat.TrailHeader
import com.kodosi.mobile.chat.TrailPart
import com.kodosi.mobile.chat.TrailRail
import com.kodosi.mobile.chat.TrailState
import com.kodosi.mobile.chat.TrailStep
import com.kodosi.mobile.chat.TrailSummary
import com.kodosi.mobile.chat.TrailThoughts
import com.kodosi.mobile.chat.rememberTrail
import com.kodosi.mobile.chat.stepMatch
import com.kodosi.mobile.chat.trailSummary
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionSign
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.raised

private val DosiBody.Tool.step: String get() = words?.step.orEmpty()

private val DosiTarget.Kind.symbol: AppSymbol?
    get() = when (this) {
        DosiTarget.Kind.URL -> AppSymbol.WEB
        DosiTarget.Kind.FILE -> AppSymbol.FILE
        DosiTarget.Kind.QUERY -> AppSymbol.SEARCH
        DosiTarget.Kind.COMMAND -> AppSymbol.PROMPT
        DosiTarget.Kind.TERMINAL, DosiTarget.Kind.TERMINALS -> AppSymbol.TERMINAL
        DosiTarget.Kind.PROJECT, DosiTarget.Kind.PROJECTS -> AppSymbol.PROJECTS
        DosiTarget.Kind.AGENT -> AppSymbol.AGENTS
        DosiTarget.Kind.TOOL -> null
    }

private val DosiBody.Tool.symbol: AppSymbol
    get() = target?.kind?.symbol ?: when (action) {
        DosiBody.Action.READ -> AppSymbol.FILE
        DosiBody.Action.TYPE -> AppSymbol.KEYBOARD
        DosiBody.Action.START -> AppSymbol.TERMINAL
        DosiBody.Action.INTERRUPT -> AppSymbol.STOP
        DosiBody.Action.CLOSE -> AppSymbol.CLOSE
        DosiBody.Action.SHOW -> AppSymbol.CANVAS
        DosiBody.Action.WAIT -> AppSymbol.CLOCK
        DosiBody.Action.POST -> AppSymbol.CHATS
        DosiBody.Action.RUN -> AppSymbol.PROMPT
        DosiBody.Action.WRITE -> AppSymbol.COMPOSE
        DosiBody.Action.EDIT -> AppSymbol.PENCIL
        DosiBody.Action.SEARCH -> AppSymbol.SEARCH
        DosiBody.Action.FETCH -> AppSymbol.WEB
        DosiBody.Action.PLAN -> AppSymbol.TASKS
        DosiBody.Action.DELEGATE -> AppSymbol.AGENTS
        DosiBody.Action.LOOK, DosiBody.Action.PRESS, DosiBody.Action.OTHER -> AppSymbol.TOOLS
    }

/** The session or the project that a step names, as long as it is there. */
private class Named(val session: RuntimeSession?, val project: Project?)

private fun DosiTarget.named(sessions: List<RuntimeSession>, projects: List<Project>) = Named(
    if (kind == DosiTarget.Kind.TERMINAL) sessions.matchSession(value) else null,
    if (kind == DosiTarget.Kind.PROJECT) projects.matchProject(value) else null
)

private val Openable = setOf(
    DosiTarget.Kind.TERMINAL,
    DosiTarget.Kind.PROJECT,
    DosiTarget.Kind.TERMINALS,
    DosiTarget.Kind.PROJECTS,
    DosiTarget.Kind.URL
)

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

private val DosiItem.failed: Boolean get() = (body as? DosiBody.Tool)?.status == DosiBody.Status.FAILED

@Composable
private fun DosiBody.Question.answered(): String =
    answer?.takeIf { it.isNotEmpty() }?.joinToString(", ") ?: stringResource(R.string.dosi_not_answered)

@Composable
private fun TrailWell(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(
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

@Composable
private fun DosiMiniMark(target: DosiTarget, named: Named) {
    val colors = KodosiTheme.colors
    val size = 15.dp
    val shape = RoundedCornerShape(size * 0.3f)
    Box(Modifier.size(size).border(1.5.dp, colors.surface, shape).clip(shape), contentAlignment = Alignment.Center) {
        when {
            named.session != null -> AgentMark(named.session.agent, size, account = named.session.programAccount)

            target.kind == DosiTarget.Kind.PROJECT -> ProjectMark(named.project?.id ?: target.value, size)

            else -> Box(Modifier.size(size).background(colors.lifted), contentAlignment = Alignment.Center) {
                AppIcon(target.kind.symbol ?: AppSymbol.TOOLS, Modifier.size(10.dp), tint = colors.inkMuted)
            }
        }
    }
}

@Composable
private fun DosiTargetChip(target: DosiTarget, named: Named, onClick: () -> Unit) {
    val colors = KodosiTheme.colors
    TrailChip(
        named.session?.name ?: named.project?.name ?: target.value,
        lead = {
            when {
                named.session != null ->
                    AgentMark(named.session.agent, 14.dp, account = named.session.programAccount)

                target.kind == DosiTarget.Kind.TERMINAL ->
                    AppIcon(AppSymbol.TERMINAL, Modifier.size(12.dp), tint = colors.inkMuted)

                target.kind == DosiTarget.Kind.PROJECT -> ProjectMark(named.project?.id ?: target.value, 14.dp)
            }
        },
        extra = { AppIcon(AppSymbol.OPEN, Modifier.size(10.dp), tint = colors.inkFaint) },
        onClick = onClick
    )
}

@Composable
private fun DosiStepLine(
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

@Composable
private fun DosiRailBadge(tool: DosiBody.Tool, named: Named?) {
    val failed = tool.status == DosiBody.Status.FAILED
    val session = named?.session
    val project = named?.project
    when {
        failed -> RailBadge(tool.symbol, SessionSign.FAILED)
        session != null -> RailBadge { AgentMark(session.agent, 20.dp, account = session.programAccount) }
        project != null -> RailBadge { ProjectMark(project.id, 20.dp) }
        else -> RailBadge(tool.symbol)
    }
}

@Composable
internal fun DosiNoticeView(notice: DosiBody.Notice) {
    val colors = KodosiTheme.colors
    val tone = notice.tone
    val text = notice.text
    when (tone) {
        DosiBody.Tone.STOPPED, DosiBody.Tone.FRESH -> {
            val shape = RoundedCornerShape(50)
            Box(
                Modifier.raised(colors, shape, fill = colors.raised)
                    .padding(horizontal = 10.dp, vertical = 4.dp)
            ) {
                Text(
                    stringResource(
                        if (tone == DosiBody.Tone.FRESH) R.string.dosi_fresh_start else R.string.chat_stopped
                    ),
                    style = ChatType.monoCaption,
                    color = colors.inkFaint
                )
            }
        }

        else -> {
            Column(
                Modifier.fillMaxWidth()
                    .raised(colors, RoundedCornerShape(Radius.lg), elevation = Elevation.RESTING)
                    .padding(horizontal = 12.dp, vertical = 11.dp),
                verticalArrangement = Arrangement.spacedBy(7.dp)
            ) {
                SpacedRow(8.dp) {
                    AppIcon(
                        if (tone == DosiBody.Tone.SIGNIN) AppSymbol.KEY else AppSymbol.WARNING,
                        Modifier.size(14.dp),
                        tint = colors.caution,
                        solid = true
                    )
                    // An unsent message has no other title than its reason.
                    Text(
                        when (tone) {
                            DosiBody.Tone.UNSENT -> text.orEmpty()
                            DosiBody.Tone.SIGNIN -> stringResource(R.string.dosi_sign_in)
                            else -> stringResource(R.string.dosi_stopped)
                        },
                        style = KodosiType.subhead,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink
                    )
                }
                if (tone != DosiBody.Tone.UNSENT && !text.isNullOrBlank()) {
                    SelectableWords(text)
                }
            }
        }
    }
}
