package com.kodosi.mobile.chat.thread

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatFile
import com.kodosi.mobile.chat.ChatMention
import com.kodosi.mobile.chat.ChatPeer
import com.kodosi.mobile.chat.FromNote
import com.kodosi.mobile.chat.pictures.MessagePictures
import com.kodosi.mobile.chat.prose.LocalChatProse
import com.kodosi.mobile.chat.prose.ProseRun
import com.kodosi.mobile.chat.prose.appendRun
import com.kodosi.mobile.chat.steps.WorkChevron
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.tint

internal class MentionSessions(
    private val peers: List<ChatPeer>,
    private val sessions: Set<String>,
    val open: (String) -> Unit
) {
    fun resolve(name: String, sessionId: String? = null): ChatPeer? {
        val peer = when {
            sessionId != null -> peers.singleOrNull { it.terminal == sessionId }
            name.isBlank() -> null
            else -> peers.singleOrNull { it.name.equals(name, ignoreCase = true) }
        }
        return peer?.takeIf { it.terminal in sessions }
    }
}

@Immutable
internal data class MentionTarget(val names: List<String>, val ink: Color, val session: String? = null)

/** All that stands in a message of a person. */
@Composable
internal fun PersonSaid(
    row: ChatRow.Person,
    fill: Color,
    terminals: MentionSessions,
    revealNote: Boolean,
    hold: () -> Unit
) {
    val person = row.said
    val colors = KodosiTheme.colors
    val targets = remember(person.mentions, terminals, colors) {
        person.mentions.map { mention ->
            val kind = AgentKind.of(mention.agent)
            val ink = if (kind.isAgent) lerp(kind.tint(), colors.ink, 0.2f) else colors.inkMuted
            MentionTarget(listOf(mention.name), ink, terminals.resolve(mention.name)?.terminal)
        }
    }
    val handoff = person.handoff
    if (handoff == null && person.fromNote == null && person.pictures.isEmpty() && person.files.isEmpty()) {
        PersonWords(person.text, targets, fill, open = terminals.open)
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (handoff != null) HandOffLine(handoff)
        if (person.pictures.isNotEmpty()) MessagePictures(person.pictures, fill)
        if (person.text.isNotEmpty()) PersonWords(person.text, targets, fill, open = terminals.open)
        person.fromNote?.let { FromNoteLine(row.id, it, revealNote, hold) }
        if (person.files.isNotEmpty()) FileTiles(person.files, fill)
    }
}

@Composable
internal fun PersonWords(
    text: String,
    targets: List<MentionTarget>,
    fill: Color,
    modifier: Modifier = Modifier,
    open: (String) -> Unit = {}
) {
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    val opening by rememberUpdatedState(open)
    val names = remember(targets) { targets.map { it.names } }
    val cache = LocalChatProse.current
    val runs = remember(cache, text, names) { cache.runs(text, names) }
    val shown = remember(runs, targets, fill, colors, links) {
        mentionChips(runs, targets, fill, colors, links) { opening(it) }
    }
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    PassageText(
        shown.words,
        modifier.drawBehind { layout?.let { laidOut -> shown.chips.forEach { drawChip(laidOut, it) } } },
        style = KodosiType.body,
        color = colors.ink,
        onTextLayout = { layout = it }
    )
}

private class Chip(val start: Int, val end: Int, val fill: Color)

private const val MOST_CHIPS = 256

private class MentionChips(val words: AnnotatedString, val chips: List<Chip>)

private fun mentionChips(
    runs: List<ProseRun>,
    targets: List<MentionTarget>,
    fill: Color,
    colors: KodosiColors,
    links: LinkOpener,
    open: (String) -> Unit
): MentionChips {
    val chips = mutableListOf<Chip>()
    val words = buildAnnotatedString {
        for (run in runs) {
            val target = run.mention?.let(targets::getOrNull)
            if (target == null) {
                appendRun(run, colors, links)
                continue
            }
            val start = length
            val style = SpanStyle(color = target.ink, fontWeight = FontWeight.SemiBold)
            val session = target.session
            if (session == null) {
                withStyle(style) { append(run.text) }
            } else {
                withLink(LinkAnnotation.Clickable(session, TextLinkStyles(style)) { open(session) }) {
                    append(run.text)
                }
            }
            if (chips.size < MOST_CHIPS) chips += Chip(start, length, lerp(fill, target.ink, 0.18f))
        }
    }
    return MentionChips(words, chips)
}

private fun DrawScope.drawChip(layout: TextLayoutResult, chip: Chip) {
    val reach = 3.dp.toPx()
    val inset = 1.dp.toPx()
    val radius = CornerRadius(5.dp.toPx())
    val first = layout.getLineForOffset(chip.start)
    val last = layout.getLineForOffset(chip.end - 1)
    for (line in first..last) {
        val left = if (line == first) layout.getBoundingBox(chip.start).left else layout.getLineLeft(line)
        val right = if (line == last) layout.getBoundingBox(chip.end - 1).right else layout.getLineRight(line)
        val top = layout.getLineTop(line) + inset
        val bottom = layout.getLineBottom(line) - inset
        drawRoundRect(chip.fill, Offset(left - reach, top), Size(right - left + 2 * reach, bottom - top), radius)
    }
}

@Composable
private fun HandOffLine(handoff: ChatMention) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        AgentMark(AgentKind.of(handoff.agent), 18.dp)
        Spacer(Modifier.width(8.dp))
        Text(handOffWords(handoff.name), style = KodosiType.body, color = KodosiTheme.colors.ink)
    }
}

/** The note that a question is about: one quiet line below the words, which opens what is written there. */
@Composable
internal fun FromNoteLine(id: String, note: FromNote, reveal: Boolean, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    var open by rememberSaveable(id) { mutableStateOf(false) }
    LaunchedEffect(reveal) { if (reveal) open = true }
    val opens = Modifier.toggleable(value = open, role = Role.Button) {
        hold()
        open = it
    }
    Column {
        SpacedRow(6.dp, (if (note.text.isEmpty()) Modifier else opens).heightIn(min = 32.dp)) {
            AppIcon(AppSymbol.NOTES, Modifier.size(12.dp), tint = colors.inkMuted)
            Text(
                namedIn(stringResource(R.string.chat_from_note, NAME_SLOT), note.name),
                Modifier.weight(1f, fill = false),
                style = KodosiType.footnote,
                color = colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (note.text.isNotEmpty()) WorkChevron(open, 9.dp)
        }
        if (open) {
            val hairline = colors.hairline
            PassageText(
                remember(note.text) { AnnotatedString(note.text) },
                Modifier
                    .drawBehind {
                        drawLine(hairline, Offset(4.dp.toPx(), 0f), Offset(4.dp.toPx(), size.height), 1.dp.toPx())
                    }
                    .padding(start = 14.dp),
                style = KodosiType.footnote,
                color = colors.inkMuted
            )
        }
    }
}

@Composable
internal fun handOffWords(name: String): AnnotatedString =
    namedIn(stringResource(R.string.chat_hand_off_from, NAME_SLOT), name)

/** The words with this name in its place. */
@Composable
private fun namedIn(words: String, name: String): AnnotatedString = remember(words, name) {
    val at = words.indexOf(NAME_SLOT)
    buildAnnotatedString {
        if (at < 0) {
            append(words)
        } else {
            append(words.substring(0, at))
            withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(name) }
            append(words.substring(at + NAME_SLOT.length))
        }
    }
}

private const val NAME_SLOT = "￼"

private val Tile = 24.dp
private val FileTileWidth = 180.dp

@Composable
internal fun FileTiles(files: List<ChatFile>, fill: Color) {
    val colors = KodosiTheme.colors
    FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        files.forEach { file ->
            SpacedRow(
                4.dp,
                Modifier.heightIn(min = Tile).widthIn(max = FileTileWidth)
                    .background(lerp(fill, colors.ink, 0.08f), RoundedCornerShape(Radius.xs))
                    .padding(start = 5.dp, end = 7.dp)
            ) {
                AppIcon(AppSymbol.FILE, Modifier.size(13.dp), tint = colors.inkMuted)
                OneLine(file.name, KodosiType.caption, colors.inkMuted, cut = TextOverflow.MiddleEllipsis)
            }
        }
    }
}
