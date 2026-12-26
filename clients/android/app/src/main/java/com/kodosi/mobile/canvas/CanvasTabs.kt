package com.kodosi.mobile.canvas

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.FileIcon
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberTouch
import kotlinx.coroutines.flow.collectLatest

@Composable
internal fun CanvasTab(
    title: String,
    selected: Boolean,
    choose: () -> Unit,
    icon: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    close: (() -> Unit)?,
    @StringRes closeLabel: Int = R.string.close,
    actions: (() -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    val shape = RoundedCornerShape(Radius.xs)
    Box(
        modifier.widthIn(min = 80.dp, max = 220.dp)
            .defaultMinSize(minHeight = 48.dp)
            .combinedClickable(touch.source, null, enabled, role = Role.Tab, onLongClick = actions, onClick = choose)
            .semantics { this.selected = selected }
    ) {
        Box(
            Modifier.matchParentSize().padding(vertical = 5.dp).then(
                if (selected) {
                    Modifier.raised(colors, shape)
                } else {
                    Modifier.background(if (touch.lit) colors.ink.copy(alpha = 0.06f) else Color.Transparent, shape)
                }
            )
        )
        SpacedRow(6.dp, Modifier.defaultMinSize(minHeight = 48.dp).padding(start = 7.dp, end = 5.dp)) {
            icon()
            OneLine(
                title,
                KodosiType.footnote.copy(fontWeight = FontWeight.Medium),
                if (selected) colors.ink else colors.inkMuted,
                Modifier.weight(1f, fill = false),
                cut = TextOverflow.MiddleEllipsis
            )
            close?.let { RemoveKey(closeLabel, enabled, it) }
        }
    }
}

@Composable
private fun RemoveKey(@StringRes label: Int, enabled: Boolean, close: () -> Unit) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    Box(
        Modifier.size(48.dp)
            .clickable(touch.source, null, enabled = enabled, role = Role.Button, onClick = close),
        contentAlignment = Alignment.Center
    ) {
        Box(
            Modifier.size(22.dp)
                .background(colors.ink.copy(alpha = if (touch.lit) 0.14f else 0.08f), CircleShape),
            contentAlignment = Alignment.Center
        ) {
            AppIcon(AppSymbol.CLOSE, Modifier.size(11.dp), description = stringResource(label))
        }
    }
}

/** Brings a tab into view, and again when the strip gets another width, as on a phone that is turned. */
internal suspend fun LazyListState.keepInView(index: Int) {
    snapshotFlow { layoutInfo.viewportSize.width }.collectLatest {
        withFrameNanos {}
        val info = layoutInfo
        val tab = info.visibleItemsInfo.firstOrNull { it.index == index }
        when {
            tab == null -> if (info.visibleItemsInfo.isEmpty()) scrollToItem(index) else animateScrollToItem(index)

            tab.offset < info.viewportStartOffset -> animateScrollBy((tab.offset - info.viewportStartOffset).toFloat())

            tab.offset + tab.size > info.viewportEndOffset ->
                animateScrollBy((tab.offset + tab.size - info.viewportEndOffset).toFloat())
        }
    }
}

@Composable
internal fun CanvasFilesBar(
    files: List<CanvasItem>,
    selected: String,
    shelf: Boolean,
    showShelf: () -> Unit,
    choose: (CanvasItem) -> Unit,
    remove: (CanvasItem) -> Unit,
    actions: (CanvasItem) -> Unit,
    add: (() -> Unit)?
) {
    val colors = KodosiTheme.colors
    val list = rememberLazyListState()
    LaunchedEffect(selected, files) {
        val index = files.indexOfFirst { it.key == selected }
        if (index >= 0) list.keepInView(index)
    }
    SpacedRow(4.dp, Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp).selectableGroup()) {
        val label = stringResource(if (shelf) R.string.tabs else R.string.cards)
        Box(
            Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
                .selectable(shelf, null, null, role = Role.Tab, onClick = showShelf)
                .semantics { contentDescription = label },
            contentAlignment = Alignment.Center
        ) {
            val face = Modifier.size(38.dp)
            Box(if (shelf) face.raised(colors, RoundedCornerShape(Radius.xs)) else face, Alignment.Center) {
                AppIcon(AppSymbol.GRID, Modifier.size(13.dp), tint = if (shelf) colors.ink else colors.inkMuted)
            }
        }
        LazyRow(Modifier.weight(1f, fill = false), state = list, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            itemsIndexed(files, key = { _, file -> file.key }) { _, file ->
                CanvasTab(
                    file.name,
                    !shelf && selected == file.key,
                    choose = { choose(file) },
                    icon = { FileIcon(file.name, file.kind, 14.dp, file.missing) },
                    close = { remove(file) },
                    closeLabel = R.string.remove_from_canvas,
                    actions = { actions(file) }
                )
            }
        }
        add?.let { ActionIcon(AppSymbol.ADD, R.string.add_file, it) }
    }
}
