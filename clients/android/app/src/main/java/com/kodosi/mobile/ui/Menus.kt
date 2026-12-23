package com.kodosi.mobile.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.PopupProperties

/** What stands in a menu. Choosing an item closes the menu before anything follows from it. */
class MenuScope internal constructor(column: ColumnScope, val close: () -> Unit) : ColumnScope by column {
    @Composable
    fun Item(
        title: String,
        modifier: Modifier = Modifier,
        enabled: Boolean = true,
        danger: Boolean = false,
        detail: String? = null,
        leading: (@Composable () -> Unit)? = null,
        chosen: Boolean = false,
        choose: () -> Unit
    ) {
        val colors = KodosiTheme.colors
        val touch = rememberTouch()
        SpacedRow(
            12.dp,
            modifier.fillMaxWidth().padding(horizontal = 6.dp)
                .background(
                    if (enabled && touch.lit) colors.ink.copy(alpha = 0.08f) else Color.Transparent,
                    RoundedCornerShape(Radius.sm)
                )
                .clickable(touch.source, null, enabled = enabled, role = Role.Button) {
                    close()
                    choose()
                }
                .defaultMinSize(minHeight = 48.dp)
                .padding(horizontal = 12.dp, vertical = 8.dp)
        ) {
            leading?.invoke()
            Column(Modifier.weight(1f).widthIn(max = 320.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    title,
                    style = KodosiType.body,
                    color = when {
                        !enabled -> colors.inkFaint
                        danger -> colors.danger
                        else -> colors.ink
                    }
                )
                detail?.let { Text(it, style = KodosiType.footnote, color = colors.inkMuted) }
            }
            if (chosen) AppIcon(AppSymbol.CHECK, Modifier.size(13.dp), tint = colors.accentStrong)
        }
    }
}

@Composable
fun KodosiMenu(
    open: Boolean,
    close: () -> Unit,
    modifier: Modifier = Modifier,
    properties: PopupProperties = PopupProperties(focusable = true),
    content: @Composable MenuScope.() -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(12.dp)
    val density = LocalDensity.current
    DropdownMenu(
        open,
        close,
        modifier = modifier.raised(colors, shape, fill = colors.lifted, elevation = Elevation.FLOATING),
        properties = properties,
        shape = shape,
        containerColor = colors.lifted,
        tonalElevation = 0.dp,
        shadowElevation = if (colors.paper) 0.dp else 8.dp
    ) {
        CompositionLocalProvider(LocalDensity provides density) { MenuScope(this, close).content() }
    }
}

/** A key that opens a menu. */
@Composable
fun MenuKey(
    symbol: AppSymbol,
    @StringRes label: Int,
    enabled: Boolean = true,
    face: Dp = 32.dp,
    content: @Composable MenuScope.() -> Unit
) {
    var open by remember { mutableStateOf(false) }
    Box {
        ActionIcon(symbol, label, { open = true }, enabled = enabled, open = open, face = face)
        KodosiMenu(open, { open = false }, content = content)
    }
}
