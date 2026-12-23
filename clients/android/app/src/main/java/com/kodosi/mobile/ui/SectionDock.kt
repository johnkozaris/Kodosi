package com.kodosi.mobile.ui

import androidx.compose.animation.animateBounds
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.LookaheadScope
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** A [faint] section holds nothing yet. [news] marks something unseen there. */
data class DockItem(
    val title: String,
    val symbol: AppSymbol,
    val count: Int = 0,
    val faint: Boolean = false,
    val news: Boolean = false
)

@Composable
fun SectionDock(items: List<DockItem>, selection: Int, select: (Int) -> Unit) {
    val colors = KodosiTheme.colors
    val key = Modifier.animateContentSize(snappy()).clip(CircleShape)
    Box(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center
    ) {
        PillTrack(items.map { it.title }, selection, select, faceHeight = 34.dp, key) { index, selected ->
            val item = items[index]
            if (item.news && !selected) {
                BreathingDot(colors.glowOrange, Modifier.align(Alignment.TopEnd).padding(top = 9.dp, end = 7.dp))
            }
            Row(
                Modifier.padding(horizontal = 14.dp).alpha(if (item.faint) 0.5f else 1f)
                    .semantics { if (item.count > 0) stateDescription = item.count.toString() },
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                AppIcon(
                    item.symbol,
                    Modifier.size(12.dp),
                    tint = if (selected) colors.accentStrong else colors.inkMuted,
                    solid = selected
                )
                if (selected) PillWords(item.title, colors.ink)
                if (item.count > 0) {
                    PillWords(item.count.toString(), if (selected) colors.inkMuted else colors.inkFaint)
                }
            }
        }
    }
}

data class SegmentOption(val title: String, val symbol: AppSymbol? = null)

@Composable
fun SegmentedPill(options: List<SegmentOption>, selection: Int, symbolic: Boolean = false, select: (Int) -> Unit) {
    val colors = KodosiTheme.colors
    PillTrack(options.map { it.title }, selection, select, faceHeight = 30.dp) { index, selected ->
        val option = options[index]
        val ink = if (selected) colors.ink else colors.inkMuted
        Row(
            Modifier.padding(horizontal = if (symbolic) 13.dp else 12.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            option.symbol?.let {
                AppIcon(it, Modifier.size(if (symbolic) 13.dp else 11.dp), tint = ink, solid = selected)
            }
            if (!symbolic) PillWords(option.title, ink)
        }
    }
}

@Composable
private fun PillWords(words: String, ink: Color) = Text(
    words,
    Modifier.clearAndSetSemantics {},
    style = KodosiType.footnote,
    color = ink,
    maxLines = 1,
    overflow = TextOverflow.Ellipsis
)

/** Keys side by side in a well, with a raised face under the chosen one. */
@Composable
private fun PillTrack(
    titles: List<String>,
    selection: Int,
    select: (Int) -> Unit,
    faceHeight: Dp,
    key: Modifier = Modifier,
    content: @Composable BoxScope.(index: Int, selected: Boolean) -> Unit
) {
    val colors = KodosiTheme.colors
    val haptics = LocalHapticFeedback.current
    Box {
        Box(
            Modifier.matchParentSize().padding(vertical = (48.dp - faceHeight - 6.dp) / 2).well(colors, CircleShape)
        )
        SlidingFace({ Box(it.raised(colors, CircleShape)) }) { face ->
            Row(
                Modifier.padding(horizontal = 3.dp).selectableGroup(),
                horizontalArrangement = Arrangement.spacedBy(2.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                titles.forEachIndexed { index, title ->
                    val selected = index == selection
                    Box(
                        Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp).then(key)
                            .selectable(selected, null, null, role = Role.Tab) {
                                if (!selected) haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
                                select(index)
                            }
                            .semantics { contentDescription = title },
                        contentAlignment = Alignment.Center
                    ) {
                        if (selected) face(Modifier.matchParentSize().padding(vertical = (48.dp - faceHeight) / 2))
                        content(index, selected)
                    }
                }
            }
        }
    }
}

/** A face that slides from the last chosen of a few things to the next one. */
@Composable
internal fun SlidingFace(
    face: @Composable (Modifier) -> Unit,
    content: @Composable (face: @Composable (Modifier) -> Unit) -> Unit
) {
    val reduced = reducedMotion()
    val moving = snappy<Rect>()
    val shown by rememberUpdatedState(face)
    LookaheadScope {
        val scope = this
        val sliding = remember { movableContentOf<Modifier> { modifier -> shown(modifier) } }
        content { place ->
            sliding(if (reduced) place else place.animateBounds(scope, boundsTransform = { _, _ -> moving }))
        }
    }
}
