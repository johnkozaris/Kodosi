package com.kodosi.mobile.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R

enum class ButtonKind { PRIMARY, SECONDARY, TINTED, GHOST, DANGER }

enum class ButtonSize { SMALL, REGULAR, LARGE }

@Composable
fun KodosiButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    kind: ButtonKind = ButtonKind.PRIMARY,
    size: ButtonSize = ButtonSize.REGULAR,
    enabled: Boolean = true,
    maxLines: Int = 1
) {
    KodosiButton(onClick, modifier, kind, size, enabled) {
        Text(
            text,
            maxLines = maxLines,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center
        )
    }
}

@Composable
fun KodosiButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    kind: ButtonKind = ButtonKind.PRIMARY,
    size: ButtonSize = ButtonSize.REGULAR,
    enabled: Boolean = true,
    down: Boolean = false,
    content: @Composable RowScope.() -> Unit
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    val pressed = touch.pressed || down
    val lit = enabled && (touch.hovered || touch.focused)
    val shape = RoundedCornerShape(
        when (size) {
            ButtonSize.SMALL -> 10.dp
            ButtonSize.REGULAR -> Radius.control
            ButtonSize.LARGE -> 16.dp
        }
    )
    val (fill, ink) = when (kind) {
        ButtonKind.PRIMARY -> (if (lit) colors.accentHover else colors.accent) to colors.onAccent
        ButtonKind.SECONDARY -> (if (lit) colors.litLift else colors.lifted) to colors.ink
        ButtonKind.TINTED -> lerp(colors.accentSoft, colors.accent, if (lit) 0.14f else 0f) to colors.accentStrong
        ButtonKind.GHOST -> Color.Transparent to if (lit || pressed) colors.ink else colors.inkMuted
        ButtonKind.DANGER -> colors.danger to colors.onDanger
    }
    val face = when {
        kind == ButtonKind.GHOST -> colors.haze(pressed, lit)

        !enabled -> colors.lifted

        pressed && colors.paper ->
            if (kind == ButtonKind.PRIMARY || kind == ButtonKind.DANGER) colors.ink else colors.well

        pressed -> lerp(fill, Color.Black, 0.08f)

        else -> fill
    }
    val quiet = !enabled || kind == ButtonKind.SECONDARY || kind == ButtonKind.TINTED
    val faceModifier = if (kind == ButtonKind.GHOST) {
        Modifier.background(face, shape)
    } else {
        Modifier.bezel(colors, shape, face, quiet)
    }
    CompositionLocalProvider(LocalContentColor provides if (enabled) ink else colors.inkFaint) {
        ProvideTextStyle(
            when (size) {
                ButtonSize.SMALL -> KodosiType.footnote
                ButtonSize.REGULAR -> KodosiType.subhead
                ButtonSize.LARGE -> KodosiType.headline
            }
        ) {
            Row(
                modifier
                    .minimumInteractiveComponentSize()
                    .clickable(touch.source, null, enabled = enabled && !down, role = Role.Button, onClick = onClick)
                    .semantics { if (down) selected = true }
                    .sinking(pressed)
                    .then(faceModifier)
                    .ring(touch.focused, shape)
                    .defaultMinSize(
                        minHeight = when (size) {
                            ButtonSize.SMALL -> 34.dp
                            ButtonSize.REGULAR -> 44.dp
                            ButtonSize.LARGE -> 52.dp
                        }
                    )
                    .padding(
                        horizontal = when (size) {
                            ButtonSize.SMALL -> 10.dp
                            ButtonSize.REGULAR -> 18.dp
                            ButtonSize.LARGE -> 22.dp
                        },
                        vertical = 8.dp
                    ),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.Center,
                content = content
            )
        }
    }
}

@Composable
fun KodosiTextButton(
    text: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    danger: Boolean = false,
    onClick: () -> Unit
) = KodosiTextButton(onClick, modifier, enabled) {
    Text(text, color = if (danger) KodosiTheme.colors.danger else Color.Unspecified)
}

@Composable
fun KodosiTextButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable RowScope.() -> Unit
) {
    KodosiButton(onClick, modifier, ButtonKind.GHOST, ButtonSize.SMALL, enabled, content = content)
}

@Composable
fun KodosiSendKey(enabled: Boolean, working: Boolean, onClick: () -> Unit) {
    val colors = KodosiTheme.colors
    val reduced = reducedMotion()
    ComposerKey(
        onClick,
        enabled = enabled && !working,
        fill = if (enabled) colors.accent else colors.ink.copy(alpha = 0.06f),
        quiet = !enabled,
        ring = working && reduced,
        ghost = !enabled
    ) {
        AppIcon(
            AppSymbol.SEND,
            modifier = Modifier.size(14.dp),
            description = stringResource(R.string.send),
            tint = if (enabled) colors.onAccent else colors.inkFaint
        )
        if (working && !reduced) {
            KodosiSpinner(Modifier.matchParentSize())
        }
    }
}

@Composable
fun KodosiStopKey(
    onClick: () -> Unit,
    description: String = stringResource(R.string.stop),
    tint: Color = KodosiTheme.colors.ink
) {
    val colors = KodosiTheme.colors
    ComposerKey(onClick, enabled = true, fill = colors.raised, quiet = true, ring = false) {
        AppIcon(AppSymbol.STOP, Modifier.size(15.dp), description = description, tint = tint, solid = true)
    }
}

@Composable
fun KodosiQuietKey(
    symbol: AppSymbol,
    description: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true
) {
    val colors = KodosiTheme.colors
    ComposerKey(
        onClick,
        enabled = enabled,
        fill = Color.Transparent,
        quiet = true,
        ring = false,
        ghost = true,
        modifier = modifier
    ) {
        AppIcon(
            symbol,
            Modifier.size(16.dp),
            description = description,
            tint = if (enabled) colors.inkMuted else colors.inkFaint
        )
    }
}

@Composable
private fun ComposerKey(
    onClick: () -> Unit,
    enabled: Boolean,
    fill: Color,
    quiet: Boolean,
    ring: Boolean,
    modifier: Modifier = Modifier,
    ghost: Boolean = false,
    content: @Composable BoxScope.() -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    val touch = rememberTouch()
    Box(
        modifier.size(48.dp).sinking(touch.pressed, to = 0.95f).clip(shape)
            .clickable(touch.source, null, enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        Box(
            Modifier.size(32.dp)
                .then(
                    if (ghost) {
                        Modifier.background(if (touch.pressed) colors.ink.copy(alpha = 0.08f) else fill, shape)
                    } else {
                        Modifier.bezel(colors, shape, fill, quiet = quiet)
                    }
                )
                .ring(touch.focused || ring || (touch.pressed && colors.paper), shape, colors.accentStrong),
            contentAlignment = Alignment.Center,
            content = content
        )
    }
}

@Composable
fun ActionIcon(
    symbol: AppSymbol,
    @StringRes label: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    open: Boolean = false,
    face: Dp = 32.dp,
    solid: Boolean = false
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    Box(
        modifier.size(maxOf(48.dp, face))
            .clickable(touch.source, null, enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        val shape = RoundedCornerShape(face * 0.28f)
        Box(
            Modifier.size(face).sinking(touch.pressed, to = 0.9f)
                .then(
                    if (open) {
                        Modifier.raised(colors, shape, fill = colors.lifted)
                    } else {
                        Modifier.background(colors.haze(touch.pressed, touch.lit), shape)
                    }
                )
                .ring(touch.focused, shape),
            contentAlignment = Alignment.Center
        ) {
            AppIcon(
                symbol,
                Modifier.size(if (face <= 24.dp) 11.dp else 14.dp),
                description = stringResource(label),
                tint = when {
                    !enabled -> colors.inkFaint
                    open || touch.hovered || touch.pressed -> colors.ink
                    else -> colors.inkMuted
                },
                solid = solid
            )
        }
    }
}
