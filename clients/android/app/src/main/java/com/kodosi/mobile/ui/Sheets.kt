package com.kodosi.mobile.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.dismiss
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

private val SheetShape = RoundedCornerShape(topStart = Radius.sheet, topEnd = Radius.sheet)

/** A sheet from the bottom. While it is [busy], only its own keys close it. [content] gets what slides it away. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun KodosiSheet(
    dismiss: () -> Unit,
    busy: Boolean = false,
    stopsHalfway: Boolean = false,
    content: @Composable ColumnScope.(close: () -> Unit) -> Unit
) {
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val stops = setOf(SheetValue.Hidden, SheetValue.Expanded)
    val sheet = rememberBottomSheetState(
        initialValue = SheetValue.Hidden,
        enabledValues = if (stopsHalfway) stops + SheetValue.PartiallyExpanded else stops
    )
    val close: () -> Unit = {
        scope.launch { sheet.hide() }.invokeOnCompletion { if (!sheet.isVisible) dismiss() }
    }
    val handle: @Composable () -> Unit = { BottomSheetDefaults.DragHandle() }
    ModalBottomSheet(
        onDismissRequest = { if (!busy) dismiss() },
        sheetState = sheet,
        sheetMaxWidth = 600.dp,
        sheetGesturesEnabled = !busy,
        properties = ModalBottomSheetProperties(shouldDismissOnBackPress = !busy, shouldDismissOnClickOutside = !busy),
        shape = SheetShape,
        containerColor = colors.surface,
        tonalElevation = 0.dp,
        scrimColor = if (colors.paper) Color.Transparent else BottomSheetDefaults.ScrimColor,
        dragHandle = handle.takeUnless { colors.paper },
        contentWindowInsets = { if (colors.paper) WindowInsets(0) else BottomSheetDefaults.modalWindowInsets }
    ) {
        if (!colors.paper) return@ModalBottomSheet content(close)
        Column(
            Modifier.fillMaxWidth().paperOutline(colors, SheetShape)
                .windowInsetsPadding(BottomSheetDefaults.modalWindowInsets)
        ) {
            BottomSheetDefaults.DragHandle(
                Modifier.align(Alignment.CenterHorizontally).semantics(mergeDescendants = true) {
                    if (!busy) {
                        dismiss {
                            close()
                            true
                        }
                    }
                }
            )
            CompositionLocalProvider(LocalDensity provides density) { content(close) }
        }
    }
}
