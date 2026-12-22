package com.kodosi.mobile.sessions

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.Crossfade
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.machines.computerSymbol
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.HelperMarks
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalScreenRefresh
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.SegmentOption
import com.kodosi.mobile.ui.SegmentedPill
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.colors
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.launch

@Composable
internal fun SessionActions(
    model: AppModel,
    session: RuntimeSession,
    view: TerminalView?,
    back: () -> Unit,
    canvas: (String?) -> Unit,
    rename: () -> Unit,
    share: () -> Unit,
    close: () -> Unit,
    find: (() -> Unit)? = null
) {
    val scope = rememberCoroutineScope()
    var menu by remember { mutableStateOf(false) }
    Box {
        ActionIcon(AppSymbol.MENU, R.string.session_actions, { menu = true }, open = menu)
        KodosiMenu(menu, { menu = false }) {
            if (find != null) {
                KodosiMenuItem(text = { Text(stringResource(R.string.chat_find)) }, onClick = {
                    menu = false
                    find()
                })
            }
            if (session.canControl || session.canvas?.browser != null) {
                KodosiMenuItem(text = { Text(stringResource(R.string.wake_browser)) }, onClick = {
                    menu = false
                    canvas("browser")
                })
            }
            KodosiMenuItem(
                text = { Text(stringResource(if (session.isOwner) R.string.share_menu else R.string.sharing)) },
                onClick = {
                    menu = false
                    share()
                }
            )
            if (session.isOwner) {
                KodosiMenuItem(text = { Text(stringResource(R.string.rename)) }, onClick = {
                    menu = false
                    rename()
                })
                KodosiMenuItem(text = {
                    Text(stringResource(R.string.interrupt))
                }, enabled = session.canControl, onClick = {
                    menu = false
                    scope.launch { model.runAction { model.sessions.act("session.interrupt", session) } }
                })
                KodosiMenuItem(text = { Text(stringResource(R.string.close_session)) }, onClick = {
                    menu = false
                    close()
                })
                if (session.hostOffline) {
                    KodosiMenuItem(text = { Text(stringResource(R.string.hide_session)) }, onClick = {
                        menu = false
                        scope.launch {
                            model.runAction {
                                model.sessions.act("session.hide", session)
                                back()
                            }
                        }
                    })
                }
            } else {
                KodosiMenuItem(text = { Text(stringResource(R.string.leave_session)) }, onClick = {
                    menu = false
                    scope.launch {
                        model.runAction {
                            model.sessions.act("session.leave", session)
                            back()
                        }
                    }
                })
            }
            LocalScreenRefresh.current?.let { refresh ->
                KodosiMenuItem(text = { Text(stringResource(R.string.refresh_screen)) }, onClick = {
                    menu = false
                    refresh()
                })
            }
            if (view != null) {
                KodosiMenuItem(text = {
                    Text(stringResource(R.string.paste))
                }, enabled = session.canControl && view.canPaste, onClick = {
                    menu = false
                    view.pasteClipboard()
                })
                KodosiMenuItem(text = { Text(stringResource(R.string.select_text)) }, onClick = {
                    menu = false
                    view.selectAll()
                })
            }
        }
    }
}

@Composable
private fun <T : Any> NameSign(value: T?, label: String, content: @Composable (T) -> Unit) {
    val fading = fade<Float>()
    val pop = snappy<Float>()
    AnimatedContent(
        value,
        transitionSpec = {
            (fadeIn(fading) + scaleIn(pop, initialScale = 0.6f)) togetherWith
                (fadeOut(fading) + scaleOut(pop, targetScale = 0.6f)) using SizeTransform(clip = false)
        },
        contentKey = { it != null },
        label = label
    ) { shown ->
        if (shown != null) {
            Row {
                Spacer(Modifier.width(6.dp))
                content(shown)
            }
        }
    }
}

private sealed interface HeaderLine {
    data class Caption(val words: String, val color: Color) : HeaderLine

    data class Place(val host: String, val folder: String?, val system: String?) : HeaderLine
}

@Composable
internal fun SessionHeader(
    session: RuntimeSession,
    online: Boolean,
    retryConnection: () -> Unit,
    back: () -> Unit,
    rename: () -> Unit,
    showChanges: () -> Unit,
    system: String?
) {
    val colors = KodosiTheme.colors
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth().padding(end = 4.dp)
    ) {
        ActionIcon(AppSymbol.BACK, R.string.back, back)
        AgentMark(
            session.agent,
            24.dp,
            account = session.programAccount,
            activity = if (session.isWorking) MarkActivity.WORKING else MarkActivity.AWAKE
        )
        Spacer(Modifier.width(8.dp))
        Column(
            Modifier.weight(1f).heightIn(min = 48.dp).clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                enabled = session.isOwner,
                role = Role.Button,
                onClickLabel = stringResource(R.string.rename),
                onClick = rename
            ),
            verticalArrangement = Arrangement.Center
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Crossfade(session.name, Modifier.weight(1f, fill = false), fade(), label = "name") { name ->
                    Text(
                        name,
                        style = KodosiType.headline,
                        color = colors.ink,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                NameSign(session.helpers.takeIf { it > 0 }, "helpers") { count ->
                    HelperMarks(session.agent, count, account = session.programAccount)
                }
                NameSign(session.sign(), "sign") { sign -> StatusSign(sign, 13.dp) }
            }
            val line = if (session.unreachable(online)) {
                captionOf(session, online).let { (words, color) -> HeaderLine.Caption(words, color) }
            } else {
                val host = session.hostName ?: stringResource(R.string.remote_computer)
                HeaderLine.Place(
                    if (session.direct) "$host · ${stringResource(R.string.straight_connection)}" else host,
                    session.folderName,
                    system
                )
            }
            Crossfade(line, animationSpec = fade(), label = "line") { shown ->
                when (shown) {
                    is HeaderLine.Caption -> Text(
                        shown.words,
                        style = KodosiType.footnote,
                        color = shown.color,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )

                    is HeaderLine.Place -> Row(
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        AppIcon(computerSymbol(shown.system), Modifier.size(10.dp), tint = colors.inkFaint)
                        Text(
                            shown.host,
                            style = KodosiType.caption,
                            color = colors.inkFaint,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false)
                        )
                        shown.folder?.let {
                            AppIcon(AppSymbol.FORWARD, Modifier.size(7.dp), tint = colors.inkFaint)
                            AppIcon(AppSymbol.FOLDER, Modifier.size(10.dp))
                            Text(
                                it,
                                style = KodosiType.caption,
                                color = colors.inkMuted,
                                maxLines = 1,
                                overflow = TextOverflow.MiddleEllipsis,
                                modifier = Modifier.weight(1f, fill = false)
                            )
                        }
                    }
                }
            }
        }
        session.changes?.let { changes -> BranchChangesKey(changes, showChanges) }
        if (session.isConnected && session.unreachable(online)) {
            KodosiButton(stringResource(R.string.try_again), onClick = retryConnection, kind = ButtonKind.GHOST)
        }
    }
}

@Composable
internal fun FaceSwitch(chatting: Boolean, choose: (Boolean) -> Unit) {
    SegmentedPill(
        listOf(
            SegmentOption(stringResource(R.string.terminal), AppSymbol.TERMINAL),
            SegmentOption(stringResource(R.string.chat), AppSymbol.CHAT)
        ),
        if (chatting) 1 else 0,
        symbolic = true
    ) { choose(it == 1) }
}

@Composable
private fun BranchChangesKey(changes: BranchChanges, show: () -> Unit) {
    val description = stringResource(R.string.branch_changes, changes.added, changes.removed)
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .defaultMinSize(minHeight = 48.dp)
            .clickable(role = Role.Button, onClickLabel = stringResource(R.string.show_changes), onClick = show)
            .semantics { contentDescription = description }
            .padding(horizontal = 8.dp)
    ) {
        Text(
            "+${changes.added} \u2212${changes.removed}",
            style = KodosiType.caption,
            color = KodosiTheme.colors.inkMuted,
            maxLines = 1
        )
    }
}
