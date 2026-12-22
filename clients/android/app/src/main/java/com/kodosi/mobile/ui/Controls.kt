package com.kodosi.mobile.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldBuffer
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.delete
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.clippedUtf8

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
fun KodosiField(
    state: TextFieldState,
    modifier: Modifier = Modifier,
    label: String? = null,
    placeholder: String? = null,
    enabled: Boolean = true,
    lineLimits: TextFieldLineLimits = TextFieldLineLimits.Default,
    textStyle: TextStyle = KodosiType.body,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    onKeyboardAction: KeyboardActionHandler? = null,
    inputTransformation: InputTransformation? = null,
    compact: Boolean = false,
    leading: (@Composable () -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    val shape = RoundedCornerShape(if (compact) Radius.sm else Radius.control)
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (label != null) {
            Text(
                label,
                style = KodosiType.footnote,
                color = colors.inkMuted,
                modifier = Modifier.clearAndSetSemantics {}
            )
        }
        BasicTextField(
            state,
            enabled = enabled,
            lineLimits = lineLimits,
            inputTransformation = inputTransformation,
            textStyle = textStyle.copy(color = if (enabled) colors.ink else colors.inkFaint),
            cursorBrush = SolidColor(colors.accent),
            interactionSource = touch.source,
            keyboardOptions = keyboardOptions,
            onKeyboardAction = onKeyboardAction,
            modifier = Modifier.fillMaxWidth().defaultMinSize(minHeight = if (compact) 34.dp else 48.dp)
                .well(colors, shape)
                .ring(touch.focused, shape)
                .padding(horizontal = 12.dp, vertical = if (compact) 8.dp else 12.dp)
                .semantics { (label ?: placeholder)?.let { contentDescription = it } },
            decorator = { input ->
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    leading?.invoke()
                    Box(Modifier.weight(1f)) {
                        if (state.text.isEmpty() && placeholder != null) {
                            Text(placeholder, style = textStyle, color = colors.inkMuted)
                        }
                        input()
                    }
                }
            }
        )
    }
}

class Utf8Limit(private val bytes: Int) : InputTransformation {
    override fun TextFieldBuffer.transformInput() {
        val kept = asCharSequence().toString().clippedUtf8(bytes).length
        if (kept < length) delete(kept, length)
    }
}

@Composable
fun KodosiSwitch(checked: Boolean, onCheckedChange: (Boolean) -> Unit, label: String, enabled: Boolean = true) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    val position by animateFloatAsState(if (checked) 1f else 0f, snappy(), label = "switch")
    Box(
        Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp).semantics { contentDescription = label }
            .toggleable(checked, touch.source, null, enabled, Role.Switch, onCheckedChange),
        contentAlignment = Alignment.Center
    ) {
        Box(
            Modifier.size(46.dp, 28.dp).graphicsLayer { alpha = if (enabled) 1f else 0.45f }
                .well(colors, CircleShape)
                .background(if (checked) colors.accent else Color.Transparent, CircleShape)
                .ring(touch.focused, CircleShape, colors.accentStrong),
            contentAlignment = Alignment.CenterStart
        ) {
            Box(
                Modifier.offset { IntOffset((2.dp + 18.dp * position).roundToPx(), 0) }.size(24.dp)
                    .then(
                        if (colors.paper) {
                            Modifier.border(1.dp, colors.hairline, CircleShape)
                        } else {
                            Modifier.dropShadow(
                                CircleShape,
                                Shadow(1.5.dp, Color.Black.copy(alpha = 0.25f), offset = DpOffset(0.dp, 1.dp))
                            )
                        }
                    )
                    .background(Color.White, CircleShape)
            )
        }
    }
}

/** One of a few things to choose from, side by side. */
@Composable
fun ChoicePill(
    label: String,
    selected: Boolean,
    enabled: Boolean,
    choose: () -> Unit,
    modifier: Modifier = Modifier,
    mark: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    Row(
        modifier
            .selectable(selected, touch.source, null, enabled, Role.RadioButton, choose)
            .sinking(touch.pressed)
            .then(
                if (selected) {
                    Modifier.raised(colors, CircleShape, fill = colors.lifted)
                } else {
                    Modifier.well(colors, CircleShape)
                }
            )
            .ring(touch.focused || (touch.pressed && colors.paper), CircleShape, colors.accentStrong)
            .defaultMinSize(minHeight = 38.dp).padding(start = 8.dp, end = 13.dp, top = 4.dp, bottom = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        mark()
        Text(
            label,
            style = KodosiType.subhead,
            color = if (selected) colors.ink else colors.inkMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false)
        )
        if (selected) AppIcon(AppSymbol.CHECK, Modifier.size(10.dp), tint = colors.accentStrong)
    }
}

@Composable
fun CheckRow(
    title: String,
    checked: Boolean,
    change: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    subtitle: String? = null,
    leading: (@Composable () -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    Box(
        modifier.fillMaxWidth()
            .background(if (touch.lit) colors.lifted else Color.Transparent, RoundedCornerShape(Radius.sm))
            .toggleable(checked, touch.source, null, enabled, Role.Checkbox, change)
    ) {
        ListLine(title, subtitle = subtitle, leading = leading) {
            val shape = RoundedCornerShape(5.dp)
            Box(
                Modifier.size(20.dp).well(colors, shape)
                    .background(if (checked) colors.accent else Color.Transparent, shape)
                    .ring(touch.focused, shape, colors.accentStrong),
                contentAlignment = Alignment.Center
            ) {
                if (checked) AppIcon(AppSymbol.CHECK, Modifier.size(12.dp), tint = colors.onAccent)
            }
        }
    }
}

@Composable
fun KodosiCard(
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
    onLongClick: (() -> Unit)? = null,
    radius: Dp = Radius.lg,
    content: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(radius)
    val touch = rememberTouch()
    val lifted = onClick != null && touch.lit
    val rise by animateFloatAsState(if (lifted && !colors.paper) -1f else 0f, snappy(), label = "card lift")
    Box(
        modifier.graphicsLayer { translationY = rise * density }.sinking(touch.pressed, to = 0.98f).raised(
            colors,
            shape,
            fill = when {
                touch.pressed && colors.paper -> colors.well
                lifted -> colors.lifted
                else -> colors.raised
            },
            elevation = if (lifted) Elevation.LIFTED else Elevation.RESTING
        ).ring(touch.focused, shape).clip(shape).then(
            if (onClick == null) {
                Modifier
            } else {
                Modifier.combinedClickable(
                    touch.source,
                    null,
                    role = Role.Button,
                    onLongClick = onLongClick,
                    onClick = onClick
                )
            }
        )
    ) { content() }
}

@Composable
fun UnreadMarkCard(
    unread: Boolean,
    markUnread: ((unread: Boolean) -> Unit)?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    radius: Dp = Radius.lg,
    content: @Composable () -> Unit
) {
    if (markUnread == null) {
        KodosiCard(modifier, onClick, radius = radius, content = content)
        return
    }
    var marking by remember { mutableStateOf(false) }
    val label = stringResource(if (unread) R.string.mark_read else R.string.mark_unread)
    val mark = { markUnread(!unread) }
    KodosiCard(
        modifier.semantics {
            customActions = listOf(spokenAction(label, mark))
        },
        onClick,
        onLongClick = { marking = true },
        radius = radius
    ) {
        content()
        KodosiMenu(marking, { marking = false }) {
            Item(label, choose = mark)
        }
    }
}
