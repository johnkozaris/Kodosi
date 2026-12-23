package com.kodosi.mobile.chat

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.SessionSign
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.fade

private enum class WorkMark(val sign: SessionSign?) {
    DONE(null),
    QUIET(null),
    FAILED(SessionSign.FAILED),
    ASKING(SessionSign.QUESTION)
}

internal sealed interface TrailRailEntry {
    val key: String

    data class Item(val item: ChatItem) : TrailRailEntry {
        override val key: String get() = item.id
    }

    data class FileBatch(override val key: String, val items: List<ChatItem>, val files: List<ChangedFileEntry>) :
        TrailRailEntry {
        val added: Int get() = files.sumOf { it.added }
        val removed: Int get() = files.sumOf { it.removed }
    }
}

private fun rail(items: List<ChatItem>, batches: List<ChatSpan>): List<TrailRailEntry> = buildList {
    var first = 0
    fun steps(end: Int) {
        for (i in first until end) {
            if (items[i].body is ChatBody.Tool) add(TrailRailEntry.Item(items[i]))
        }
    }
    for ((start, end) in batches) {
        if (start !in first until end || end > items.size) continue
        steps(start)
        val group = items.subList(start, end)
        add(TrailRailEntry.FileBatch("files.${group.first().id}", group, changedFilesIn(group)))
        first = end
    }
    steps(items.size)
}

private val ChatToolState.mark: WorkMark
    get() = when (this) {
        ChatToolState.DONE -> WorkMark.DONE
        ChatToolState.FAILED -> WorkMark.FAILED
        ChatToolState.ASKING -> WorkMark.ASKING
        else -> WorkMark.QUIET
    }

private val ChatTool.mark: WorkMark
    get() = (detail as? ChatToolDetail.Agent)?.children
        ?.fold(state.mark) { mark, child -> maxOf(mark, child.state.mark) } ?: state.mark

@Composable
internal fun ChatWork(items: List<ChatItem>, trail: ChatTrail, findHit: ChatFindHit? = null, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val parts = rememberTrail(items.first().id, hold)
    val open = TrailPart.STEPS in parts

    val match = findHit?.let { hit -> items.firstOrNull { it.id == hit.targetId } }
    LaunchedEffect(match?.id) {
        if (match != null) parts.find(if (match.body is ChatBody.Reasoning) TrailPart.THOUGHTS else TrailPart.RAIL)
    }

    val thoughtOnly = trail.steps == 0
    Column {
        TrailHeader(parts, trail.failed, trail.ms) {
            if (trail.asking) {
                StatusSign(SessionSign.QUESTION, 11.dp, Modifier.clearAndSetSemantics {})
                Spacer(Modifier.width(6.dp))
                TrailSummary(stringResource(R.string.sign_question), colors.accent)
            } else {
                TrailSummary(trailSummary(trail.steps, trail.decisions, thoughtOnly), colors.inkFaint)
            }
        }

        val reasoning = remember(items, open) {
            if (open) items.mapNotNull { (it.body as? ChatBody.Reasoning)?.text } else emptyList()
        }
        val changedFiles = remember(items, open) {
            if (open) changedFilesIn(items) else emptyList()
        }
        val hasChips = trail.failed > 0 || reasoning.isNotEmpty() || changedFiles.isNotEmpty() || trail.helpers > 0
        val showRail = !hasChips || TrailPart.RAIL in parts
        WorkPictures(items, showReferences = !open || !showRail)
        Unfolding(open, still = match != null) {
            val railEntries = remember(items, trail.batches) { rail(items, trail.batches) }
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (hasChips && !thoughtOnly) {
                    TrailChips(
                        parts,
                        trail.failed,
                        failure = {
                            items.firstOrNull {
                                val tool = (it.body as? ChatBody.Tool)?.tool
                                tool != null && tool.mark == WorkMark.FAILED && shows(tool)
                            }?.id
                        },
                        hasThoughts = reasoning.isNotEmpty(),
                        steps = trail.steps
                    ) {
                        if (changedFiles.isNotEmpty()) {
                            val fileLabel = if (changedFiles.size == 1) {
                                changedFiles.first().fileName
                            } else {
                                pluralStringResource(R.plurals.chat_changed_files, changedFiles.size, changedFiles.size)
                                    .replaceFirstChar { it.titlecase() }
                            }
                            TrailChip(
                                label = fileLabel,
                                active = TrailPart.FILES in parts,
                                extra = {
                                    LineCounts(
                                        changedFiles.sumOf { it.added },
                                        changedFiles.sumOf { it.removed }
                                    )
                                }
                            ) { parts.toggle(TrailPart.FILES) }
                        }
                        if (trail.helpers > 0) {
                            TrailChip(
                                pluralStringResource(R.plurals.chat_helpers_count, trail.helpers, trail.helpers)
                            ) {
                                parts.show(
                                    items.firstOrNull {
                                        (it.body as? ChatBody.Tool)?.tool?.kind == ChatToolKind.AGENT
                                    }?.id
                                )
                            }
                        }
                    }
                }

                if ((thoughtOnly || TrailPart.THOUGHTS in parts) && reasoning.isNotEmpty()) {
                    TrailThoughts(reasoning, match?.takeIf { it.body is ChatBody.Reasoning }?.id)
                }

                if (TrailPart.FILES in parts && changedFiles.isNotEmpty()) {
                    ChangedFilesExplorer(changedFiles, findHit?.filePath, hold)
                }

                if (showRail && railEntries.isNotEmpty()) {
                    val shown = remember { railEntries.map { it.key }.toSet() }
                    val fading = fade<Float>()
                    val sizing = fade<IntSize>()
                    TrailRail {
                        railEntries.forEach { entry ->
                            key(entry.key) {
                                AnimatedVisibility(
                                    remember {
                                        MutableTransitionState(entry.key in shown).apply { targetState = true }
                                    },
                                    enter = fadeIn(fading) + expandVertically(sizing)
                                ) {
                                    when (entry) {
                                        is TrailRailEntry.Item -> ChatStepLine(
                                            entry.item,
                                            hold,
                                            showAttention = entry.item.id == parts.attention,
                                            selected = entry.item.id == findHit?.targetId
                                        )

                                        is TrailRailEntry.FileBatch -> ChatFileBatchLine(
                                            entry,
                                            match = findHit?.takeIf { hit ->
                                                entry.items.any { it.id == hit.targetId }
                                            },
                                            hold = hold
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ChatFileBatchLine(batch: TrailRailEntry.FileBatch, match: ChatFindHit?, hold: () -> Unit) {
    TrailStep(
        batch.key,
        pluralStringResource(R.plurals.chat_changed_files, batch.files.size, batch.files.size)
            .replaceFirstChar { it.titlecase() },
        KodosiType.footnote,
        lit = true,
        hold = hold,
        badge = { RailBadge(AppSymbol.PENCIL) },
        match = match?.targetId,
        reveal = match,
        state = { LineCounts(batch.added, batch.removed) },
        details = {
            Box(Modifier.padding(start = 32.dp)) { ChangedFilesExplorer(batch.files, match?.filePath, hold) }
        }
    )
}

@Composable
private fun ChatStepLine(item: ChatItem, hold: () -> Unit, showAttention: Boolean, selected: Boolean) {
    val tool = (item.body as? ChatBody.Tool)?.tool ?: return
    val sign = tool.mark.sign
    TrailStep(
        item.id,
        tool.words,
        if (ChatWords.monospaced(tool.kind)) ChatType.monoCaption else KodosiType.caption,
        lit = tool.state.isOpen,
        hold = hold,
        badge = { RailBadge(ChatWords.symbol(tool.kind), sign) },
        failed = sign == SessionSign.FAILED,
        match = item.id.takeIf { selected },
        reveal = item.id.takeIf { showAttention || selected },
        state = { if (sign == null) StepState(tool.state) },
        details = if (shows(tool)) {
            { StepDetail(item.id, tool, Modifier.padding(bottom = 8.dp)) }
        } else {
            null
        }
    )
}

@Composable
private fun StepState(state: ChatToolState) {
    val colors = KodosiTheme.colors
    when (state) {
        ChatToolState.DENIED ->
            Text(stringResource(R.string.chat_denied), style = KodosiType.caption, color = colors.inkFaint)

        ChatToolState.STOPPED ->
            Text(stringResource(R.string.chat_stopped_step), style = KodosiType.caption, color = colors.inkFaint)

        else -> Unit
    }
}
