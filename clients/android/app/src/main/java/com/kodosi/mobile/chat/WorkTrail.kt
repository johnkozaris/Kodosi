package com.kodosi.mobile.chat

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy

internal enum class TrailPart { STEPS, RAIL, THOUGHTS, DECISIONS, FILES }

/** What someone opened in one trail. */
@Stable
internal class TrailState(private val parts: MutableState<Set<String>>, private val hold: () -> Unit) {
    /** The step that someone asked for. */
    var attention by mutableStateOf<String?>(null)
        private set

    operator fun contains(part: TrailPart): Boolean = part.name in parts.value

    fun toggle(part: TrailPart) {
        hold()
        parts.value = if (part in this) parts.value - part.name else parts.value + part.name
    }

    fun show(step: String?) {
        hold()
        attention = step
        parts.value += TrailPart.RAIL.name
    }

    fun find(part: TrailPart) {
        attention = null
        parts.value += setOf(TrailPart.STEPS.name, part.name)
    }
}

@Composable
internal fun rememberTrail(key: String, hold: () -> Unit): TrailState {
    val parts = rememberSaveable(key) { mutableStateOf(emptySet<String>()) }
    val holding by rememberUpdatedState(hold)
    return remember(parts) { TrailState(parts) { holding() } }
}

@Composable
internal fun WorkChevron(open: Boolean, size: Dp = 8.dp) {
    val turn by animateFloatAsState(if (open) 90f else 0f, snappy(), label = "work chevron")
    AppIcon(
        AppSymbol.DISCLOSURE,
        Modifier.size(size).graphicsLayer { rotationZ = turn },
        tint = KodosiTheme.colors.inkFaint
    )
}

@Composable
private fun FailedDot() {
    Box(Modifier.size(6.dp).clip(CircleShape).background(KodosiTheme.colors.caution))
}

/** The row that stands for several steps. A tap shows them. */
@Composable
internal fun TrailHeader(trail: TrailState, failed: Int, ms: Long, label: @Composable RowScope.() -> Unit) {
    val colors = KodosiTheme.colors
    val open = TrailPart.STEPS in trail
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(
            remember { MutableInteractionSource() },
            indication = null,
            role = Role.Button,
            onClickLabel = stringResource(if (open) R.string.chat_hide_steps else R.string.chat_show_steps)
        ) { trail.toggle(TrailPart.STEPS) },
        verticalAlignment = Alignment.CenterVertically
    ) {
        WorkChevron(open, 9.dp)
        Spacer(Modifier.width(7.dp))
        label()
        if (failed > 0) {
            Spacer(Modifier.width(7.dp))
            FailedDot()
            Spacer(Modifier.width(5.dp))
            Text(
                pluralStringResource(R.plurals.chat_count_failed, failed, failed),
                style = KodosiType.footnote,
                color = colors.caution,
                maxLines = 1
            )
        }
        if (ms >= 1_000L) {
            Spacer(Modifier.width(6.dp))
            Text(ChatWords.duration(ms), style = KodosiType.footnote, color = colors.inkFaint, maxLines = 1)
        }
    }
}

@Composable
internal fun RowScope.TrailSummary(words: String, color: Color) {
    Text(
        words,
        Modifier.weight(1f, fill = false),
        style = KodosiType.footnote,
        color = color,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis
    )
}

@Composable
internal fun trailSummary(steps: Int, decisions: Int, thought: Boolean): String = when {
    steps == 0 && decisions == 0 && thought -> stringResource(R.string.chat_thought)

    decisions == 0 -> pluralStringResource(R.plurals.chat_steps, steps, steps)

    steps == 0 -> pluralStringResource(R.plurals.chat_decisions, decisions, decisions)

    else -> pluralStringResource(R.plurals.chat_steps, steps, steps) + ", " +
        pluralStringResource(R.plurals.chat_decisions, decisions, decisions)
}

/** The keys under the header: what failed, the thoughts, the trail's own [content], and all [steps]. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun TrailChips(
    trail: TrailState,
    failed: Int,
    failure: () -> String?,
    hasThoughts: Boolean,
    steps: Int,
    content: @Composable () -> Unit
) {
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        if (failed > 0) {
            TrailChip(
                label = pluralStringResource(R.plurals.chat_count_failed, failed, failed),
                caution = true
            ) { trail.show(failure()) }
        }
        if (hasThoughts) {
            TrailChip(stringResource(R.string.chat_thought), active = TrailPart.THOUGHTS in trail) {
                trail.toggle(TrailPart.THOUGHTS)
            }
        }
        content()
        if (steps > 0) TrailToggle(TrailPart.RAIL in trail, steps) { trail.toggle(TrailPart.RAIL) }
    }
}

@Composable
internal fun TrailChip(
    label: String,
    active: Boolean = false,
    caution: Boolean = false,
    lead: @Composable () -> Unit = {},
    extra: @Composable () -> Unit = {},
    onClick: () -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(50)
    Row(
        Modifier.heightIn(min = 36.dp)
            .raised(colors, shape, fill = if (active) colors.lifted else colors.raised)
            .clip(shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        if (caution) FailedDot()
        lead()
        Text(
            label,
            Modifier.weight(1f, fill = false),
            style = KodosiType.caption,
            color = when {
                caution -> colors.caution
                active -> colors.ink
                else -> colors.inkMuted
            },
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        extra()
    }
}

@Composable
private fun TrailToggle(open: Boolean, count: Int, toggle: () -> Unit) {
    val colors = KodosiTheme.colors
    Row(
        Modifier.heightIn(min = 36.dp).clip(RoundedCornerShape(50))
            .clickable(role = Role.Button, onClick = toggle)
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        Text(
            if (open) {
                stringResource(R.string.chat_hide_steps_short)
            } else {
                pluralStringResource(R.plurals.chat_all_steps, count, count)
            },
            style = KodosiType.caption,
            color = colors.inkFaint
        )
        WorkChevron(open)
    }
}

@Composable
internal fun TrailThoughts(reasoning: List<String>, match: String?) {
    val colors = KodosiTheme.colors
    Box(
        Modifier.fillMaxWidth().stepMatch(match)
            .heightIn(max = 160.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(colors.well)
            .verticalScroll(rememberScrollState())
            .padding(10.dp)
    ) {
        SelectionContainer {
            Text(reasoning.joinToString("\n\n"), style = KodosiType.footnote, color = colors.inkMuted)
        }
    }
}

@Composable
internal fun TrailRail(content: @Composable ColumnScope.() -> Unit) {
    val hairline = KodosiTheme.colors.hairline
    Column(
        Modifier.fillMaxWidth()
            .drawBehind {
                val top = 24.dp.toPx().coerceAtMost(size.height / 2f)
                val bottom = (size.height - 24.dp.toPx()).coerceAtLeast(top)
                if (bottom > top) {
                    drawLine(hairline, Offset(12.dp.toPx(), top), Offset(12.dp.toPx(), bottom), 1.dp.toPx())
                }
            }
            .padding(bottom = 4.dp),
        content = content
    )
}

/** A mark on the rail. Its edge hides the line behind it. */
@Composable
internal fun RailBadge(mark: @Composable () -> Unit) {
    Box(
        Modifier.size(24.dp).background(KodosiTheme.colors.surface, RoundedCornerShape(8.dp)),
        contentAlignment = Alignment.Center
    ) { mark() }
}

@Composable
internal fun RailBadge(symbol: AppSymbol, sign: StatusForm? = null) {
    val colors = KodosiTheme.colors
    RailBadge {
        Box(
            Modifier.size(20.dp).raised(colors, RoundedCornerShape(6.dp), fill = colors.raised),
            contentAlignment = Alignment.Center
        ) {
            if (sign != null) {
                StatusSign(sign, 10.dp)
            } else {
                AppIcon(symbol, Modifier.size(10.dp), tint = colors.inkMuted)
            }
        }
    }
}

/**
 * One step on the rail. A tap shows its details, or opens what it is about when it has none.
 * The details also show each time [reveal] changes to something other than null.
 */
@Composable
internal fun TrailStep(
    id: String,
    words: String,
    style: TextStyle,
    lit: Boolean,
    hold: () -> Unit,
    badge: @Composable () -> Unit,
    failed: Boolean = false,
    match: String? = null,
    reveal: Any? = null,
    state: @Composable () -> Unit = {},
    place: String = "",
    open: (() -> Unit)? = null,
    details: (@Composable () -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    val asked = reveal.takeIf { details != null }
    var expanded by rememberSaveable(id) { mutableStateOf(asked != null) }
    LaunchedEffect(asked) { if (asked != null) expanded = true }
    val tap = if (details == null) {
        open
    } else {
        {
            hold()
            expanded = !expanded
        }
    }
    Column {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).stepMatch(match).then(
                if (tap == null) {
                    Modifier
                } else {
                    Modifier.clickable(
                        remember { MutableInteractionSource() },
                        indication = null,
                        role = Role.Button,
                        onClick = tap
                    )
                }
            ),
            verticalAlignment = Alignment.CenterVertically
        ) {
            badge()
            Spacer(Modifier.width(8.dp))
            Text(
                words,
                style = style,
                color = if (lit || failed) colors.ink else colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis,
                modifier = Modifier.weight(1f)
            )
            Spacer(Modifier.width(6.dp))
            state()
            if (failed) {
                Spacer(Modifier.width(6.dp))
                FailedDot()
            }
            if (open != null) {
                Box(
                    Modifier.size(48.dp).clickable(role = Role.Button, onClick = open),
                    contentAlignment = Alignment.Center
                ) {
                    AppIcon(AppSymbol.OPEN, Modifier.size(12.dp), description = place, tint = colors.inkFaint)
                }
            }
            if (details != null) {
                Spacer(Modifier.width(8.dp))
                WorkChevron(expanded)
            }
        }
        if (details != null) Unfolding(expanded) { details() }
    }
}
