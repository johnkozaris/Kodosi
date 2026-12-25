package com.kodosi.mobile.dosi

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.chat.steps.RailBadge
import com.kodosi.mobile.chat.steps.TrailChip
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionSign
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.ProjectMark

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
internal class Named(val session: RuntimeSession?, val project: Project?)

internal fun DosiTarget.named(sessions: List<RuntimeSession>, projects: List<Project>) = Named(
    if (kind == DosiTarget.Kind.TERMINAL) sessions.matchSession(value) else null,
    if (kind == DosiTarget.Kind.PROJECT) projects.matchProject(value) else null
)

internal val Openable = setOf(
    DosiTarget.Kind.TERMINAL,
    DosiTarget.Kind.PROJECT,
    DosiTarget.Kind.TERMINALS,
    DosiTarget.Kind.PROJECTS,
    DosiTarget.Kind.URL
)

@Composable
internal fun DosiMiniMark(target: DosiTarget, named: Named) {
    val colors = KodosiTheme.colors
    val size = 15.dp
    val shape = RoundedCornerShape(size * 0.3f)
    Box(Modifier.size(size).border(1.5.dp, colors.surface, shape).clip(shape), contentAlignment = Alignment.Center) {
        when {
            named.session != null -> AgentMark(named.session, size)

            target.kind == DosiTarget.Kind.PROJECT -> ProjectMark(named.project?.id ?: target.value, size)

            else -> Box(Modifier.size(size).background(colors.lifted), contentAlignment = Alignment.Center) {
                AppIcon(target.kind.symbol ?: AppSymbol.TOOLS, Modifier.size(10.dp), tint = colors.inkMuted)
            }
        }
    }
}

@Composable
internal fun DosiTargetChip(target: DosiTarget, named: Named, onClick: () -> Unit) {
    val colors = KodosiTheme.colors
    TrailChip(
        named.session?.name ?: named.project?.name ?: target.value,
        lead = {
            when {
                named.session != null -> AgentMark(named.session, 14.dp)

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
internal fun DosiRailBadge(tool: DosiBody.Tool, named: Named?) {
    val failed = tool.status == DosiBody.Status.FAILED
    val session = named?.session
    val project = named?.project
    when {
        failed -> RailBadge(tool.symbol, SessionSign.FAILED)
        session != null -> RailBadge { AgentMark(session, 20.dp) }
        project != null -> RailBadge { ProjectMark(project.id, 20.dp) }
        else -> RailBadge(tool.symbol)
    }
}
