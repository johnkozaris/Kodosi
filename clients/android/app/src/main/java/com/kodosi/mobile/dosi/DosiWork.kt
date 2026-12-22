package com.kodosi.mobile.dosi

import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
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
import com.kodosi.mobile.chat.TrailStep
import com.kodosi.mobile.chat.TrailSummary
import com.kodosi.mobile.chat.TrailThoughts
import com.kodosi.mobile.chat.rememberTrail
import com.kodosi.mobile.chat.stepMatch
import com.kodosi.mobile.chat.trailSummary
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.strings
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.StatusForm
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
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.raised
import kotlinx.serialization.json.JsonObject

private val DosiItem.words: String
    get() = (body["words"] as? JsonObject)?.string("step").orEmpty()

private fun targetSymbol(kind: String?): AppSymbol? = when (kind) {
    "url" -> AppSymbol.WEB
    "file" -> AppSymbol.FILE
    "query" -> AppSymbol.SEARCH
    "command" -> AppSymbol.PROMPT
    "terminal", "terminals" -> AppSymbol.TERMINAL
    "project", "projects" -> AppSymbol.PROJECTS
    "agent" -> AppSymbol.AGENTS
    else -> null
}

private fun DosiItem.toolSymbol(kind: String?): AppSymbol = targetSymbol(kind) ?: when (body.string("action")) {
    "read" -> AppSymbol.FILE
    "type" -> AppSymbol.KEYBOARD
    "start" -> AppSymbol.TERMINAL
    "interrupt" -> AppSymbol.STOP
    "close" -> AppSymbol.CLOSE
    "show" -> AppSymbol.CANVAS
    "wait" -> AppSymbol.CLOCK
    "post" -> AppSymbol.CHATS
    "run" -> AppSymbol.PROMPT
    "write" -> AppSymbol.COMPOSE
    "edit" -> AppSymbol.PENCIL
    "search" -> AppSymbol.SEARCH
    "fetch" -> AppSymbol.WEB
    "plan" -> AppSymbol.TASKS
    "delegate" -> AppSymbol.AGENTS
    else -> AppSymbol.TOOLS
}

@Composable
internal fun DosiWork(
    model: AppModel,
    work: DosiWorkPlan,
    rowKey: String,
    items: List<DosiItem>,
    findTarget: String?,
    hold: () -> Unit,
    open: (DosiItem) -> Unit,
    onCanvas: (DosiItem) -> Boolean,
    openTarget: (String, String) -> Unit
) {
    val colors = KodosiTheme.colors
    val parts = rememberTrail(rowKey, hold)

    val tools = remember(items) { items.filter { it.body.string("kind") == "tool" } }
    val reasoning = remember(items) {
        items.mapNotNull {
            if (it.body.string("kind") == "reasoning") {
                it.body.string("text")?.takeIf(String::isNotBlank)
            } else {
                null
            }
        }
    }
    val decisions = remember(items) {
        items.filter {
            it.body.string("kind") == "question" && it.body["answer"]?.toString()?.takeIf { a -> a != "null" } != null
        }
    }
    val fileEdits = remember(items, work) { work.edits.map(items::get) }
    val railItems = remember(items) {
        items.filter { it.body.string("kind") in setOf("tool", "text", "question") }
    }
    val touched = remember(items, work) { work.touched.mapNotNull { items[it].targetRef() } }
    val marks = remember(items, work) { work.marks.mapNotNull { items[it].targetRef() } }
    val needsCatalog = touched.isNotEmpty() || TrailPart.STEPS in parts
    val sessions = if (needsCatalog) model.sessions.state.collectAsStateWithLifecycle().value.sessions else emptyList()
    val projects = if (needsCatalog) model.projects.state.collectAsStateWithLifecycle().value.projects else emptyList()

    val matched = findTarget?.let { target -> items.firstOrNull { it.id == target } }
    fun found(kind: String) = matched?.takeIf { it.body.string("kind") == kind }?.id
    LaunchedEffect(matched?.id) {
        if (matched == null) return@LaunchedEffect
        parts.find(
            when (matched.body.string("kind")) {
                "reasoning" -> TrailPart.THOUGHTS
                "question" -> TrailPart.DECISIONS
                else -> TrailPart.RAIL
            }
        )
    }

    Column(Modifier.fillMaxWidth()) {
        TrailHeader(parts, work.failed, if (work.running) 0L else work.seconds * 1000L) {
            if (marks.isNotEmpty()) {
                Row(horizontalArrangement = Arrangement.spacedBy((-4).dp)) {
                    marks.forEach { ref ->
                        DosiMiniMark(ref, sessions, projects)
                    }
                }
                Spacer(Modifier.width(6.dp))
            }
            if (work.summary != null) {
                KodosiSpinner(Modifier.size(12.dp))
                Spacer(Modifier.width(6.dp))
                TrailSummary(work.summary, colors.ink)
            } else {
                TrailSummary(trailSummary(tools.size, decisions.size, reasoning.isNotEmpty()), colors.inkMuted)
            }
        }

        val hasChips = work.failed > 0 || reasoning.isNotEmpty() || touched.isNotEmpty() ||
            decisions.isNotEmpty() || fileEdits.isNotEmpty()
        val showRail = !hasChips || TrailPart.RAIL in parts
        Unfolding(TrailPart.STEPS in parts, still = findTarget != null) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (hasChips) {
                    TrailChips(
                        parts,
                        work.failed,
                        failure = { tools.firstOrNull { it.body.string("status") == "failed" }?.id },
                        hasThoughts = reasoning.isNotEmpty(),
                        steps = if (tools.isEmpty()) railItems.size else tools.size
                    ) {
                        touched.forEach { ref ->
                            DosiTargetChip(ref, sessions, projects) { openTarget(ref.kind, ref.value) }
                        }
                        if (decisions.isNotEmpty()) {
                            TrailChip(
                                label = pluralStringResource(R.plurals.chat_decisions, decisions.size, decisions.size),
                                active = TrailPart.DECISIONS in parts,
                                lead = { AppIcon(AppSymbol.CHECK, Modifier.size(11.dp), tint = colors.ready) }
                            ) { parts.toggle(TrailPart.DECISIONS) }
                        }
                        if (fileEdits.isNotEmpty()) {
                            TrailChip(
                                label = pluralStringResource(
                                    R.plurals.chat_changed_files,
                                    fileEdits.size,
                                    fileEdits.size
                                )
                                    .replaceFirstChar { it.titlecase() },
                                active = TrailPart.FILES in parts
                            ) { parts.toggle(TrailPart.FILES) }
                        }
                    }
                }

                if (TrailPart.THOUGHTS in parts && reasoning.isNotEmpty()) {
                    TrailThoughts(reasoning, found("reasoning"))
                }

                if (TrailPart.DECISIONS in parts && decisions.isNotEmpty()) {
                    Column(
                        Modifier.fillMaxWidth().stepMatch(found("question"))
                            .clip(RoundedCornerShape(8.dp))
                            .background(colors.well)
                            .padding(10.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        val notAnswered = stringResource(R.string.dosi_not_answered)
                        decisions.forEach { item ->
                            val q = item.body.string("question").orEmpty()
                            val ans = item.body.strings("answer")
                            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(q, style = KodosiType.caption, color = colors.inkFaint)
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                                ) {
                                    AppIcon(
                                        if (ans.isNotEmpty()) AppSymbol.CHECK else AppSymbol.EMPTY,
                                        Modifier.size(10.dp),
                                        tint = if (ans.isNotEmpty()) colors.ready else colors.inkFaint
                                    )
                                    Text(
                                        if (ans.isNotEmpty()) ans.joinToString(", ") else notAnswered,
                                        style = KodosiType.footnote,
                                        color = colors.ink
                                    )
                                }
                            }
                        }
                    }
                }

                if (TrailPart.FILES in parts && fileEdits.isNotEmpty()) {
                    Column(
                        Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(colors.well)
                            .padding(10.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp)
                    ) {
                        fileEdits.forEach { item ->
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp)
                            ) {
                                AppIcon(
                                    if (item.body.string("action") == "write") AppSymbol.COMPOSE else AppSymbol.PENCIL,
                                    Modifier.size(11.dp),
                                    tint = colors.inkFaint
                                )
                                Text(
                                    item.targetRef()?.value ?: item.words,
                                    style = ChatType.monoCaption,
                                    color = colors.ink,
                                    maxLines = 1,
                                    overflow = TextOverflow.StartEllipsis
                                )
                            }
                        }
                    }
                }

                if (showRail && railItems.isNotEmpty()) {
                    TrailRail {
                        railItems.forEach { item ->
                            key(item.id) {
                                DosiStepLine(
                                    item = item,
                                    sessions = sessions,
                                    projects = projects,
                                    showAttention = item.id == parts.attention,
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
private fun DosiMiniMark(ref: DosiTargetRef, sessions: List<RuntimeSession>, projects: List<Project>) {
    val colors = KodosiTheme.colors
    val size = 15.dp
    val shape = RoundedCornerShape(size * 0.3f)
    val session = if (ref.kind == "terminal") sessions.matchSession(ref.value) else null
    Box(
        Modifier.size(size)
            .border(1.5.dp, colors.surface, shape)
            .clip(shape),
        contentAlignment = Alignment.Center
    ) {
        when {
            session != null -> AgentMark(session.agent, size, account = session.programAccount)

            ref.kind == "project" -> ProjectMark(projects.matchProject(ref.value)?.id ?: ref.value, size)

            else -> Box(Modifier.size(size).background(colors.lifted), contentAlignment = Alignment.Center) {
                AppIcon(targetSymbol(ref.kind) ?: AppSymbol.TOOLS, Modifier.size(10.dp), tint = colors.inkMuted)
            }
        }
    }
}

@Composable
private fun DosiTargetChip(
    ref: DosiTargetRef,
    sessions: List<RuntimeSession>,
    projects: List<Project>,
    onClick: () -> Unit
) {
    val colors = KodosiTheme.colors
    val session = if (ref.kind == "terminal") sessions.matchSession(ref.value) else null
    val project = if (ref.kind == "project") projects.matchProject(ref.value) else null
    TrailChip(
        session?.name ?: project?.name ?: ref.value,
        lead = {
            when {
                session != null -> AgentMark(session.agent, 14.dp, account = session.programAccount)
                ref.kind == "terminal" -> AppIcon(AppSymbol.TERMINAL, Modifier.size(12.dp), tint = colors.inkMuted)
                ref.kind == "project" -> ProjectMark(project?.id ?: ref.value, 14.dp)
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
    val kind = item.body.string("kind")
    when (kind) {
        "tool" -> {
            val status = item.body.string("status")
            val output = item.body.string("output")?.takeIf(String::isNotBlank)
            val ref = item.targetRef()
            val canOpen =
                onCanvas(item) || ref?.kind in setOf("terminal", "project", "terminals", "projects", "url")
            TrailStep(
                item.id,
                item.words,
                ChatType.monoCaption,
                lit = status == "running",
                hold = hold,
                badge = { DosiRailBadge(item, ref, status == "failed", sessions, projects) },
                failed = status == "failed",
                match = item.id.takeIf { found },
                reveal = item.id.takeIf { showAttention || found },
                state = { if (status == "running") KodosiSpinner(Modifier.size(12.dp)) },
                place = ref?.value.orEmpty().ifBlank { item.words },
                open = if (canOpen) {
                    { open(item) }
                } else {
                    null
                },
                details = output?.let { words ->
                    {
                        Box(
                            Modifier.fillMaxWidth()
                                .padding(start = 32.dp, bottom = 6.dp)
                                .clip(RoundedCornerShape(8.dp))
                                .background(colors.well)
                                .padding(10.dp)
                        ) {
                            SelectableWords(words)
                        }
                    }
                }
            )
        }

        "text" -> {
            val words = item.body.string("text").orEmpty()
            if (words.isNotBlank()) {
                SelectionContainer {
                    Text(
                        words,
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        modifier = Modifier.padding(start = 32.dp, top = 4.dp, bottom = 4.dp)
                            .stepMatch(item.id.takeIf { found })
                    )
                }
            }
        }

        "question" -> {
            val q = item.body.string("question").orEmpty()
            val ans = item.body.strings("answer")
            val notAnswered = stringResource(R.string.dosi_not_answered)
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                RailBadge(if (ans.isNotEmpty()) AppSymbol.CHECK else AppSymbol.EMPTY)
                Spacer(Modifier.width(8.dp))
                Text(
                    "$q → ${if (ans.isNotEmpty()) ans.joinToString(", ") else notAnswered}",
                    style = KodosiType.footnote,
                    color = colors.inkMuted,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun DosiRailBadge(
    item: DosiItem,
    ref: DosiTargetRef?,
    failed: Boolean,
    sessions: List<RuntimeSession>,
    projects: List<Project>
) {
    val session = if (!failed && ref?.kind == "terminal") sessions.matchSession(ref.value) else null
    val project = if (!failed && ref?.kind == "project") projects.matchProject(ref.value) else null
    when {
        session != null -> RailBadge { AgentMark(session.agent, 20.dp, account = session.programAccount) }
        project != null -> RailBadge { ProjectMark(project.id, 20.dp) }
        else -> RailBadge(item.toolSymbol(ref?.kind), StatusForm.FAILED.takeIf { failed })
    }
}

@Composable
internal fun DosiNoticeView(tone: String, text: String?) {
    val colors = KodosiTheme.colors
    when (tone) {
        "stopped", "fresh" -> {
            val shape = RoundedCornerShape(50)
            Box(
                Modifier.raised(colors, shape, fill = colors.raised)
                    .padding(horizontal = 10.dp, vertical = 4.dp)
            ) {
                Text(
                    stringResource(if (tone == "fresh") R.string.dosi_fresh_start else R.string.chat_stopped),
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
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    AppIcon(
                        if (tone == "signIn") AppSymbol.KEY else AppSymbol.WARNING,
                        Modifier.size(14.dp),
                        tint = colors.caution,
                        solid = true
                    )
                    // An unsent message has no other title than its reason.
                    Text(
                        when (tone) {
                            "unsent" -> text.orEmpty()
                            "signIn" -> stringResource(R.string.dosi_sign_in)
                            else -> stringResource(R.string.dosi_stopped)
                        },
                        style = KodosiType.subhead,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink
                    )
                }
                if (tone != "unsent" && !text.isNullOrBlank()) {
                    SelectableWords(text)
                }
            }
        }
    }
}
