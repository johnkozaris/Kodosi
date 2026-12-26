package com.kodosi.mobile.chat.thread

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatRelay
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.dock.FromNoteLine
import com.kodosi.mobile.chat.dock.MentionSessions
import com.kodosi.mobile.chat.dock.PersonSaid
import com.kodosi.mobile.chat.dock.tint
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.agentLabel
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.tint

/** What a person wrote here, this one or someone else in the same conversation. */
@Composable
internal fun Said(row: ChatRow.Person, terminals: MentionSessions, revealNote: Boolean, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val fill = if (row.mine) colors.lifted else colors.raised
    val writer = row.said.by.takeIf { !row.mine && row.opens }
    Column(
        Modifier.fillMaxWidth().padding(start = 48.dp, top = if (row.opens) 16.dp else 4.dp),
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        if (writer != null) {
            SpacedRow(5.dp) {
                Text(stringResource(R.string.chat_sent_by), style = KodosiType.caption, color = colors.inkFaint)
                PersonAvatar(writer.name, writer.id, 15.dp)
                Text(
                    writer.name,
                    style = KodosiType.caption,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.inkMuted,
                    maxLines = 1
                )
            }
        }
        MessageActions(
            row.said.text,
            hold,
            Modifier.widthIn(max = 640.dp).raised(colors, MineShape, fill = fill)
        ) {
            Box(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                PersonSaid(row.said, fill, terminals) { FromNoteLine(row.id, it, revealNote, hold) }
            }
        }
        if (row.closes && row.at > 0) {
            Text(ChatWords.time(row.at), style = KodosiType.caption, color = colors.inkFaint)
        }
    }
}

/** What came in from another agent or from a project, with who sent it. */
@Composable
internal fun Relayed(row: ChatRow.Person, relay: ChatRelay, terminals: MentionSessions, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val isAgent = relay.agentLabel.isNotEmpty() || relay.agent.isNotEmpty()
    val kind = remember(relay.agent, relay.agentLabel) {
        AgentKind.of(relay.agent.ifEmpty { relay.agentLabel })
    }
    val stripe = when {
        isAgent -> kind.tint(null)
        relay.project.isNotEmpty() -> colors.accent
        else -> colors.hairline
    }
    Column(
        Modifier.fillMaxWidth().padding(start = 32.dp, top = 16.dp),
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.End),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            if (isAgent) SentByAgent(relay, kind, terminals) else SentByPerson(relay)
            if (relay.project.isNotEmpty()) {
                RelayChip(relay.project, faint = true) { ProjectMark(relay.project, 13.dp) }
            }
            if (row.at > 0) RelayNote(ChatWords.time(row.at))
        }
        MessageActions(
            row.said.text,
            hold,
            Modifier.widthIn(max = 640.dp).raised(colors, MineShape, fill = colors.raised).stripe(stripe)
        ) {
            Column(
                Modifier.padding(start = 12.dp, end = 15.dp, top = 8.dp, bottom = 8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                if (relay.count > 1) {
                    Text(
                        pluralStringResource(R.plurals.chat_relay_batch, relay.count, relay.count, relay.project),
                        style = KodosiType.body,
                        fontWeight = FontWeight.Medium,
                        color = colors.ink
                    )
                    if (relay.person.isNotEmpty()) {
                        Text(relay.person, style = KodosiType.footnote, color = colors.inkMuted)
                    }
                } else {
                    PersonSaid(row.said, colors.raised, terminals)
                }
            }
        }
    }
}

@Composable
private fun SentByAgent(relay: ChatRelay, kind: AgentKind, terminals: MentionSessions) {
    val peer = remember(relay.sessionId, relay.session, terminals) {
        terminals.resolve(relay.session, relay.sessionId)
    }
    RelayNote(
        if (relay.person.isEmpty()) {
            stringResource(R.string.chat_sent_by_your)
        } else {
            stringResource(R.string.chat_sent_by_possessive, relay.person)
        }
    )
    RelayChip(
        (peer?.name ?: relay.session).ifEmpty { relay.agentLabel.ifEmpty { agentLabel(kind) } },
        open = peer?.let { { terminals.open(it.terminal) } }
    ) { AgentMark(kind, 13.dp) }
}

@Composable
private fun SentByPerson(relay: ChatRelay) {
    RelayNote(stringResource(R.string.chat_sent_by))
    if (relay.count > 1) return
    SpacedRow(5.dp, Modifier.heightIn(min = 24.dp)) {
        PersonAvatar(relay.person, relay.person, 15.dp)
        Text(
            relay.person,
            style = KodosiType.caption,
            fontWeight = FontWeight.SemiBold,
            color = KodosiTheme.colors.ink,
            maxLines = 1
        )
    }
}

/** A bar at the end of the message in the color of its sender. */
private fun Modifier.stripe(color: Color) = drawBehind {
    val bar = 3.dp.toPx()
    val insetX = 4.dp.toPx()
    val insetY = 8.dp.toPx()
    drawRoundRect(
        color = color,
        topLeft = Offset(size.width - insetX - bar, insetY),
        size = Size(bar, (size.height - insetY * 2).coerceAtLeast(0f)),
        cornerRadius = CornerRadius(bar / 2f, bar / 2f)
    )
}

@Composable
private fun RelayNote(text: String) {
    Box(Modifier.heightIn(min = 24.dp), contentAlignment = Alignment.Center) {
        Text(text, style = KodosiType.caption, color = KodosiTheme.colors.inkFaint)
    }
}

@Composable
private fun RelayChip(label: String, faint: Boolean = false, open: (() -> Unit)? = null, mark: @Composable () -> Unit) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(50)
    SpacedRow(
        5.dp,
        Modifier.heightIn(min = 24.dp)
            .raised(colors, shape, fill = colors.raised)
            .clip(shape)
            .then(if (open != null) Modifier.clickable(role = Role.Button, onClick = open) else Modifier)
            .padding(horizontal = 8.dp)
    ) {
        mark()
        Text(
            label,
            style = KodosiType.caption,
            fontWeight = if (faint) null else FontWeight.SemiBold,
            color = if (faint) colors.inkMuted else colors.ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        if (open != null) AppIcon(AppSymbol.OPEN, Modifier.size(10.dp), tint = colors.inkFaint)
    }
}

internal val MineShape = RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp, bottomStart = 14.dp, bottomEnd = 4.dp)
