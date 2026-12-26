package com.kodosi.mobile.projects

import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.AvatarStack
import com.kodosi.mobile.ui.DockItem
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.Fading
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SectionDock
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberLoading

/** The pages of a project, in the order of its dock. What there is to know about the project opens over them. */
private enum class ProjectPage(@param:StringRes val title: Int, val symbol: AppSymbol) {
    CHAT(R.string.chat, AppSymbol.CHATS),
    TASKS(R.string.tasks, AppSymbol.TASKS),
    SESSIONS(R.string.sessions, AppSymbol.TERMINAL),
    REPOSITORIES(R.string.repositories, AppSymbol.REPOSITORY)
}

/** A project: one page at a time, or on a wide screen its chat with another page beside it. */
@Composable
fun ProjectScreen(
    model: AppModel,
    projectId: String,
    back: () -> Unit,
    terminal: (String) -> Unit,
    start: (String) -> Unit
) {
    val projects by model.projects.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val project = projects.project(projectId)
    val snapshot = projects.snapshots[projectId]
    val members = project?.members
    var page by rememberSaveable(projectId) { mutableStateOf(ProjectPage.CHAT) }
    var beside by rememberSaveable(projectId) { mutableStateOf(ProjectPage.SESSIONS) }
    var info by rememberSaveable(projectId) { mutableStateOf(false) }
    val reading = key(projectId) { rememberLoading { model.projects.read(projectId) } }
    // What is here stays as it is, and the rest comes by itself. So only a page with nothing on it says why.
    val failure = reading.failure?.takeIf { snapshot == null }
    BackHandler(info) { info = false }
    val draw: @Composable (ProjectPage) -> Unit = draw@{ shown ->
        if (failure != null && shown != ProjectPage.SESSIONS) {
            NotLoaded(failure, reading::again)
            return@draw
        }
        when (shown) {
            ProjectPage.CHAT -> ProjectConversation(
                model,
                projectId,
                project,
                snapshot,
                reading,
                terminal
            )

            ProjectPage.TASKS -> ProjectTasks(model, projectId, snapshot, reading.busy)

            ProjectPage.SESSIONS -> ProjectSessions(model, projectId, terminal, start)

            ProjectPage.REPOSITORIES -> ProjectRepositories(model, projectId, snapshot, reading.busy)
        }
    }
    val waiting: (ProjectPage) -> Int = { shown ->
        when (shown) {
            ProjectPage.CHAT -> project?.newMessages ?: 0
            ProjectPage.TASKS -> snapshot?.tasks?.count { !it.closed } ?: 0
            ProjectPage.SESSIONS, ProjectPage.REPOSITORIES -> 0
        }
    }
    Column(Modifier.fillMaxSize().imePadding()) {
        ProjectHeader(
            projectId,
            project?.name ?: stringResource(R.string.projects),
            members,
            account.userId,
            back = { if (info) info = false else back() },
            info = { info = true }.takeUnless { info }
        )
        if (project == null && projects.loaded) {
            EmptyState(stringResource(R.string.project_unavailable))
            return@Column
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            if (maxWidth >= 720.dp && !info) {
                ChatBeside((maxWidth * 0.42f).coerceIn(340.dp, 480.dp), chat = { draw(ProjectPage.CHAT) }) {
                    PageDock(ProjectPage.entries - ProjectPage.CHAT, beside, waiting) { beside = it }
                    Fading(beside, Modifier.weight(1f)) { draw(it) }
                }
            } else {
                Column(Modifier.fillMaxSize()) {
                    Unfolding(!info) {
                        PageDock(ProjectPage.entries, page, waiting) {
                            page = it
                            if (it != ProjectPage.CHAT) beside = it
                        }
                    }
                    Fading(page.takeUnless { info }, Modifier.weight(1f)) { shown ->
                        if (shown == null) ProjectInfo(model, projectId, back) else draw(shown)
                    }
                }
            }
        }
    }
}

@Composable
private fun NotLoaded(why: String, again: () -> Unit) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        EmptyState(stringResource(R.string.did_not_load), why, AppSymbol.OFFLINE) {
            KodosiButton(stringResource(R.string.try_again), again)
        }
    }
}

/** The project's mark and name, how many people are in it, and the way to what there is to know about it. */
@Composable
private fun ProjectHeader(
    projectId: String,
    name: String,
    members: List<ProjectMember>?,
    own: String?,
    back: () -> Unit,
    info: (() -> Unit)?
) {
    PageHeader(name, back, titleContent = {
        SpacedRow(9.dp) {
            ProjectMark(projectId, 28.dp)
            Column {
                Crossfade(name, animationSpec = fade(), label = "name") {
                    OneLine(it, KodosiType.headline, KodosiTheme.colors.ink)
                }
                MemberCount(members?.size)
            }
        }
    }, actions = {
        if (info != null) {
            AvatarStack(members.orEmpty().map { it.person }, 22.dp, ring = KodosiTheme.colors.ground, own = own)
            ActionIcon(AppSymbol.INFO, R.string.project_info, info)
        }
    })
}

@Composable
private fun MemberCount(count: Int?) {
    val shown by animateFloatAsState(if (count != null) 1f else 0f, fade(), label = "members")
    SpacedRow(4.dp, Modifier.graphicsLayer { alpha = shown }) {
        AppIcon(AppSymbol.LOCK, Modifier.size(9.dp), tint = KodosiTheme.colors.inkFaint, solid = true)
        Text(
            count?.let { pluralStringResource(R.plurals.member_count, it, it) }.orEmpty(),
            style = KodosiType.caption,
            color = KodosiTheme.colors.inkFaint
        )
    }
}

/** The dock with [pages], each with how much waits in it. */
@Composable
private fun PageDock(
    pages: List<ProjectPage>,
    shown: ProjectPage,
    waiting: (ProjectPage) -> Int,
    show: (ProjectPage) -> Unit
) {
    SectionDock(
        pages.map { DockItem(stringResource(it.title), it.symbol, waiting(it)) },
        pages.indexOf(shown)
    ) { show(pages[it]) }
}

/** A wide screen: the chat on a sheet of its own, and the other page beside it. */
@Composable
private fun ChatBeside(width: Dp, chat: @Composable () -> Unit, page: @Composable ColumnScope.() -> Unit) {
    val sheet = RoundedCornerShape(Radius.xl)
    Row(
        Modifier.fillMaxSize().padding(end = 12.dp, bottom = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        Column(Modifier.weight(1f), content = page)
        Column(
            Modifier.width(width).fillMaxHeight()
                .raised(KodosiTheme.colors, sheet, fill = KodosiTheme.colors.sheet)
                .clip(sheet)
        ) { chat() }
    }
}
