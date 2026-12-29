package com.kodosi.mobile.ui

import androidx.annotation.DrawableRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.RuntimeSession

enum class MarkActivity { ASLEEP, AWAKE, WORKING }

@Composable
fun agentLabel(kind: AgentKind): String = stringResource(kind.labelResource)

internal val AgentKind.labelResource: Int
    get() = when (this) {
        AgentKind.CLAUDE -> R.string.agent_claude
        AgentKind.CODEX -> R.string.agent_codex
        AgentKind.COPILOT -> R.string.agent_copilot
        AgentKind.CURSOR -> R.string.agent_cursor
        AgentKind.OPENCODE -> R.string.agent_opencode
        AgentKind.ANTIGRAVITY -> R.string.agent_antigravity
        AgentKind.SHELL -> R.string.agent_shell
    }

internal fun AgentKind.tint(account: Int? = null): Color {
    val shades = when (this) {
        AgentKind.CLAUDE -> listOf(0xFFD97757, 0xFFC4301C, 0xFFD38A0F, 0xFF6B3420, 0xFFC9456B)
        AgentKind.CODEX -> listOf(0xFF5F6B7A, 0xFF2E5A8C, 0xFF2F7D74, 0xFF3A3F4A, 0xFF6E5A7E)
        AgentKind.COPILOT -> listOf(0xFF8660D9, 0xFF4B3BB0, 0xFFB44BC8, 0xFF5A2F6E, 0xFF5B7BE0)
        AgentKind.CURSOR -> listOf(0xFF4E7C8C)
        AgentKind.OPENCODE -> listOf(0xFF6F6258)
        AgentKind.ANTIGRAVITY -> listOf(0xFF3D7F5A)
        AgentKind.SHELL -> listOf(0xFF54433A)
    }
    return Color(shades[(account?.takeIf { it > 0 } ?: 0) % shades.size])
}

@DrawableRes
internal fun AgentKind.glyph(): Int? = when (this) {
    AgentKind.CLAUDE -> R.drawable.provider_claude
    AgentKind.CODEX -> R.drawable.provider_codex
    AgentKind.COPILOT -> R.drawable.provider_copilot
    AgentKind.CURSOR -> R.drawable.provider_cursor
    AgentKind.OPENCODE -> R.drawable.provider_opencode
    AgentKind.ANTIGRAVITY -> R.drawable.provider_antigravity
    AgentKind.SHELL -> null
}

/** What runs in a session. A shell that works as root shows it. */
@Composable
fun AgentMark(
    session: RuntimeSession,
    size: Dp,
    modifier: Modifier = Modifier,
    activity: MarkActivity = MarkActivity.AWAKE
) = AgentMark(session.agent, size, modifier, session.programAccount, activity, session.context?.root == true)

@Composable
fun AgentMark(
    kind: AgentKind,
    size: Dp,
    modifier: Modifier = Modifier,
    account: Int? = null,
    activity: MarkActivity = MarkActivity.AWAKE,
    root: Boolean = false
) {
    val colors = KodosiTheme.colors
    val tint = kind.tint(account)
    val asleep = activity == MarkActivity.ASLEEP
    val shape = RoundedCornerShape(size * 0.3f)
    val fill = when {
        colors.paper -> SolidColor(if (asleep) lerp(colors.raised, tint, 0.22f) else tint)
        asleep -> Brush.linearGradient(listOf(lerp(colors.raised, tint, 0.14f), lerp(colors.raised, tint, 0.3f)))
        else -> Brush.linearGradient(listOf(lerp(tint, Color.White, 0.2f), tint, lerp(tint, Color.Black, 0.2f)))
    }
    val ink = if (asleep) lerp(tint, colors.ink, 0.35f) else Color.White
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .size(size)
            .shadow(if (asleep || colors.paper) 0.dp else size * 0.08f, shape)
            .background(fill, shape)
            .border(
                if (colors.paper) {
                    BorderStroke(1.dp, colors.hairline)
                } else {
                    BorderStroke(
                        0.75.dp,
                        Brush.linearGradient(listOf(Color.White.copy(alpha = 0.4f), Color.Transparent))
                    )
                },
                shape
            )
    ) {
        if (activity == MarkActivity.WORKING) WorkingLight(colors.glowOrange, size)
        val glyph = kind.glyph()
        if (glyph != null) {
            Icon(painterResource(glyph), contentDescription = null, tint = ink, modifier = Modifier.size(size * 0.6f))
        } else if (root) {
            SpacedRow(size * 0.05f) {
                val hash = DarkColors.caution.copy(alpha = if (asleep) 0.7f else 1f)
                AppIcon(AppSymbol.HASH, Modifier.size(size * 0.5f), tint = hash)
                Box(Modifier.size(size * 0.15f, size * 0.36f).background(ink, RoundedCornerShape(size * 0.03f)))
            }
        } else {
            AppIcon(AppSymbol.PROMPT, Modifier.size(size * 0.66f), tint = ink)
        }
    }
}

@Composable
fun HelperMarks(kind: AgentKind, count: Int, account: Int?) {
    val tint = kind.tint(account)
    val words = pluralStringResource(R.plurals.chat_helpers, count, count)
    Row(Modifier.semantics { contentDescription = words }, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        repeat(minOf(count, 3)) { Box(Modifier.size(6.dp).background(tint, RoundedCornerShape(2.dp))) }
    }
}
