package com.kodosi.mobile.chat

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy

@Composable
internal fun WorkChevron(open: Boolean, size: Dp = 8.dp) {
    val turn by animateFloatAsState(if (open) 90f else 0f, snappy(), label = "work chevron")
    AppIcon(
        AppSymbol.DISCLOSURE,
        Modifier.size(size).graphicsLayer { rotationZ = turn },
        tint = KodosiTheme.colors.inkFaint
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun TrailChips(
    failed: Int,
    hasThoughts: Boolean,
    thoughtOpen: Boolean,
    showFailure: () -> Unit,
    toggleThought: () -> Unit,
    content: @Composable () -> Unit
) {
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        if (failed > 0) {
            TrailChip(
                label = pluralStringResource(R.plurals.chat_count_failed, failed, failed),
                caution = true,
                onClick = showFailure
            )
        }
        if (hasThoughts) {
            TrailChip(label = stringResource(R.string.chat_thought), active = thoughtOpen, onClick = toggleThought)
        }
        content()
    }
}

@Composable
internal fun TrailChip(
    label: String,
    active: Boolean = false,
    caution: Boolean = false,
    readyIcon: AppSymbol? = null,
    added: String = "",
    removed: String = "",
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
        if (caution) Box(Modifier.size(6.dp).clip(CircleShape).background(colors.caution))
        if (readyIcon != null) AppIcon(readyIcon, Modifier.size(11.dp), tint = colors.ready)
        Text(
            label,
            style = KodosiType.caption,
            color = when {
                caution -> colors.caution
                active -> colors.ink
                else -> colors.inkMuted
            },
            maxLines = 1
        )
        if (added.isNotEmpty()) Text(added, style = ChatType.monoCaption, color = colors.ready)
        if (removed.isNotEmpty()) Text(removed, style = ChatType.monoCaption, color = colors.danger)
    }
}

@Composable
internal fun TrailToggle(open: Boolean, count: Int, modifier: Modifier) {
    val colors = KodosiTheme.colors
    Row(
        modifier,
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
internal fun TrailRail(center: Dp, content: @Composable ColumnScope.() -> Unit) {
    val hairline = KodosiTheme.colors.hairline
    Column(
        Modifier.fillMaxWidth()
            .drawBehind {
                val top = 24.dp.toPx().coerceAtMost(size.height / 2f)
                val bottom = (size.height - 24.dp.toPx()).coerceAtLeast(top)
                if (bottom > top) {
                    drawLine(hairline, Offset(center.toPx(), top), Offset(center.toPx(), bottom), 1.dp.toPx())
                }
            }
            .padding(bottom = 4.dp),
        content = content
    )
}
